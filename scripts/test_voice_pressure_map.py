"""Check configuration, physical timing and the independent acoustic observer."""

import base64
import contextlib
import io
import json
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import numpy as np

from voice_motion import NAMES, RATE, encode_motion
from voice_pressure_map import (
    ATTACK_START, CELL_STATUSES, PITCH, PLAYBACK_SAMPLES, PRESSURE, RESPONSE_HZ,
    _attacks, _drive, _maps, _measure, _response, build_map, export, main,
)


def pulse(pitch, onset=.07, tail=.66, second=.40, level=.12):
    time = np.arange(PLAYBACK_SAMPLES) / RATE
    mask = (time >= onset) & (time < tail)
    source = np.sin(2 * np.pi * pitch * time) + second * np.cos(4 * np.pi * pitch * time)
    return (mask * level * source).astype(np.float32)


class PhysicalPressureMap(unittest.TestCase):
    def test_controls_only_change_pitch_and_pressure(self):
        row = np.arange(len(NAMES), dtype=np.float32)
        row[PITCH] = 1770.
        row[PRESSURE] = 1895.
        tracks, pressures, raw_pitch, center = _attacks(row)
        self.assertEqual(len(tracks), 85)
        self.assertEqual(center, 1600.)
        np.testing.assert_array_equal(pressures, [1200., 1400., 1600., 1800., 2000.])
        self.assertGreater(raw_pitch[-1], 2100.)
        self.assertEqual(tracks[-1, 0, PITCH], 2100.)
        fixed = [i for i in range(len(NAMES)) if i not in (PRESSURE, PITCH)]
        np.testing.assert_array_equal(tracks[:, :, fixed], np.broadcast_to(row[fixed], tracks[:, :, fixed].shape))
        self.assertTrue(np.all(tracks[:, 0, PRESSURE] == 0.))
        self.assertTrue(np.all(tracks[:, -1, PRESSURE] == 0.))
        np.testing.assert_array_equal(tracks[:, 60, PRESSURE], np.repeat(pressures, 17))

    def test_pressure_preparation_is_bounded_and_returns_to_the_same_target(self):
        # Compare landmarks against the public PressurePreparation envelope.
        time = .035 + .001 * np.array([-5, 0, 25, 50, 70, 105, 140, 180])
        pressure = np.array([0., 650., 1800.])[:, None]
        actual = _drive(time, pressure, 400.)
        np.testing.assert_allclose(actual[0], 0.)
        np.testing.assert_allclose(actual[1], [0, 0, 525, 1050, 1050, 850, 650, 650])
        np.testing.assert_allclose(actual[2], [0, 0, 1000, 2000, 2000, 1900, 1800, 1800])
        np.testing.assert_allclose(_drive(time, pressure, 0.)[1], [0, 0, 325, 650, 650, 650, 650, 650])
        for boost in [-1., 400.1, np.inf, np.nan]:
            with self.assertRaisesRegex(ValueError, "boost"):
                _drive(time, pressure, boost)

        row = np.arange(len(NAMES), dtype=np.float32)
        row[PITCH], row[PRESSURE] = 695., 650.
        direct = _attacks(row)[0]
        prepared = _attacks(row, 400.)[0]
        fixed = [i for i in range(len(NAMES)) if i != PRESSURE]
        np.testing.assert_array_equal(direct[:, :, fixed], prepared[:, :, fixed])
        np.testing.assert_array_equal(direct[:, 36:], prepared[:, 36:])
        self.assertEqual(float(prepared[42, :, PRESSURE].max()), 1050.)
        self.assertEqual(float(direct[42, :, PRESSURE].max()), 650.)

    def test_independent_pitch_and_harmonic_balance(self):
        measured = _measure(pulse(231.), 231.)
        self.assertEqual(measured["status"], "stable")
        self.assertEqual(measured["coverage"], 1.)
        self.assertEqual(measured["voiced_coverage"], 1.)
        self.assertAlmostEqual(measured["measured_hz"], 231., delta=.2)
        self.assertAlmostEqual(measured["h2_h1_db"], 20 * np.log10(.40), delta=.09)
        self.assertAlmostEqual(measured["rms_dbfs"], 20 * np.log10(.12 * np.sqrt((1. + .4 ** 2) / 2.)), delta=.09)
        self.assertEqual(measured["harmonic_windows"], 3)
        self.assertGreaterEqual(measured["onset_ms"], 0.)
        self.assertLess(measured["onset_ms"], 100.)

    def test_negative_control_statuses(self):
        silent = _measure(np.zeros(PLAYBACK_SAMPLES, dtype=np.float32), 240.)
        self.assertEqual(silent["status"], "silent")
        self.assertEqual(silent["coverage"], 0.)
        self.assertIsNone(silent["measured_hz"])
        self.assertIsNone(silent["h2_h1_db"])
        self.assertIsNone(silent["onset_ms"])

        off_pitch = _measure(pulse(251.), 190.)
        self.assertEqual(off_pitch["status"], "unstable_pitch")
        self.assertEqual(off_pitch["voiced_coverage"], 1.)
        self.assertEqual(off_pitch["coverage"], 0.)
        self.assertAlmostEqual(off_pitch["measured_hz"], 251., delta=.5)
        self.assertIsNotNone(off_pitch["onset_ms"])
        self.assertIsNone(off_pitch["tuned_onset_ms"])

        late = _measure(pulse(255., onset=.23), 255.)
        self.assertEqual(late["status"], "late_onset")
        self.assertGreater(late["onset_ms"], 1000. * (.23 - ATTACK_START) - 60.)

        noise = np.random.default_rng(5).normal(0., .03, PLAYBACK_SAMPLES).astype("f")
        noisy = _measure(noise, 220.)
        self.assertEqual(noisy["status"], "unvoiced")
        for result in (silent, off_pitch, late, noisy):
            self.assertIn(result["status"], CELL_STATUSES)

    def test_bad_input_fails_before_native_commands(self):
        with self.assertRaises(OSError):
            build_map(Path("missing-map-control.tsv"), at=0., renderer="unused", impulse="unused")


    def test_fft_uses_note_spectrum_and_rejects_silence(self):
        result = _measure(pulse(230., second=.5), 230.)
        spectrum = result["spectrum_db"]
        self.assertEqual(len(spectrum), len(RESPONSE_HZ))
        self.assertEqual(RESPONSE_HZ[np.argmax(spectrum)], 230.)
        self.assertAlmostEqual(spectrum[46] - spectrum[23], -6.02, delta=.06)
        self.assertIsNone(_measure(pulse(240., level=1.e-5), 240.)["spectrum_db"])

    @mock.patch("voice_pressure_map.subprocess.run")
    def test_response_includes_cancellation_between_paths(self, run):
        impulse = np.zeros((4096, 3), dtype="<f4")
        impulse[0] = [2., -2., 0.]
        run.return_value = subprocess.CompletedProcess([], 0, stdout=impulse.tobytes())
        response = _response("probe", np.ones(len(NAMES)), "am_michael")
        self.assertEqual(run.call_args.args[0][1], "am_michael")
        np.testing.assert_allclose(response["lips_db"], 6.021)
        np.testing.assert_allclose(response["combined_db"], -180.)
        run.return_value.stdout = b"short"
        with self.assertRaisesRegex(RuntimeError, "length"):
            _response("probe", np.ones(len(NAMES)), None)


class PressureMapExport(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.motion = self.folder / "voice.motion.tsv"
        rows = np.zeros((21, len(NAMES)), dtype=np.float32)
        rows[:, :22] = np.arange(21)[:, None] + 100.
        rows[:, [PITCH, PRESSURE, NAMES.index("jet_position_section")]] = [230., 900., 17.]
        self.motion.write_bytes(encode_motion(rows, 2400, None))

    def make_map(self):
        waves = np.linspace(.1, 9., 85)[:, None] * pulse(230.)
        response = {"frequency_hz": [0, 10, 20], "combined_db": [0., -3., -6.]}
        with (mock.patch("voice_pressure_map.Renderer.batch", return_value=waves),
              mock.patch("voice_pressure_map._response", return_value=response)):
            return build_map(self.motion, at=.05, renderer="mirror", impulse="probe")

    def test_pair_uses_a_common_level_and_records_each_clock(self):
        wave = np.tile(pulse(230.), (85, 1))
        with (mock.patch("voice_pressure_map.Renderer.batch", side_effect=[wave, 10. * wave]),
              mock.patch("voice_pressure_map._response", return_value={}) as response):
            direct, prepared = _maps(self.motion, .05, "mirror", "probe", [None, 400.])
        response.assert_called_once()
        self.assertEqual(direct["source"], prepared["source"])
        self.assertEqual(direct["axes"], prepared["axes"])
        self.assertNotIn("preparation", direct)
        self.assertEqual(direct["clock"]["attack_end_ms"], 115.)
        self.assertEqual(prepared["clock"]["attack_end_ms"], 175.)
        self.assertEqual(prepared["preparation"], {
            "boost_pa": 400., "rise_ms": 50., "hold_ms": 20., "return_ms": 70.,
        })
        self.assertLess(prepared["playback_gain"], 1.)
        self.assertEqual(direct["playback_gain"], prepared["playback_gain"])

    def test_clock_and_gain_and_exclusive_writes(self):
        data = self.make_map()
        self.assertEqual(data["source"]["row"], 11)
        self.assertAlmostEqual(data["source"]["row_audible_time_s"], .051)
        self.assertEqual(data["source"]["oral_areas_mm2"][0], 111.)
        self.assertLess(data["playback_gain"], 1.)
        for index in (0, 42, 84):
            cell = data["cells"][index]
            amplitude = np.linspace(.1, 9., 85)[index]
            pcm = np.frombuffer(base64.b64decode(cell["pcm16_base64"], validate=True), "<i2")
            np.testing.assert_allclose(
                pcm / 32767., pulse(230.).astype(float) * amplitude * data["playback_gain"], atol=1. / 32767,
            )
        target = self.folder / "map.json"
        export([("a", data)], target)
        self.assertEqual(data, json.loads(target.read_text()))
        with self.assertRaises(FileExistsError):
            export([("a", {})], target)
        with self.assertRaises(ValueError):
            export([("a", data), ("b", data)], self.folder / "two.json")
        with self.assertRaises(ValueError):
            build_map(self.motion, at=.1, renderer="mirror", impulse="probe")
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as issue:
            main([str(self.motion), "--at", ".1", "--renderer", "m", "--impulse", "p", "--output", str(target)])
        self.assertEqual(issue.exception.code, 2)
        self.assertEqual(data, json.loads(target.read_text()))

    @unittest.skipUnless(shutil.which("node"), "Node.js exercises the embedded playback controls")
    def test_inline_data_navigation_and_playback(self):
        data = self.make_map()
        for cell in data["cells"]:
            cell["pcm16_base64"] = "AIAAAP9/"
        data["sample_count"] = 3
        output = self.folder / "map.html"
        title = "</script><script>alert(1)</script>"
        prepared = {**data, "preparation": {"boost_pa": 400, "rise_ms": 50, "hold_ms": 20, "return_ms": 70}}
        export([(title, data), ("prepared", prepared), ("second", data)], output)
        html = output.read_text(encoding="utf-8")
        self.assertNotIn(title, html)
        payload = html.split('id="measures">')[1].split("</script>")[0]
        self.assertEqual(json.loads(payload)[0]["name"], title)
        code = html.split("<script>")[1].split("</script>")[0]
        result = subprocess.run(
            ["node", "-"], text=True, capture_output=True, timeout=20,
            input=DOM + "\ndocument.getElementById('measures').textContent = " + json.dumps(payload)
            + ";\n" + code + CHECKS,
        )
        self.assertEqual(result.returncode, 0, result.stderr)


DOM = """
const assert = require("node:assert/strict");
const noop = () => {};
const window = {addEventListener: noop};
class Option {}
class ResizeObserver { observe() {} }
class NodeStub {
  style = {};
  selectedIndex = 0;
  dataset = {};
  classList = {toggle: noop, add: noop, remove: noop};
  clientWidth = 390;
  clientHeight = 184;
  setAttribute(k, v) { this[k] = v; }
  addEventListener(k, v) { this[k] = v; }
  getContext() { return new Proxy({}, {get: () => noop}); }
  querySelectorAll() { return []; }
  replaceChildren() {}
  append() {}
  focus() {}
  add() {}
}
const nodes = new Map();
const document = {
  getElementById(id) {
    if (!nodes.has(id)) nodes.set(id, new NodeStub());
    return nodes.get(id);
  },
  createElement: () => new NodeStub(),
  querySelector: () => new NodeStub(),
  addEventListener: noop,
};
document.getElementById("metric").value = "h2_h1_db";
document.getElementById("range").value = "4000";
document.getElementById("path").value = "combined_db";
const cancelAnimationFrame = noop;
let tick;
const requestAnimationFrame = fn => { tick = fn; };
class AudioContext {
  currentTime = 0;
  resume() {}
  createBuffer(channels, n, rate) { return {n, rate, copyToChannel: noop}; }
  createGain() { return {connect: noop, disconnect: noop, gain: {setTargetAtTime: noop}}; }
  createBufferSource() { return {connect: g => g, disconnect: noop, start: noop, stop: noop}; }
}
"""

CHECKS = """
assert.equal(current, 42);
assert.deepEqual(Array.from(samples("AIAAAP9/")), [-1, 0, 32767/32768]);
assert.equal(neighbor(0, "ArrowLeft"), 0);
assert.equal(neighbor(84, "ArrowUp"), 84);
assert.equal(neighbor(43, "ArrowDown"), 26);
assert.deepEqual(sequence("pressure", current), [8, 25, 42, 59, 76]);
assert.deepEqual(sequence("pitch", 1), Array.from({length: 17}, (_, i) => i));
(async () => {
  await play("pitch");
  assert.equal(current, 34);
  assert.equal(playing.source.buffer.n, 51);
  audio.currentTime = 1;
  tick();
  assert.equal(current, 50);
  playing.source.onended();
  assert.equal(playing, null);
  const race = play("play");
  stop();
  await race;
  assert.equal(playing, null);
  select(44);
  assert.equal(el("compare").hidden, false);
  await play("pair");
  assert.equal(playing.source.buffer.n, 6);
  assert.equal(current, 44);
  el("posture").selectedIndex = 1;
  load();
  assert.equal(playing, null);
  assert.equal(current, 44);
  assert.match(el("prepared").textContent, /Peak 1300 Pa/);
  await play("pressure");
  el("posture").selectedIndex = 2;
  load();
  assert.equal(playing, null);
  assert.equal(current, 42);
})().catch(error => { console.error(error); process.exitCode = 1; });
"""


if __name__ == "__main__":
    unittest.main()
