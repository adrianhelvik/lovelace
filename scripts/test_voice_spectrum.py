"""Check the standalone spectrum export and its DSP with known signals."""

import base64
import contextlib
import io
import json
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

import numpy as np
import soundfile as sf

from voice_spectrum import MAX_SAMPLES, MIN_SAMPLES, RATE, export, main, read_fit, session


def tone(count=MIN_SAMPLES, hz=240, amplitude=.2):
    return amplitude * np.sin(2 * np.pi * hz * np.arange(count) / RATE)


def decode(track):
    return np.frombuffer(base64.b64decode(track["data"], validate=True), "<i2") / 32768


def payload(document):
    return json.loads(re.search(r"^const takes = (.+);$", document, re.MULTILINE)[1])


class VoiceSpectrumTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.scratch = Path(directory.name)

    def fit(self, name, voice, count=MIN_SAMPLES):
        folder = self.scratch / name
        folder.mkdir()
        (folder / "metrics.json").write_text(json.dumps({"reference_voice": voice}), encoding="utf-8")
        for stage, hz in (("reference", 240), ("start", 320), ("physical", 400)):
            sf.write(folder / f"{stage}.wav", tone(count, hz), RATE, subtype="FLOAT")
        return folder

    def test_exports_multiple_standard_takes_and_escapes_inline_script_data(self):
        voice = 'af_heart "ö" </script><script>throw 1</script> \u2028'
        first = self.fit("home", voice)
        second = self.fit("continuum", "af_nicole", 3_603)
        output = self.scratch / "comparison.html"
        main([str(first), str(second), "--output", str(output)])

        document = output.read_text(encoding="utf-8")
        self.assertEqual(document.count("</script>"), 1)
        self.assertNotIn("<script>throw 1", document)
        self.assertNotIn("<script src=", document)
        takes = payload(document)
        self.assertEqual([take["title"] for take in takes], ["home", "continuum"])
        self.assertEqual([take["voice"] for take in takes], [voice, "af_nicole"])
        for take, count in zip(takes, (MIN_SAMPLES, 3603), strict=True):
            self.assertEqual([track["name"] for track in take["tracks"]],
                             ["Reference", "Initial", "Full fit"])
            self.assertEqual([len(decode(track)) for track in take["tracks"]], [count] * 3)
            self.assertEqual(take["rms"], -23.)

    def test_listener_compares_the_recording_with_a_single_physical_take(self):
        folder = self.fit("room", "Guide")
        receipt = {"reference_voice": "Guide", "initialization": "listen"}
        (folder / "metrics.json").write_text(json.dumps(receipt), encoding="utf-8")
        (folder / "start.wav").unlink()
        take = read_fit(folder)
        self.assertEqual([track["name"] for track in take["tracks"]], ["Reference", "Listener"])

    def test_shared_headroom_preserves_rms_match_and_wave_shape(self):
        sample = tone()
        peak = np.zeros(MIN_SAMPLES)
        peak[20] = -1.
        take = session("Test", "voice", [("Reference", sample), ("Fit", peak)])
        reference, fit = map(decode, take["tracks"])
        self.assertAlmostEqual(fit[20], -.96, delta=1 / 32768)
        self.assertEqual(np.count_nonzero(fit), 1)
        rms = np.sqrt(np.mean(fit ** 2))
        np.testing.assert_allclose(reference, rms * sample / np.sqrt(np.mean(sample ** 2)),
                                   atol=1 / 32768, rtol=0.)
        self.assertAlmostEqual(take["rms"], 20 * np.log10(rms), delta=.05)

        quiet = sample * 1e-200
        loud = sample * 1e200
        take = session("Test", "voice", [("Reference", quiet), ("Fit", loud)])
        self.assertEqual(take["tracks"][0]["data"], take["tracks"][1]["data"])

    def test_rejects_invalid_timing_audio_and_comparisons(self):
        reference = tone()
        for sample, message in (
            (reference[:-1], "must be a mono take"),
            (np.ones(MAX_SAMPLES + 1), "must be a mono take"),
            (reference[:, None], "must be a mono take"),
            (tone(MIN_SAMPLES + 1), "sample-aligned"),
            (np.zeros_like(reference), "no usable audio"),
            (np.full_like(reference, np.nan), "no usable audio"),
        ):
            with self.subTest(sample=sample.shape, message=message):
                with self.assertRaisesRegex(ValueError, message):
                    session("Test", "voice", [("Reference", reference), ("Fit", sample)])
        stages = [("Reference", reference), ("Fit", reference)]
        for options in ({"cursor": -1}, {"cursor": .05}, {"cursor": np.nan}, {"window_ms": 151}):
            with self.subTest(options=options), self.assertRaisesRegex(ValueError, "analysis window"):
                session("Test", "voice", stages, **options)
        with self.assertRaisesRegex(ValueError, "at least one comparison"):
            session("Test", "voice", stages[:1])
        with self.assertRaisesRegex(ValueError, "at least one comparison"):
            export([], self.scratch / "empty.html")

    def test_reads_only_mono_24khz_audio_and_requires_voice_metadata(self):
        folder = self.fit("home", "af_heart")
        wav = folder / "physical.wav"
        for audio, rate in ((tone(), 48_000), (np.column_stack([tone()] * 2), RATE)):
            with self.subTest(shape=audio.shape, rate=rate):
                sf.write(wav, audio, rate)
                with self.assertRaisesRegex(ValueError, "mono 24 kHz"):
                    read_fit(folder)
        (folder / "metrics.json").write_text("[]", encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "reference voice"):
            read_fit(folder)

    def test_cli_help_and_exclusive_output(self):
        with (contextlib.redirect_stdout(io.StringIO()) as help_text,
              self.assertRaises(SystemExit) as help_exit):
            main(["--help"])
        self.assertEqual(help_exit.exception.code, 0)
        self.assertIn("completed imitation fit directory", help_text.getvalue())

        folder = self.fit("home", "af_heart")
        output = self.scratch / "comparison.html"
        output.write_text("previous export", encoding="utf-8")
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as error:
            main([str(folder), "--output", str(output)])
        self.assertEqual(error.exception.code, 2)
        self.assertEqual(output.read_text(encoding="utf-8"), "previous export")

    @unittest.skipUnless(shutil.which("node"), "Node.js is needed to exercise the HTML script")
    def test_frontend_fft_transport_and_take_switching(self):
        first = self.fit("home", "af_heart")
        second = self.fit("continuum", "af_nicole", 3603)
        output = self.scratch / "comparison.html"
        export([read_fit(first), read_fit(second)], output)
        document = output.read_text(encoding="utf-8")
        script = document.split("<script>", 1)[1].split("</script>", 1)[0]
        result = subprocess.run(
            ["node", "-"], input=DOM_STUB + script + FRONTEND_CHECKS,
            text=True, capture_output=True, timeout=30,
        )
        self.assertEqual(result.returncode, 0, result.stderr)


DOM_STUB = """
const assert = require("node:assert/strict");
const noop = () => {};
const canvas = {
  createImageData: (width, height) => ({data: new Uint8ClampedArray(width * height * 4)}),
  putImageData: noop, fillRect: noop, clearRect: noop, beginPath: noop, lineTo: noop, stroke: noop,
};
class Control {
  value = "";
  children = [];
  clientWidth = 400;
  clientHeight = 162;
  classList = {toggle: noop};
  setAttribute(name, value) { this[name] = String(value); }
  replaceChildren(...children) {
    this.children = children;
    if (children[0] instanceof Option) this.value = String(children[0].value);
  }
  get childElementCount() { return this.children.length; }
  getContext() { return canvas; }
  getBoundingClientRect() { return {left: 50, width: 400}; }
  focus() {}
  setPointerCapture(pointer) { this.pointer = pointer; }
  hasPointerCapture(pointer) { return this.pointer === pointer; }
}
const controls = new Map();
const document = {
  getElementById(id) {
    if (!controls.has(id)) controls.set(id, new Control());
    return controls.get(id);
  },
  querySelector: noop,
  querySelectorAll: () => [],
  createElement: () => new Control(),
};
const window = {addEventListener: noop};
const getComputedStyle = () => ({getPropertyValue: () => "#ffffff"});
const requestAnimationFrame = () => 1;
const cancelAnimationFrame = noop;
class Option {
  constructor(text, value) { Object.assign(this, {text, value}); }
}
class TestAudio {
  currentTime = 1;
  createBufferSource() {
    return {
      connect: gain => gain,
      start(at, offset) { this.startAt = [at, offset]; },
      stop(at) { this.stopAt = at; },
    };
  }
  createBuffer(channels, count) {
    const samples = new Float32Array(count);
    return {samples, copyToChannel: data => samples.set(data)};
  }
  createGain() {
    return {
      gain: {
        cancelScheduledValues: noop,
        setTargetAtTime(value, time) { this.target = [value, time]; },
      },
      connect: noop,
    };
  }
}
"""


FRONTEND_CHECKS = """
const preciseBin = 93;
const signal = Float32Array.from({length: 1200}, (_, i) =>
  .25 * Math.sin(2 * Math.PI * i * preciseBin / size) + .12);
const transform = analyzer(1536);
for (const sample of [0, 600, signal.length]) {
  const power = transform(signal, sample);
  const detected = power.indexOf(Math.max(...power));
  assert.equal(detected, preciseBin);
  assert.ok(Math.abs(db(power[detected]) - 20 * Math.log10(.25)) < .25);
  const constant = transform(new Float32Array(1200).fill(.25), sample);
  assert.equal(Math.max(...constant), 0);
  assert.equal(difference(power, power, detected), 0);
  assert.ok(Math.abs(difference(power, power.map(p => p * 4), detected) - 6.02) < .02);
  assert.ok(Number.isFinite(difference(power, power, size / 2)));
}
assert.deepEqual(Array.from(decode("AIAAAP9/")), [-1, 0, 32767 / 32768]);

assert.equal(length, .05);
assert.equal(slider.max, 1200);
const click = {button: 0, pointerId: 1, clientX: 150, preventDefault: noop};
slider.onpointerdown(click);
assert.equal(position, .0125);
slider.onpointermove({...click, clientX: 500});
assert.equal(position, .05);
element("loop").onclick();
assert.equal(Math.round(loopStart * rate), 240);
element("rewind").onclick();
assert.equal(position, 0);
element("loop").onclick();
slider.value = 721;
slider.oninput();
assert.equal(position, 721 / rate);
audio = new TestAudio();
play();
const originalAudio = playing.nodes;
assert.deepEqual(originalAudio.map(({node}) => node.startAt), [[1.02, 721 / rate], [1.02, 721 / rate]]);
element("listenRef").onclick();
assert.deepEqual(playing.nodes.map(({gain}) => gain.gain.target), [[1, 1.02], [0, 1.02]]);
seek(.02);
assert.ok(originalAudio.every(({node}) => node.stopAt === 1));
assert.equal(playing.origin, .02);
assert.equal(playing.nodes[0].node.buffer, originalAudio[0].node.buffer);

const originalGrid = grids[0];
trackSelector.value = "1";
trackSelector.onchange();
assert.equal(slider.max, 3603);
assert.equal(element("speaker").textContent, "af_nicole");
assert.equal(position, 0);
assert.equal(playing, null);
assert.equal(loopStart, undefined);
assert.notEqual(grids[0], originalGrid);
stageSelector.value = "1";
stageSelector.onchange();
assert.equal(element("stageName").textContent, "Initial");
assert.ok(grids[1]);
"""


if __name__ == "__main__":
    unittest.main()
