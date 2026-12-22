"""Transport physical voice controls and store editable, self-contained motion."""

import re
import subprocess
from dataclasses import dataclass
from numbers import Real
from operator import index
from pathlib import Path

import numpy as np

HOP = 120
RATE = 24_000
RESPONSE = 96
TAIL = 12

_LOOKBACK = 5
_TIMEOUT = 60
MIN_SAMPLES = RATE // 20
MAX_SAMPLES = RATE * 20
PROFILES = ("af_heart", "af_bella", "am_michael", "af_nicole")
LISTENER_PROFILES = ("af_heart", "am_michael")
_CONTROLS = (
    *((f"oral_{i:02d}_mm2", 0, 2500) for i in range(22)),
    ("velum_mm2", 0, 400),
    ("pressure_pa", 0, 2000),
    ("adduction_fraction", 0, 1),
    ("pitch_hz", 32, 2100),
    ("tension_relative", -1.5, 1.5),
    ("weight_relative", -1.5, 1.5),
    ("aspiration_fraction", 0, 1),
    ("leakage_fraction", 0, 1),
    ("spread_fraction", 0, 1),
    ("fold_gain_linear", 0, 128),
    ("jet_gain_linear", 0, 128),
    ("jet_position_section", 1, 21),
    ("jet_strength_relative", 0, 2.5),
    ("jet_eddy_fraction", 0, .8),
    ("jet_edge_fraction", 0, 1),
    ("constriction_section", 0, 21),
    ("release_bool", 0, 1),
)
NAMES, _LOW, _HIGH = zip(*_CONTROLS)
MINIMUM = np.asarray(_LOW, dtype=np.float32)
MAXIMUM = np.asarray(_HIGH, dtype=np.float32)
_COLUMNS = len(NAMES)
MEDIAL_NAMES = (*NAMES, "medial_depth_ratio", "medial_rounding_ratio")
MEDIAL_MINIMUM = np.r_[MINIMUM, np.array([.75, .70], dtype=np.float32)]
MEDIAL_MAXIMUM = np.r_[MAXIMUM, np.array([1.25, 1.15], dtype=np.float32)]
_MEDIAL_COLUMNS = len(MEDIAL_NAMES)
_LAYOUTS = {
    _COLUMNS: (NAMES, MINIMUM, MAXIMUM),
    _MEDIAL_COLUMNS: (MEDIAL_NAMES, MEDIAL_MINIMUM, MEDIAL_MAXIMUM),
}
_WIRE = np.dtype("<f4")
_MAGIC = re.compile(r"# voice-motion-v([12])\tprofile=(\w+)\tsamples=([0-9]{1,6})", re.ASCII)
_DECIMAL = re.compile(r"[+-]?(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:[eE][+-]?[0-9]+)?")
MAX_MOTION_BYTES = 5_000_000


def _hops(samples: int) -> int:
    return (samples + HOP - 1) // HOP


def _sample_count(samples: int) -> int:
    try:
        count = index(samples)
    except TypeError as error:
        raise ValueError("samples must be an integer") from error
    if not MIN_SAMPLES <= count <= MAX_SAMPLES:
        raise ValueError("motion must last from 0.05 to 20 seconds")
    return count


def _profile_name(profile: str | None) -> str | None:
    if profile is not None and (not isinstance(profile, str) or profile not in PROFILES):
        raise ValueError("unknown physical voice profile")
    return profile


def _listen_args(profile: str | None, model: Path, semitones: float) -> list[str]:
    if profile not in LISTENER_PROFILES:
        raise ValueError("listener requires the af_heart or am_michael profile")
    if (isinstance(semitones, (bool, np.bool_)) or not isinstance(semitones, Real)
            or not -24. <= semitones <= 24.):
        raise ValueError("semitones must be finite and from -24 to 24")
    return [
        "--capture", "--listen", str(Path(model)), "--profile", profile,
        "--semitones", str(float(semitones)),
    ]


def _floats(values) -> tuple[np.ndarray, np.ndarray]:
    source = np.asarray(values)
    if source.dtype.kind not in "fiu":
        raise ValueError("expected real numeric samples or controls")
    with np.errstate(over="ignore", invalid="ignore"):
        wire = source.astype(_WIRE, order="C", copy=False)
    if not np.isfinite(wire).all():
        raise ValueError("nonfinite samples or controls")
    return source, wire


def _poses(values, samples: int, dimensions: int) -> np.ndarray:
    source, poses = _floats(values)
    if poses.ndim != dimensions or poses.shape[-1] not in _LAYOUTS:
        raise ValueError(f"motion must have {dimensions} dimensions and 39 or 41 controls per row")
    names, low, high = _LAYOUTS[poses.shape[-1]]
    if not _hops(samples + RESPONSE) <= poses.shape[-2] <= _hops(samples) + TAIL:
        raise ValueError("motion does not contain a valid number of hops for this duration")
    if dimensions == 3 and poses.shape[0] == 0:
        raise ValueError("batch must contain at least one take")
    bad = (poses < low) | (poses > high)
    if bad.any():
        column = np.nonzero(bad)[-1][0]
        raise ValueError(f"{names[column]} is outside the physical limits")
    discrete = source[..., _COLUMNS - 2:_COLUMNS]
    if np.any(discrete != np.trunc(discrete)):
        raise ValueError("constriction section and release must be integers")
    return poses


@dataclass(frozen=True, slots=True)
class Renderer:
    """Capture or replay one fixed-length take using the voice_mirror executable."""

    executable: Path
    profile: str | None
    samples: int

    def __post_init__(self):
        object.__setattr__(self, "executable", Path(self.executable).resolve())
        object.__setattr__(self, "profile", _profile_name(self.profile))
        object.__setattr__(self, "samples", _sample_count(self.samples))

    def _run(self, args: list[str], data: np.ndarray, shape: tuple[int, ...], *, timeout=_TIMEOUT) -> np.ndarray:
        try:
            result = subprocess.run(
                [str(self.executable), *args],
                input=data.tobytes(),
                capture_output=True,
                check=True,
                timeout=timeout,
            )
        except subprocess.CalledProcessError as error:
            reason = error.stderr.decode("utf-8", errors="replace").strip()
            raise RuntimeError(f"voice_mirror exited with status {error.returncode}: {reason}") from error
        except (OSError, subprocess.TimeoutExpired) as error:
            raise RuntimeError(f"could not run voice_mirror: {error}") from error
        if len(result.stdout) != _WIRE.itemsize * int(np.prod(shape, dtype=np.int64)):
            raise RuntimeError("voice_mirror returned an incorrect output length")
        output = np.frombuffer(result.stdout, dtype=_WIRE).reshape(shape)
        if not np.isfinite(output).all():
            raise RuntimeError("voice_mirror returned nonfinite output")
        return output

    def capture(self, wave, model: Path, scale: float = 1.) -> np.ndarray:
        """Capture the audible region and TAIL extra rows for optimization."""
        if isinstance(scale, (bool, np.bool_)) or not .65 <= float(scale) <= 1.45:
            raise ValueError("analysis scale must be finite and from 0.65 to 1.45")
        _, audio = _floats(wave)
        if audio.shape != (self.samples,):
            raise ValueError("capture needs one mono waveform of the configured sample count")
        frames = _hops(self.samples) + TAIL
        padded = np.zeros((frames + _LOOKBACK - 1) * HOP, dtype=_WIRE)
        padded[:self.samples] = audio
        output = self._run(
            ["--capture", "--model", str(Path(model)), "--analysis-scale", str(float(scale))],
            padded,
            (frames, _COLUMNS),
        )
        return _poses(output, self.samples, 2).astype(np.float32, copy=True)

    def listen(self, wave, model: Path, semitones: float = 0.) -> np.ndarray:
        """Capture aligned listener controls, including the final replay command."""
        args = _listen_args(self.profile, model, semitones)
        _, audio = _floats(wave)
        if audio.shape != (self.samples,):
            raise ValueError("listening needs one mono waveform of the configured sample count")
        # The native stream drains its history at EOF, including partial hops.
        rows = self._run(args, audio, (_hops(self.samples) + 1, _COLUMNS))
        return _poses(rows, self.samples, 2).astype(np.float32, copy=True)

    def follow(self, wave, passes: int, *, timing="standard", frication=False,
               aspirated_vowels=False, quiet_notes=False) -> np.ndarray:
        """Follow mono audio with measured physical postures and a bounded delay.

        Enabling frication refines strong oral noise during tracking.
        Enabling aspirated vowels matches unvoiced color with diffuse breath.
        Quiet notes can retain periodic drive after a much louder passage.
        The returned rows replay through the ordinary physical renderer.
        """
        if isinstance(passes, (bool, np.bool_)) or not isinstance(passes, (int, np.integer)) or not 0 <= passes <= 3:
            raise ValueError("stream correction passes must be an integer from 0 to 3")
        _, audio = _floats(wave)
        if audio.shape != (self.samples,):
            raise ValueError("streaming needs one mono waveform of the configured sample count")
        if timing not in ("standard", "responsive"):
            raise ValueError("stream timing must be standard or responsive")
        if not isinstance(frication, (bool, np.bool_)):
            raise ValueError("frication must be a boolean")
        if not isinstance(aspirated_vowels, (bool, np.bool_)):
            raise ValueError("aspirated_vowels must be a boolean")
        if not isinstance(quiet_notes, (bool, np.bool_)):
            raise ValueError("quiet_notes must be a boolean")
        args = ["--capture", "--geometry", str(passes)]
        if frication:
            args.append("--frication")
        if aspirated_vowels:
            args.append("--aspirated-vowels")
        if quiet_notes:
            args.append("--quiet-notes")
        if timing == "responsive":
            args += ["--timing", timing]
        if self.profile is not None:
            args += ["--profile", self.profile]
        # The controller drains its own history, including one extra command
        # needed for the last RESPONSE samples. Allow time for probe setup
        # and for each pass to play five moving instruments per block.
        frames = _hops(self.samples) + 1
        timeout = _TIMEOUT + (1 + 5 * passes) * self.samples / RATE
        rows = self._run(args, audio, (frames, _COLUMNS), timeout=timeout)
        return _poses(rows, self.samples, 2).astype(np.float32, copy=True)

    def reflex(self, rate: float, variation: float, seed: int, count: int) -> np.ndarray:
        """Return one normalized laryngeal excursion for each requested 5 ms hop."""
        if (isinstance(rate, (bool, np.bool_)) or not 3.5 <= rate <= 8.25
                or isinstance(variation, (bool, np.bool_)) or not 0. <= variation <= .35):
            raise ValueError("expected a rate of 3.5–8.25 Hz and motor variation from 0 to 0.35")
        for value, label, limit in ((seed, "seed", 2**32 - 1), (count, "hop count", 4200)):
            if (not isinstance(value, (int, np.integer)) or isinstance(value, (bool, np.bool_))
                    or not 1 <= value <= limit):
                raise ValueError(f"motor {label} must be an integer from 1 to {limit}")
        args = ["--reflex", str(rate), str(variation), str(seed), str(count)]
        return self._run(args, np.empty(0, dtype=_WIRE), (count,))

    def tract_response(self, areas, frequencies) -> tuple[np.ndarray, np.ndarray]:
        """Return fixed-flow radiation in dB and its 23 width derivatives.

        Each row holds the 22 oral areas and the velum area in mm². Supply
        one frequency grid per row or one shared grid. Slopes use log oral
        widths and the square root of the velum area in cm².
        """
        _, geometry = _floats(areas)
        _, hz = _floats(frequencies)
        if geometry.ndim != 2 or geometry.shape[1] != 23 or not len(geometry):
            raise ValueError("expected one or more rows of 23 tract areas")
        if (geometry < 0).any() or (geometry > MAXIMUM[:23]).any():
            raise ValueError("tract area is outside the physical limits")
        if hz.ndim == 1:
            hz = np.broadcast_to(hz, (len(geometry), len(hz)))
        if hz.ndim != 2 or len(hz) != len(geometry) or not 1 <= hz.shape[1] <= 64:
            raise ValueError("expected 1 to 64 frequencies per tract row")
        if (hz < 0).any() or (hz > RATE).any():
            raise ValueError("tract frequencies must be from 0 to 24000 Hz")

        args = ["--tract-slopes", str(hz.shape[1]), "--with-gain"]
        if self.profile is not None:
            args += ["--profile", self.profile]
        rows = np.column_stack((geometry, hz)).astype(_WIRE, copy=False)
        response = self._run(args, rows, (*hz.shape, 24))
        return response[..., -1], response[..., :-1]

    def _replay(self, poses: np.ndarray, batched: bool) -> np.ndarray:
        takes, frames = poses.shape[:2]
        args = ["--replay"]
        if poses.shape[-1] == _MEDIAL_COLUMNS:
            args.append("--medial")
        if self.profile is not None:
            args += ["--profile", self.profile]
        if batched:
            args += ["--batch-frames", str(frames)]
        audio = self._run(args, poses, (takes, frames * HOP))
        return audio[:, RESPONSE:RESPONSE + self.samples].astype(np.float32, copy=True)

    def render(self, poses) -> np.ndarray:
        """Replay a single take and remove the instrument's response lead."""
        return self._replay(_poses(poses, self.samples, 2)[None, ...], batched=False)[0]

    def batch(self, poses) -> np.ndarray:
        """Replay independent takes with one subprocess and a fresh state per take."""
        return self._replay(_poses(poses, self.samples, 3), batched=True)


def encode_motion(poses, samples: int, profile: str | None) -> bytes:
    """Serialize just the audible region as a float32-round-tripping TSV."""
    samples = _sample_count(samples)
    profile = _profile_name(profile)
    poses = _poses(poses, samples, 2)[:_hops(samples + RESPONSE)]
    columns = poses.shape[-1]
    version = 2 if columns == _MEDIAL_COLUMNS else 1
    names = _LAYOUTS[columns][0]
    lines = [f"# voice-motion-v{version}\tprofile={profile or 'generic'}\tsamples={samples}",
             "\t".join(("time_ms", *names))]
    for hop, row in enumerate(poses):
        fields = "\t".join(format(float(value), ".9g") for value in row)
        lines.append(f"{hop * 5}\t{fields}")
    return ("\n".join(lines) + "\n").encode("ascii")


def read_motion(path: Path) -> tuple[np.ndarray, int, str | None]:
    """Read a bounded v1 or v2 gesture file without external metadata."""
    with Path(path).open("rb") as stream:
        data = stream.read(MAX_MOTION_BYTES + 1)
    return decode_motion(data)


def decode_motion(data: bytes) -> tuple[np.ndarray, int, str | None]:
    """Validate a snapshot before changing any part of the performance."""
    if len(data) > MAX_MOTION_BYTES:
        raise ValueError("motion file is too large")
    lines = data.decode("ascii").splitlines()
    version = _MAGIC.fullmatch(lines[0]) if lines else None
    if version is None or len(lines) < 2:
        raise ValueError("invalid voice-motion version or column header")
    version_number, name, count = version.groups()
    columns = _COLUMNS if version_number == "1" else _MEDIAL_COLUMNS
    if lines[1] != "\t".join(("time_ms", *_LAYOUTS[columns][0])):
        raise ValueError("invalid voice-motion version or column header")
    profile = _profile_name(None if name == "generic" else name)
    samples = _sample_count(int(count))
    frames = _hops(samples + RESPONSE)
    if len(lines) != frames + 2:
        raise ValueError("motion file has the wrong number of rows for its duration")
    values = np.empty((frames, columns), dtype=np.float64)
    for hop, line in enumerate(lines[2:]):
        time_ms, *fields = line.split("\t")
        if time_ms != str(hop * 5) or len(fields) != columns:
            raise ValueError(f"motion row {hop + 1} must contain its 5 ms timestamp and {columns} controls")
        if not all(_DECIMAL.fullmatch(field) for field in fields):
            raise ValueError(f"motion row {hop + 1} contains an invalid number")
        values[hop] = [float(field) for field in fields]
    return _poses(values, samples, 2).astype(np.float32, copy=False), samples, profile
