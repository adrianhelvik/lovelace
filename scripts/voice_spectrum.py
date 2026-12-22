#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12,<3.14"
# dependencies = ["numpy==2.5.5", "soundfile==0.14.0"]
# ///
"""Export a self-contained listening and FFT comparison for physical takes.

Pass completed imitate_voice.py or trace_voice.py fit, sustain or listen
directories. Open the output HTML locally to compare performances on
each take's original timeline.
"""

import argparse
import base64
import json
import math
from pathlib import Path

import numpy as np
import soundfile as sf

RATE = 24_000
MAX_SECONDS = 20
MIN_SAMPLES = RATE // 20
MAX_SAMPLES = RATE * MAX_SECONDS


def session(title, voice, stages, cursor=0., window_ms=64):
    """Encode a take from a sequence of (label, mono waveform) pairs."""
    if len(stages) < 2:
        raise ValueError("expected a reference and at least one comparison")
    waves = []
    for label, wave in stages:
        samples = np.asarray(wave, dtype=float)
        if samples.ndim != 1 or not MIN_SAMPLES <= samples.size <= MAX_SAMPLES:
            raise ValueError(f"{label} must be a mono take lasting 0.05 to {MAX_SECONDS} seconds")
        if waves and len(samples) != len(waves[0][1]):
            raise ValueError("expected sample-aligned takes of equal length")
        peak = np.max(np.abs(samples))
        if not np.isfinite(peak) or peak == 0.:
            raise ValueError(f"{label} has no usable audio")
        scaled = samples / peak
        waves.append((label, scaled / np.sqrt(np.mean(scaled ** 2))))
    if not 0 <= cursor < len(waves[0][1]) / RATE or not 10 <= window_ms <= 150:
        raise ValueError("invalid starting position or analysis window")

    # Match whole-take RMS. Leave shared headroom even for high crest factors.
    peak = max(np.max(np.abs(wave)) for _, wave in waves)
    gain = min(10 ** (-23 / 20), .96 / peak)
    tracks = []
    for label, wave in waves:
        pcm = np.rint(wave * (32768 * gain)).astype("<i2")
        tracks.append({"name": label, "data": base64.b64encode(pcm).decode("ascii")})
    return {
        "title": title, "voice": voice, "cursor": cursor, "window": window_ms,
        "rms": round(20 * math.log10(gain), 1), "tracks": tracks,
    }


def read_fit(folder):
    metrics = folder / "metrics.json"
    metadata = json.loads(metrics.read_text(encoding="utf-8"))
    voice = metadata.get("reference_voice") if isinstance(metadata, dict) else None
    if not isinstance(voice, str) or not voice.strip():
        raise ValueError(f"{metrics} must name the reference voice")
    if metadata.get("initialization") == "listen":
        tracks = (("reference", "Reference"), ("physical", "Listener"))
    else:
        tracks = (("reference", "Reference"), ("start", "Initial"), ("physical", "Full fit"))
    stages = []
    for key, label in tracks:
        file = folder / f"{key}.wav"
        with sf.SoundFile(file) as audio:
            if audio.samplerate != RATE or audio.channels != 1:
                raise ValueError(f"{file} must be mono 24 kHz audio")
            if not MIN_SAMPLES <= len(audio) <= MAX_SAMPLES:
                raise ValueError(f"{file} must last 0.05 to {MAX_SECONDS} seconds")
            stages.append((label, audio.read()))
    return session(folder.name, voice, stages)


def export(takes, output):
    if not takes:
        raise ValueError("supply at least one comparison")
    template = Path(__file__).with_name("voice_spectrum.html").read_text(encoding="utf-8")
    payload = json.dumps(takes, ensure_ascii=True, separators=(",", ":"), allow_nan=False)
    document = template.replace("/* DATA */", payload.replace("<", "\\u003c"), 1)
    with output.open("x", encoding="utf-8") as stream:
        stream.write(document)


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument("directories", metavar="FIT", nargs="+", type=Path,
                        help="completed imitation fit directory or listener take")
    parser.add_argument("--output", type=Path, required=True, help="new standalone HTML file")
    args = parser.parse_args(argv)
    try:
        export([read_fit(folder) for folder in args.directories], args.output)
    except (OSError, RuntimeError, ValueError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    main()
