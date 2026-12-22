#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12,<3.14"
# dependencies = ["numpy==2.5.5", "scipy==1.18.1", "soundfile==0.14.0", "praat-parselmouth==0.4.7"]
# ///
"""Measure the 44 speech prompts used to inform the physical profiles.

    uv run scripts/measure_speech.py --renderer target/release/examples/voice_imitation
    uv run scripts/measure_speech.py --renderer target/release/examples/voice_imitation --voice af_heart
    uv run scripts/measure_speech.py --renderer target/release/examples/voice_imitation --voice physical

The last command measures only the unprofiled physical baseline. Reference
captures use the locally installed voice pack. Each prompt is an untimed IPA
phrase captured separately with `voice_imitation capture`. The bundled score
preserves story-0 through story-43 from the original language.tsv, including
the entered stress, punctuation and joins such as həvbɪn in story-4. The JSON
report records the renderer SHA-256 and the measurements from its captures.

Measure duration from the full 24 kHz capture. Track F0 with Praat 6.1.38
autocorrelation and a 5 ms step, 66 Hz floor, 500 Hz ceiling, and 0.028
silence threshold. Use default values for the remaining tracker parameters.
Convert positive F0 to MIDI as 69 + 12 * log2(hz / 440). Report medians of
the sentence-level duration, pitch median, pitch mean, and population pitch
standard deviation. Pooled pitch percentiles give each voiced frame one vote.

The stored duration scale is the median of the 44 actor-to-unprofiled ratios
paired by prompt, rounded to three decimals. The original capture gave 0.976
for Heart, 0.967 for Bella, 1.074 for Michael, and 1.412 for Nicole. The stored
speaking MIDI and intonation were manual choices informed by the pitch
measurements. The historical logs record no selection rule for those values.
Current captures measure the supplied renderer and installed voice pack.
"""

import argparse
import json
import os
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

if __name__ == "__main__":
    for variable in ("OPENBLAS_NUM_THREADS", "VECLIB_MAXIMUM_THREADS", "OMP_NUM_THREADS"):
        os.environ[variable] = "1"

import numpy as np
import parselmouth

from imitate_voice import RATE, decode_audio, digest, invoke, read_limited, read_timing

SCORE = Path(__file__).with_name("voice_corpus") / "speech.tsv"
PROMPTS = 44
ACTORS = ("af_heart", "af_bella", "am_michael", "af_nicole")
BASELINE = "physical"


@dataclass(frozen=True)
class Take:
    seconds: float
    midi: np.ndarray


def read_score(source):
    prompts = []
    with source.open(encoding="utf-8") as stream:
        for index in range(PROMPTS):
            label = f"story-{index}"
            fields = stream.readline().rstrip("\n").split("\t")
            if len(fields) != 3 or fields[:2] != [label, ""] or not fields[2].strip():
                raise ValueError(f"{source} must supply {label} with blank options and one IPA field")
            prompts.append((label, fields[2]))
    return prompts


def measure(audio):
    samples = np.asarray(audio, dtype=float)
    if samples.ndim != 1 or not samples.size or not np.isfinite(samples).all():
        raise ValueError("expected nonempty, finite mono audio")
    pitch = parselmouth.Sound(samples, RATE).to_pitch_ac(
        time_step=.005, pitch_floor=66, pitch_ceiling=500, silence_threshold=.028,
    ).selected_array["frequency"]
    voiced = pitch[pitch > 0]
    if not voiced.size:
        raise ValueError("no voiced frames in the capture")
    return Take(len(samples) / RATE, 69 + 12 * np.log2(voiced / 440))


def summarize(takes):
    sentences = [(take.seconds, np.median(take.midi), np.mean(take.midi), np.std(take.midi))
                 for take in takes]
    duration, median, mean, spread = np.median(sentences, axis=0)
    pooled = np.concatenate([take.midi for take in takes])
    percentiles = (10, 25, 50, 75, 90)
    pooled_midi = np.percentile(pooled, percentiles).tolist()
    return {
        "median_sentence_seconds": float(duration),
        "median_sentence_midi": float(median),
        "median_sentence_mean_midi": float(mean),
        "median_sentence_sd_semitones": float(spread),
        "pooled_midi_percentiles": dict(zip(percentiles, pooled_midi, strict=True)),
    }


def duration_quartiles(actor, baseline):
    ratios = [take.seconds / base.seconds for take, base in zip(actor, baseline, strict=True)]
    lower, median, upper = np.percentile(ratios, [25, 50, 75]).tolist()
    return {"q1": lower, "median": median, "q3": upper}


def capture(renderer, voice, ipa):
    with tempfile.TemporaryDirectory(prefix="voice-speech-") as directory:
        scratch = Path(directory)
        score = scratch / "score.tsv"
        score.write_text(ipa + "\n", encoding="utf-8")
        output = scratch / "take"
        invoke(renderer, ("capture", voice, score, output))
        samples = read_timing(output / "timing.txt")
        audio = read_limited(output / "reference.f32le", 4 * samples)
        return decode_audio(audio, samples, "reference audio")


def measure_voice(renderer, voice, prompts):
    print(f"Measuring {voice} on {len(prompts)} prompts", file=sys.stderr, flush=True)
    takes = []
    for label, ipa in prompts:
        try:
            takes.append(measure(capture(renderer, voice, ipa)))
        except (OSError, ValueError, parselmouth.PraatError) as error:
            raise ValueError(f"{voice} {label}: {error}") from error
    return takes


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument("--renderer", type=Path, required=True, help="local voice_imitation executable")
    parser.add_argument(
        "--voice", choices=(BASELINE, *ACTORS), action="append",
        help="measure this voice alongside the physical baseline, repeatable (default: all actors)",
    )
    args = parser.parse_args(argv)

    try:
        renderer = args.renderer.resolve(strict=True)
        renderer_hash = digest(renderer)
        prompts = read_score(SCORE)
        baseline = measure_voice(renderer, BASELINE, prompts)
        results = {BASELINE: summarize(baseline)}
        for voice in dict.fromkeys(args.voice or ACTORS):
            if voice != BASELINE:
                takes = measure_voice(renderer, voice, prompts)
                summary = summarize(takes)
                summary["paired_duration_ratio"] = duration_quartiles(takes, baseline)
                results[voice] = summary
        if digest(renderer) != renderer_hash:
            raise ValueError("the renderer changed during measurement")
    except (OSError, ValueError) as error:
        parser.error(str(error))

    report = {"renderer_sha256": renderer_hash, "prompts": len(prompts), "voices": results}
    print(json.dumps(report, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
