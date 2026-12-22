"""Extend the coach's motor program for a written, single-note vocal hold."""

from dataclasses import dataclass, replace

import numpy as np
from voice_coach import Performance
from voice_cues import _score_rows
from voice_motion import HOP, RATE

_DONORS = ((0.70, 1.05), (1.20, 1.50))
_DIPHTHONGS = frozenset("AIOWY")
_VOWELS = _DIPHTHONGS | frozenset("aɑæɐɒʌəɚɜeɛiɪoɔuʊ")
_TRACT_COLUMNS = 23
# Preserve pitch and the two discrete constriction/release commands.
_MOVEMENT = np.r_[0:25, 26:37]


@dataclass(frozen=True)
class Hold:
    """A modified vowel and its donor landmarks, in samples."""

    block: int
    start: int
    end: int
    donor_samples: int
    donor_anchor: int


def _vowels(score):
    nuclei = {}
    for phone in score.phones:
        if phone.nucleus:
            nuclei.setdefault(phone.block, []).append(phone)
    return {
        block: phones[0]
        for block, phones in nuclei.items()
        if len(phones) == 1
        and phones[0].symbol in _VOWELS
        and not phones[0].offglide_samples
    }


def _shorten(text, blocks, seconds):
    lines = []
    block = 0
    for line in text.split("\n"):
        if line.strip() and not line.lstrip().startswith("#"):
            if block in blocks:
                fields = line.split("\t")
                fields[1] = f"{seconds:g}"
                line = "\t".join(fields)
            block += 1
        lines.append(line)
    return "\n".join(lines)


def _ease(unit):
    unit = np.clip(unit, 0.0, 1.0)
    return unit * unit * (3.0 - 2.0 * unit)


def _rounded_positive(value, width):
    return np.where(
        value >= width,
        value,
        np.clip(value + width, 0.0, 2.0 * width) ** 2 / (4.0 * width),
    )


def _donor_clock(elapsed, added, anchor):
    """Insert dwell at the anchor without stretching either vowel edge."""
    width = 0.035 * RATE
    return (
        elapsed
        - _rounded_positive(elapsed - anchor, width)
        + _rounded_positive(elapsed - anchor - added, width)
    )


def _same_phones(original, donor):
    def identity(phone):
        return (
            phone.block,
            phone.symbol,
            phone.nucleus,
            phone.word_start,
            phone.aspiration,
            phone.stress,
        )

    return tuple(map(identity, original.phones)) == tuple(map(identity, donor.phones))


def _anchor(donor, vowel):
    length = vowel.end - vowel.start
    diphthong = vowel.symbol in _DIPHTHONGS
    release = round(0.18 * length) if diphthong else 0
    first = int(np.ceil((vowel.start + 0.20 * length) / HOP))
    stop = int(
        np.floor(
            (vowel.start + min(0.61 * length, length - release - 0.08 * RATE)) / HOP
        )
    )
    if stop <= first + 4:
        return None

    rows = np.arange(first + 2, stop - 1)
    voice = np.minimum.reduce([donor.goal[rows + shift, 70] for shift in range(-2, 3)])
    pressure = _ease((donor.controls[rows, 23] - 300.0) / 240.0)
    closure = _ease((donor.controls[rows, 24] - 0.49) / 0.26)
    confidence = voice * pressure * closure
    preferred = vowel.start + (0.36 if diphthong else 0.44) * length
    score = confidence - 0.35 * abs(rows * HOP - preferred) / length
    best = int(np.argmax(score))
    return int(rows[best] * HOP) if confidence[best] >= 0.45 else None


def _compatible(controls, vowel, donor_anchor):
    """Reject a large shift in tract loading or laryngeal operating point."""
    length = vowel.end - vowel.start
    first = round((vowel.start + 0.25 * length) / HOP)
    stop = round((vowel.start + 0.55 * length) / HOP)
    center = np.median(controls[first : max(first + 1, stop)], axis=0)
    lips = (donor_anchor[20:22] + 25.0) / (center[20:22] + 25.0)
    shift = abs(donor_anchor[[23, 24, 26, 27]] - center[[23, 24, 26, 27]])
    limits = (0.26 * max(250.0, center[23]), 0.12, 0.30, 0.28)
    return bool(
        np.all((lips >= 1.0 / 3.0) & (lips <= 3.0))
        and np.count_nonzero(shift > limits) < 2
    )


def _extend(controls, vowel, donor, short):
    donor_length = short.end - short.start
    length = vowel.end - vowel.start
    if donor_length < 0.23 * RATE or length - donor_length < 0.18 * RATE:
        return None
    pivot = _anchor(donor, short)
    if pivot is None or not _compatible(controls, vowel, donor.controls[pivot // HOP]):
        return None

    rows = np.arange((vowel.start + HOP - 1) // HOP, vowel.end // HOP)
    elapsed = rows * HOP - vowel.start
    weight = _ease((elapsed - 0.035 * RATE) / (0.060 * RATE))
    weight *= _ease((length - elapsed - 0.015 * RATE) / (0.038 * RATE))
    moving = weight > 0.0
    rows, elapsed, weight = rows[moving], elapsed[moving], weight[moving, None]
    query = short.start + np.clip(
        _donor_clock(elapsed, length - donor_length, pivot - short.start),
        0.0,
        donor_length,
    )
    donor_clock = np.arange(donor.score.frame_count) * HOP
    movement = np.column_stack(
        [
            np.interp(query, donor_clock, donor.controls[:, column])
            for column in _MOVEMENT
        ]
    )
    before = controls[rows[:, None], _MOVEMENT]
    mixed = before + weight * (movement - before)
    # Crossfade the oral and velar openings in radius, as the plant does.
    radius = np.sqrt(before[:, :_TRACT_COLUMNS])
    radius += weight * (np.sqrt(movement[:, :_TRACT_COLUMNS]) - radius)
    mixed[:, :_TRACT_COLUMNS] = radius**2
    mixed = mixed.astype(controls.dtype, copy=False)
    if np.array_equal(mixed, before):
        return None
    controls[rows[:, None], _MOVEMENT] = mixed
    return Hold(vowel.block, vowel.start, vowel.end, donor_length, pivot - short.start)


def plan_held(
    coach, text, executable, profile, *, timing=None, native_time=False, intonation=0.86
) -> tuple[Performance, tuple[Hold, ...]]:
    """Plan guarded holds using only the score and the coach.

    A shorter performance supplies a stable gesture inside a fully sung
    single-note vowel. The original clock, pitch and consonant commands
    always own the output. An incompatible donor leaves the original
    movement in place, with no hold record.
    """
    original = coach.plan(
        text,
        executable,
        profile,
        timing=timing,
        native_time=native_time,
        intonation=intonation,
    )
    score = original.score
    written = _score_rows(score)
    pending = {
        block: phone
        for block, phone in _vowels(score).items()
        if len(written[block].lengths) == len(written[block].pitches) == 1
        and written[block].sung == 1.0
    }
    if not pending:
        return original, ()

    controls = original.controls.copy()
    holds = []
    for seconds, minimum in _DONORS:
        blocks = {
            block
            for block, vowel in pending.items()
            if written[block].lengths[0] >= minimum
            and vowel.end - vowel.start >= (seconds + 0.04) * RATE
        }
        if not blocks:
            continue
        try:
            donor = coach.plan(
                _shorten(score.text, blocks, seconds),
                executable,
                profile,
                native_time=native_time,
                intonation=intonation,
            )
        except ValueError:
            # The donor has a different written clock and can be rejected
            # independently of the already valid requested performance.
            continue
        if donor.score.profile != score.profile or not _same_phones(score, donor.score):
            continue

        for block, vowel in _vowels(donor.score).items():
            if block in blocks:
                hold = _extend(controls, pending[block], donor, vowel)
                if hold is not None:
                    holds.append(hold)
                    del pending[block]
    if not holds:
        return original, ()
    return replace(original, controls=controls), tuple(
        sorted(holds, key=lambda item: item.block)
    )
