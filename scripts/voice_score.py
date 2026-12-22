#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12,<3.14"
# dependencies = ["numpy==2.5.5", "scipy==1.18.1", "praat-parselmouth==0.4.7"]
# ///
"""Inspect, perform and edit a physical IPA score without a voice pack."""

import argparse
import json
import math
import operator
import os
import re
import tempfile
from dataclasses import dataclass
from pathlib import Path

import numpy as np
from imitate_voice import (
    COLUMNS,
    DEFAULT_MOTOR_NOISE,
    HEADER,
    HOP,
    MAX_SAMPLES,
    MAX_SCORE_BYTES,
    MAX_TIMING_BYTES,
    MOTOR_SETTING,
    RATE,
    WIRE_MAX,
    WIRE_MIN,
    control_count,
    decode_audio,
    encode_controls,
    encode_gestures,
    invoke,
    read_gestures,
    read_limited,
    validate_motor_noise,
    validate_seed,
    write_wav,
)

PLAN_VERSION = b"physical-score-v1"
GESTURE_VERSION = b"# physical-score-gestures-v1"
BUNDLE_VERSION = "physical-score-bundle-v1"
MAX_PLAN_BYTES = 8 * 1024 * 1024
DEFAULT_EXECUTABLE = Path("target/release/examples/voice_imitation")
NEUTRAL = np.array(
    [0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, *([1.0] * 12), 0.0, 0.0, 0.0, 0.0],
    dtype=np.float32,
)
NEUTRAL.flags.writeable = False
WIRE_LOWER = WIRE_MIN.astype(np.float32)
WIRE_UPPER = WIRE_MAX.astype(np.float32)
UNSIGNED = re.compile(rb"(?:0|[1-9][0-9]{0,8})")
DECIMAL = re.compile(rb"[+-]?(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:[eE][+-]?[0-9]+)?")


@dataclass(frozen=True)
class Phone:
    """One native phone in score order, with half-open sample bounds."""

    symbol: str
    start: int
    end: int
    block: int
    stress: float
    word_start: bool
    nucleus: bool
    aspiration: bool
    offglide_samples: int


def bounded_unsigned(value):
    if UNSIGNED.fullmatch(value) is None:
        raise ValueError("expected an unsigned decimal integer")
    return int(value)


def decimal(value):
    if DECIMAL.fullmatch(value) is None:
        raise ValueError("expected a finite decimal")
    number = float(value)
    if not math.isfinite(number):
        raise ValueError("expected a finite decimal")
    return number


def boolean(value):
    if value not in (b"0", b"1"):
        raise ValueError("expected a 0 or 1 flag")
    return value == b"1"


def integer(value, message):
    """Accept integer scalars (including NumPy counts), excluding truth values."""
    try:
        if isinstance(value, (bool, np.bool_)):
            raise TypeError("a flag is not a count")
        return operator.index(value)
    except TypeError as error:
        raise ValueError(message) from error


def timing_bytes(durations):
    """Validate the physical timing wire independently of legacy fitting."""
    try:
        values = iter(durations)
    except TypeError as error:
        raise ValueError("timing needs a sequence of positive sample durations") from error
    sequence = []
    total = size = 0
    for duration in values:
        count = integer(duration, "durations must be positive integer sample counts")
        if not 1 <= count <= MAX_SAMPLES or total + count > MAX_SAMPLES:
            raise ValueError(f"durations must be positive and total at most {MAX_SAMPLES} samples")
        total += count
        field = f"{count}\n".encode("ascii")
        size += len(field)
        if size > MAX_TIMING_BYTES:
            raise ValueError(f"timing exceeds the {MAX_TIMING_BYTES}-byte limit")
        sequence.append(field)
    if not sequence:
        raise ValueError("timing needs at least one duration")
    return b"".join(sequence)


def load_durations(filename):
    fields = read_limited(Path(filename), MAX_TIMING_BYTES).split()
    values = tuple(bounded_unsigned(field) for field in fields)
    timing_bytes(values)
    return values


def parse_plan(data):
    """Decode and validate every row of the physical-score-v1 response."""
    if len(data) > MAX_PLAN_BYTES or not data.endswith(b"\n"):
        raise ValueError("physical score plan exceeds its size or framing limit")
    header, *rows = (line.removesuffix(b"\r") for line in data[:-1].split(b"\n"))
    fields = header.split(b"\t")
    if len(fields) != 6 or fields[0] != PLAN_VERSION:
        raise ValueError("expected a physical-score-v1 plan header")
    rate, step, samples, phone_count, frame_count = map(bounded_unsigned, fields[1:])
    if (
        rate != RATE
        or step != HOP
        or not 1 <= phone_count <= samples <= MAX_SAMPLES
        or frame_count != control_count(samples)
        or len(rows) != phone_count + frame_count
    ):
        raise ValueError("invalid physical score plan clock or row count")
    phones = []
    end, block = 0, -1
    for row in rows[:phone_count]:
        fields = row.split(b"\t")
        if len(fields) != 10 or fields[0] != b"phone":
            raise ValueError("invalid phone row in physical score plan")
        symbol = fields[1].decode("utf-8")
        start, stop, index = map(bounded_unsigned, fields[2:5])
        stress = decimal(fields[5])
        word_start, nucleus, aspiration = map(boolean, fields[6:9])
        offglide = bounded_unsigned(fields[9])
        if (
            not (symbol == " " or (len(symbol) == 1 and symbol.isalpha()))
            or not end == start < stop <= samples
            or not block <= index <= block + 1
            or not 0.0 <= stress <= 1.0
            or offglide >= stop - start
            or (offglide and not nucleus)
            or (nucleus and aspiration)
            or (symbol == " " and (stress or word_start or nucleus or aspiration))
        ):
            raise ValueError("invalid phone fields or noncontiguous score clock")
        phones.append(
            Phone(
                symbol,
                start,
                stop,
                index,
                float(np.float32(stress)),
                word_start,
                nucleus,
                aspiration,
                offglide,
            )
        )
        end, block = stop, index
    if end != samples:
        raise ValueError("phone clock does not span the planned waveform")

    frames = np.empty((frame_count, 2), dtype=np.float32)
    phone = 0
    for index, row in enumerate(rows[phone_count:]):
        fields = row.split(b"\t")
        if len(fields) != 3 or fields[0] != b"pitch":
            raise ValueError("invalid pitch row in physical score plan")
        pitch_hz, sung = map(decimal, fields[1:])
        sample = min(index * HOP, samples - 1)
        while sample >= phones[phone].end:
            phone += 1
        if phones[phone].symbol == " ":
            valid = pitch_hz == 0.0 and sung == 0.0
        else:
            valid = WIRE_MIN[0] <= pitch_hz <= WIRE_MAX[0] and 0.0 <= sung <= 1.0
        if not valid:
            raise ValueError("pitch or sung amount disagrees with the physical score clock")
        frames[index] = pitch_hz, sung
    frames.flags.writeable = False
    return tuple(phones), frames


def guided_controls(controls, count):
    """Respect the renderer's float32 bounds and reserve exact zero for score pitch."""
    array = np.asarray(controls)
    if array.shape != (count, len(COLUMNS)) or array.dtype.kind not in "fiu":
        raise ValueError(f"expected {count} gesture rows of {len(COLUMNS)} real numbers")
    with np.errstate(over="ignore", under="ignore", invalid="ignore"):
        wire = array.astype(np.float32, copy=False)
    if not np.isfinite(wire).all():
        raise ValueError("gesture values must be finite float32 numbers")
    outside = (wire < WIRE_LOWER) | (wire > WIRE_UPPER)
    # A tiny explicit pitch that underflows to zero is still an invalid pitch.
    outside[:, 0] &= (wire[:, 0] != 0.0) | (array[:, 0] != 0.0)
    if outside.any():
        row, column = np.argwhere(outside)[0]
        raise ValueError(f"{COLUMNS[column]} on gesture row {row + 1} is out of range")
    return wire


def seed_value(seed):
    return None if seed is None else validate_seed(integer(seed, "noise seed must be an integer"))


def motor_noise_value(value):
    if isinstance(value, np.bool_) or (isinstance(value, np.ndarray) and value.ndim != 0):
        raise ValueError("motor noise must be a finite number from 0 to 1")
    return validate_motor_noise(value)


class Score:
    """A physical IPA score with a sample clock and a 5 ms movement grid.

    Use neutral_motion() for a writable copy of the body's default controls.
    Setting pitch_hz to zero follows the score at full sample resolution.
    """

    def __init__(self, text, executable=DEFAULT_EXECUTABLE, profile="generic", durations=None):
        if not isinstance(text, str) or not text.strip():
            raise ValueError("score must contain nonempty UTF-8 text")
        if not isinstance(profile, str) or not profile or any(c in profile for c in "\0\r\n"):
            raise ValueError("physical profile must be a nonempty name")
        score = text.encode("utf-8")
        if len(score) > MAX_SCORE_BYTES:
            raise ValueError(f"score exceeds the {MAX_SCORE_BYTES}-byte limit")
        timing = None if durations is None else timing_bytes(durations)
        self._score = score
        self._executable = Path(executable).resolve()
        self._profile = profile
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            score_path = root / "score.tsv"
            score_path.write_bytes(score)
            arguments = ("plan", profile, score_path)
            if timing is not None:
                timing_path = root / "timing.txt"
                timing_path.write_bytes(timing)
                arguments += (timing_path,)
            data = invoke(self._executable, arguments, limit=MAX_PLAN_BYTES)
        self._phones, plan = parse_plan(data)
        clock = timing_bytes(phone.end - phone.start for phone in self._phones)
        if timing is not None and timing != clock:
            raise ValueError("renderer returned a different timing from the one requested")
        self._timing = clock
        self._durations = np.array([p.end - p.start for p in self._phones], dtype=np.uint32)
        self._durations.flags.writeable = False
        self._plan = plan

    @property
    def text(self):
        """The original IPA score, including timing and melodic instructions."""
        return self._score.decode("utf-8")

    @property
    def phones(self):
        return self._phones

    @property
    def profile(self):
        return self._profile

    @property
    def samples(self):
        return self._phones[-1].end

    @property
    def durations(self):
        return self._durations.view()

    @property
    def frame_count(self):
        return len(self._plan)

    @property
    def pitch_hz(self):
        return self._plan[:, 0]

    @property
    def sung(self):
        return self._plan[:, 1]

    def neutral_motion(self):
        """Writable 24-column rows that keep the score pitch at every sample."""
        return np.broadcast_to(NEUTRAL, (self.frame_count, len(COLUMNS))).copy()

    def render(self, controls=None, *, seed=None, motor_noise=DEFAULT_MOTOR_NOISE):
        """Render mono float32 through the guided physical wire."""
        rows = self.neutral_motion() if controls is None else guided_controls(controls, self.frame_count)
        seed, motor_noise = seed_value(seed), motor_noise_value(motor_noise)
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            score, timing = root / "score.tsv", root / "timing.txt"
            score.write_bytes(self._score)
            timing.write_bytes(self._timing)
            arguments = ("play", self.profile, score, timing)
            if seed is not None:
                arguments += (seed,)
            if motor_noise != DEFAULT_MOTOR_NOISE:
                arguments += ("--motor-noise", motor_noise)
            data = invoke(
                self._executable, arguments, data=encode_controls(rows), limit=4 * self.samples
            )
        return decode_audio(data, self.samples, "physical score playback")


def load_motion(path, count):
    """Read guided gestures, or validate positive-pitch legacy motion separately."""
    path = Path(path)
    data = read_limited(path, 100 + len(HEADER) + count * len(COLUMNS) * 20)
    version, _, rest = data.partition(b"\n")
    if version.rstrip(b"\r") != GESTURE_VERSION:
        return read_gestures(path, count)
    header, _, body = rest.partition(b"\n")
    if header.rstrip(b"\r") != HEADER.encode("ascii"):
        raise ValueError("guided gestures require the exact 24-column header")
    motor_noise = DEFAULT_MOTOR_NOISE
    if body.startswith(MOTOR_SETTING):
        setting, _, body = body.partition(b"\n")
        motor_noise = motor_noise_value(decimal(setting.removeprefix(MOTOR_SETTING).rstrip(b"\r")))
    rows = [row.split(b"\t") for row in body.splitlines()]
    if len(rows) != count or any(len(row) != len(COLUMNS) for row in rows):
        raise ValueError(f"expected {count} gesture rows of {len(COLUMNS)} tab-separated values")
    controls = np.array([[decimal(value) for value in row] for row in rows])
    return guided_controls(controls, count), motor_noise


def create_bundle(destination, plan, controls=None, *, seed=None, motor_noise=DEFAULT_MOTOR_NOISE):
    """Publish a new editable score directory, with settings as its final file."""
    destination = Path(destination)
    if os.path.lexists(destination):
        raise FileExistsError(f"output already exists: {destination}")
    seed, motor_noise = seed_value(seed), motor_noise_value(motor_noise)
    controls = plan.neutral_motion() if controls is None else guided_controls(controls, plan.frame_count)
    wave = plan.render(controls, seed=seed, motor_noise=motor_noise)
    with tempfile.TemporaryDirectory(dir=destination.parent) as folder:
        stage = Path(folder)
        (stage / "score.tsv").write_bytes(plan._score)
        (stage / "timing.txt").write_bytes(plan._timing)
        (stage / "gestures.tsv").write_bytes(
            GESTURE_VERSION + b"\n" + encode_gestures(controls, motor_noise)
        )
        write_wav(stage / "physical.wav", wave)
        settings = {"format": BUNDLE_VERSION, "profile": plan.profile, "seed": seed}
        (stage / "settings.json").write_text(json.dumps(settings, indent=2) + "\n", encoding="utf-8")
        # mkdir claims a new directory exclusively, including against an
        # already-existing empty directory. Link the receipt last.
        destination.mkdir()
        linked = []
        try:
            for name in ("score.tsv", "timing.txt", "gestures.tsv", "physical.wav", "settings.json"):
                output = destination / name
                os.link(stage / name, output)
                linked.append(output)
        except BaseException:
            for output in linked:
                output.unlink()
            if not any(destination.iterdir()):
                destination.rmdir()
            raise


def replay_bundle(directory, destination, executable, *, profile=None, seed=None, motor_noise=None):
    """Play the edited bundle into a new WAV, preserving stored options by default."""
    directory, destination = Path(directory), Path(destination)
    if os.path.lexists(destination):
        raise FileExistsError(f"output already exists: {destination}")
    settings = json.loads(read_limited(directory / "settings.json", 4096))
    if (
        not isinstance(settings, dict)
        or set(settings) != {"format", "profile", "seed"}
        or settings["format"] != BUNDLE_VERSION
    ):
        raise ValueError("unknown or incomplete physical score bundle settings")
    text = read_limited(directory / "score.tsv", MAX_SCORE_BYTES).decode("utf-8")
    plan = Score(
        text,
        executable,
        settings["profile"] if profile is None else profile,
        load_durations(directory / "timing.txt"),
    )
    controls, saved_motor_noise = load_motion(directory / "gestures.tsv", plan.frame_count)
    wave = plan.render(
        controls,
        seed=settings["seed"] if seed is None else seed,
        motor_noise=saved_motor_noise if motor_noise is None else motor_noise,
    )
    with tempfile.TemporaryDirectory(dir=destination.parent) as folder:
        stage = Path(folder) / "physical.wav"
        write_wav(stage, wave)
        os.link(stage, destination)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    render = commands.add_parser("render", help="perform IPA and save editable gestures")
    render.add_argument("score", type=Path)
    render.add_argument("output", type=Path)
    render.add_argument("--timing", type=Path, help="use positive sample counts to retime phones")
    replay = commands.add_parser("replay", help="replay a bundle into a new WAV")
    replay.add_argument("bundle", type=Path)
    replay.add_argument("output", type=Path)
    for command in (render, replay):
        command.add_argument(
            "--executable",
            type=Path,
            default=DEFAULT_EXECUTABLE,
            help="path to the voice_imitation example",
        )
        command.add_argument("--profile", help="physical profile name")
        command.add_argument("--seed", type=int)
        command.add_argument("--motor-noise", metavar="N", help="automatic movement amount from 0 to 1")
    options = parser.parse_args()
    try:
        if options.command == "render":
            text = read_limited(options.score, MAX_SCORE_BYTES).decode("utf-8")
            durations = None if options.timing is None else load_durations(options.timing)
            score = Score(
                text,
                options.executable,
                "generic" if options.profile is None else options.profile,
                durations,
            )
            motor = DEFAULT_MOTOR_NOISE if options.motor_noise is None else options.motor_noise
            create_bundle(options.output, score, seed=options.seed, motor_noise=motor)
        else:
            replay_bundle(
                options.bundle,
                options.output,
                options.executable,
                profile=options.profile,
                seed=options.seed,
                motor_noise=options.motor_noise,
            )
    except (OSError, ValueError) as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    main()
