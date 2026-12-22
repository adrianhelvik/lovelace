"""Score-only timing, auditory features, and pitch for the physical player."""

from __future__ import annotations

from collections.abc import Mapping
from dataclasses import dataclass
from itertools import groupby, pairwise
from types import MappingProxyType

import numpy as np
from scipy.ndimage import gaussian_filter1d
from voice_score import HOP, MAX_SAMPLES, RATE, Score

CLOCK_VERSION = 2
CUE_COLUMNS = 297
GOAL_COLUMNS = 75
PROFILES = ("af_heart", "am_michael")
_LENGTH_MARKS = frozenset("ː:ˑ\u0306")
_DIPHTHONGS = frozenset("AIOYW")
_NASALS = frozenset("mnŋ")
_STOPS = frozenset("bdɡgptkʔɾ")
_FRICATIVES = frozenset("fvθðszʃʒhʧʤ")
_LIQUIDS = frozenset("lɹɻjw")


@dataclass(frozen=True)
class _TimingGroup:
    start: int
    stop: int
    pinned: bool = False
    budgeted: bool = False
    context: str = "speech"


@dataclass(frozen=True)
class _PhoneFeatures:
    native: np.ndarray
    rows: tuple[dict, ...]
    groups: tuple[_TimingGroup, ...]
    confidence: np.ndarray
    categories: tuple[str, ...]
    nuclei: np.ndarray


@dataclass(frozen=True)
class ClockCoefficients:
    coefficients: Mapping[str, float]
    max_change: float
    pace: Mapping[str, float]


@dataclass(frozen=True)
class _ScoreRow:
    ipa: str
    lengths: tuple[float, ...]
    pitches: tuple[float, ...]
    sung: float

    @property
    def timed(self):
        return bool(self.lengths or self.pitches)

    @property
    def force_native(self):
        return any(char in _LENGTH_MARKS for char in self.ipa)

    def note_boundaries(self, length):
        # Lengths in the score define the fraction of the native scheduled row.
        if len(self.lengths) < 2:
            return ()
        return np.cumsum(self.lengths)[:-1] * length / sum(self.lengths)


def _score_rows(score):
    _profile(score)
    result = []
    for line in score.text.split("\n"):
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        ipa, duration, midi, sung = (line.split("\t") + [""] * 3)[:4]
        lengths = tuple(map(float, duration.split(","))) if duration.strip() else ()
        pitches = tuple(map(float, midi.split(","))) if midi.strip() else ()
        amount = float(sung) if sung.strip() else float(bool(pitches))
        result.append(_ScoreRow(ipa.strip(), lengths, pitches, amount))
    if not result or score.phones[-1].block + 1 != len(result):
        raise ValueError("IPA TSV rows do not match the native Score plan")
    return tuple(result)


def _profile(score):
    if score.profile not in PROFILES:
        raise ValueError("the score controller supports af_heart and am_michael")
    return score.profile


def _phone_class(phone):
    symbol = phone.symbol
    if symbol == " ":
        return "pause"
    if phone.aspiration:
        return "aspiration"
    if phone.nucleus:
        if symbol in "əɚ":
            return "reduced"
        if symbol in _NASALS:
            return "syllabic"
        return "diphthong" if symbol in _DIPHTHONGS else "vowel"
    for name, symbols in (
        ("nasal", _NASALS),
        ("stop", _STOPS),
        ("fricative", _FRICATIVES),
        ("liquid", _LIQUIDS),
    ):
        if symbol in symbols:
            return name
    return "other"


def _constraints(score, phones, native):
    end = np.cumsum(native)
    start = end - native
    groups = []
    cue = {i for i, row in enumerate(score) if row.pitches}
    first_cue = min(cue, default=len(score))
    last_cue = max(cue, default=-1)

    def speech_group(left, right):
        before = bool(cue) and phones[left].block < first_cue
        after = bool(cue) and phones[right - 1].block > last_cue
        context = "entry" if before else "return" if after else "bridge" if cue else "speech"
        return _TimingGroup(left, right, context=context)

    pending = None
    index = 0
    for block, run in groupby(phones, key=lambda p: p.block):
        row = score[block]
        members = tuple(run)
        stop = index + len(members)
        if (
            not row.timed
            and not row.force_native
            and not any(p.symbol == " " or p.offglide_samples for p in members)
        ):
            pending = index if pending is None else pending
            index = stop
            continue
        if pending is not None:
            groups.append(speech_group(pending, index))
            pending = None
        if row.force_native or (row.pitches and not row.lengths):
            groups.append(_TimingGroup(index, stop, pinned=True, budgeted=True, context="written"))
        else:
            # A note landmark internal to a phone fixes its source and
            # destination. Landmarks at phone boundaries constrain the sums.
            pinned = np.asarray([p.symbol == " " or p.offglide_samples > 0 for p in members], dtype=bool)
            cuts = {index, stop}
            for offset in row.note_boundaries(end[stop - 1] - start[index]):
                boundary = start[index] + offset
                exact = np.flatnonzero(abs(end[index:stop] - boundary) <= 0.51)
                if exact.size:
                    cuts.add(index + int(exact[0]) + 1)
                else:
                    phone = int(np.searchsorted(end, boundary))
                    pinned[phone - index] = True
            for location in np.flatnonzero(pinned):
                cuts.update((index + int(location), index + int(location) + 1))
            boundaries = sorted(cuts)
            for left, right in pairwise(boundaries):
                if pinned[left - index] or row.timed:
                    groups.append(
                        _TimingGroup(
                            left,
                            right,
                            pinned=bool(pinned[left - index]),
                            budgeted=True,
                            context="written",
                        )
                    )
                else:
                    groups.append(speech_group(left, right))
        index = stop
    if pending is not None:
        groups.append(speech_group(pending, len(phones)))
    return tuple(groups)


def _describe(score):
    rows = _score_rows(score)
    phones, profile = score.phones, score.profile
    native = score.durations.astype(np.int64)
    groups = _constraints(rows, phones, native)
    confidence = np.ones(len(phones))
    for block, group in groupby(enumerate(phones), key=lambda item: item[1].block):
        items = tuple(group)
        left, right = items[0][0], items[-1][0] + 1
        if rows[block].timed:
            duration = native[left:right].sum() / RATE
            confidence[left:right] = min(
                1.0,
                max(0.0, (duration - 0.04) / 0.08),
                max(0.0, (3.0 - duration) / 1.45),
            )
    start = np.asarray([p.start for p in phones])
    symbols = [p.symbol for p in phones]
    kinds = [_phone_class(p) for p in phones]
    nuclei_flags = np.asarray([p.nucleus for p in phones], dtype=bool)
    contexts = {i: g.context for g in groups for i in range(g.start, g.stop)}
    word_break = np.array(
        [
            i == 0
            or p.word_start
            or p.symbol == " "
            or phones[i - 1].symbol == " "
            or p.block != phones[i - 1].block
            for i, p in enumerate(phones)
        ]
    )
    anchors = np.r_[np.flatnonzero(word_break), len(phones)]
    phrase = (
        "speech"
        if not any(row.pitches or row.sung for row in rows)
        else ("mixed" if any(not row.timed and row.ipa != "_" for row in rows) else "sung")
    )
    words = [(left, right) for left, right in pairwise(anchors) if symbols[left] != " "]
    nucleus_count = sum(p.nucleus for p in phones)
    samples = native.sum()
    features = [{} for _ in phones]
    for word, (left, right) in enumerate(words):
        nuclei = [i for i in range(left, right) if phones[i].nucleus]
        for i in range(left, right):
            phone = phones[i]
            row = rows[phone.block]
            kind = kinds[i]
            prev = kinds[i - 1] if i else "edge"
            next_ = kinds[i + 1] if i + 1 < len(phones) else "edge"
            if phone.nucleus:
                position = "nucleus"
            elif not nuclei or i < nuclei[0]:
                position = "onset"
            else:
                position = "coda" if i > nuclei[-1] else "medial"
            sung = row.sung
            duration = np.clip(np.log(native[i] / (RATE * 0.09)), -1.5, 1.6)
            local = float(np.clip((start[i] / samples) * 2.0 - 1.0, -1.0, 1.0))
            phrase_edge = "first" if word == 0 else "last" if word == len(words) - 1 else "middle"
            fea = {
                "intercept": 1.0,
                f"class={kind}": 1.0,
                f"phone={phone.symbol}": 1.0,
                f"position={position}": 1.0,
                f"class_position={kind}/{position}": 1.0,
                f"prev={prev}": 1.0,
                f"next={next_}": 1.0,
                f"edge={phrase_edge}": 1.0,
                f"class_edge={kind}/{phrase_edge}": 1.0,
                f"class_timed={kind}/{int(row.timed)}": 1.0,
                f"phrase={phrase}": 1.0,
                "stress": float(phone.stress),
                "duration": float(duration),
                f"class_duration={kind}": float(duration),
                "progress": local,
                "sung": sung,
                f"class_sung={kind}": sung,
                "word_start": float(i == left),
                "word_end": float(i == right - 1),
                "cluster": float(min(right - left, 8) / 4.0),
                "phrase_nuclei": min(nucleus_count, 16) / 8.0,
                f"class_context={kind}/{contexts[i]}": 1.0,
                f"class_prev={kind}/{prev}": 1.0,
                f"class_next={kind}/{next_}": 1.0,
                f"class_word_end={kind}": float(i == right - 1),
                f"class_word_start={kind}": float(i == left),
                f"class_phrase_start={kind}": float(i == 0),
                f"class_phrase_end={kind}": float(i == len(phones) - 1),
                f"class_nuclei={kind}": min(len(nuclei), 4) / 2.0,
                f"class_before_vowel={kind}": float(i + 1 < right and phones[i + 1].nucleus),
                f"class_after_pause={kind}": float(i > 0 and phones[i - 1].symbol == " "),
                f"class_before_pause={kind}": float(i + 1 < len(phones) and phones[i + 1].symbol == " "),
            }
            if profile in PROFILES:
                fea[f"profile={profile}"] = 1.0
                fea[f"profile_class={profile}/{kind}"] = 1.0
            features[i] = fea
    return _PhoneFeatures(native, tuple(features), groups, confidence, tuple(kinds), nuclei_flags)


def _budget(proposed, total):
    if len(proposed) == 1:
        return np.array([total], dtype=np.int64)
    active = np.ones(len(proposed), dtype=bool)
    raw = np.ones(len(proposed))
    while active.any():
        raw[active] = proposed[active] * (total - (~active).sum()) / proposed[active].sum()
        small = active & (raw < 1.0)
        if not small.any():
            break
        raw[small] = 1.0
        active[small] = False
    base = np.floor(raw).astype(np.int64)
    count = total - int(base.sum())
    if count > 0:
        order = np.argsort(-(raw - base), kind="stable")
        base[order[:count]] += 1
    return base


def _pace_features(description, group, profile):
    """Score-only budget features for one unmetered speech region."""
    if group.budgeted or group.pinned:
        return {}
    part = slice(group.start, group.stop)
    duration = description.native[part].sum() / RATE
    count = group.stop - group.start
    nuclei = int(description.nuclei[part].sum())
    first, last = (
        description.categories[group.start],
        description.categories[group.stop - 1],
    )
    region = group.context
    features = {
        "intercept": 1.0,
        f"context={region}": 1.0,
        f"duration={region}": float(np.clip(np.log(duration / 0.85), -2.0, 2.0)),
        "nuclei_fraction": nuclei / count,
        f"initial={first}": 1.0,
        f"final={last}": 1.0,
        "at_phrase_start": float(group.start == 0),
        "at_phrase_end": float(group.stop == len(description.native)),
    }
    if profile in PROFILES:
        features[f"profile={profile}"] = 1.0
        features[f"profile_context={profile}/{region}"] = 1.0
    return features


def _project(description, ratios, profile, pace=None, *, anchor_melody=False):
    native = description.native
    proposed = native * np.exp(ratios)
    result = native.copy()
    free = []
    requested = []
    for group in description.groups:
        part = slice(group.start, group.stop)
        if group.pinned:
            continue
        total = int(native[part].sum())
        if group.budgeted or (anchor_melody and group.context in ("entry", "bridge")):
            result[part] = _budget(proposed[part], total)
        else:
            free.append(part)
            features = _pace_features(description, group, profile)
            offset = (
                sum(pace.get(name, 0.0) * value for name, value in features.items()) if pace else 0.0
            )
            budget = round(total * np.exp(np.clip(offset, -0.55, 0.55)))
            requested.append(max(group.stop - group.start, budget))
    if free:
        remaining = MAX_SAMPLES - int(result.sum()) + sum(int(native[part].sum()) for part in free)
        if sum(requested) > remaining:
            counts = np.asarray([part.stop - part.start for part in free])
            extra = remaining - int(counts.sum())
            if extra == 0:
                requested = counts
            elif len(counts) == 1:
                requested = np.asarray([remaining])
            else:
                weights = np.asarray(requested) - counts
                raw = extra * weights / weights.sum()
                budget_extra = np.floor(raw).astype(int)
                order = np.argsort(budget_extra - raw, kind="stable")
                budget_extra[order[: extra - budget_extra.sum()]] += 1
                requested = counts + budget_extra
        for part, budget in zip(free, requested, strict=True):
            result[part] = _budget(proposed[part], int(budget))
    return np.asarray(result, dtype=np.uint32, order="C")


def _coefficients(values):
    if not isinstance(values, dict) or any(
        not isinstance(name, str)
        or not name
        or type(value) not in (int, float)
        or abs(value) > 100.0
        or not np.isfinite(value)
        for name, value in values.items()
    ):
        raise ValueError("invalid score clock coefficients")
    return MappingProxyType(values.copy())


def validate_coefficients(document):
    """Validate a decoded version-2 clock JSON object."""
    if not isinstance(document, dict) or type(document.get("version")) is not int:
        raise ValueError("expected a versioned score clock JSON object")
    if document["version"] != CLOCK_VERSION:
        raise ValueError("unsupported score clock model version")
    limit = document.get("max_change", 1.15)
    if type(limit) not in (int, float) or not 0.0 < limit <= 2.0:
        raise ValueError("clock max_change must be a number in (0, 2]")
    return ClockCoefficients(
        _coefficients(document.get("coefficients")),
        float(limit),
        _coefficients(document.get("pace", {})),
    )


def durations(score: Score, coefficients, *, anchor_melody=False):
    """Predict positive uint32 phone durations within the public 20 s limit.

    Pass the untimed native Score as the baseline, or retain an external timing
    override by skipping this function. Explicit TSV timing survives projection.
    """
    model = (
        coefficients
        if isinstance(coefficients, ClockCoefficients)
        else validate_coefficients(coefficients)
    )
    description = _describe(score)
    ratios = np.array(
        [
            sum(model.coefficients.get(name, 0.0) * value for name, value in row.items())
            for row in description.rows
        ]
    )
    ratios = description.confidence * ratios.clip(-model.max_change, model.max_change)
    return _project(description, ratios, score.profile, model.pace, anchor_melody=anchor_melody)


# Column order is part of the trained auditory model.
_PHONES = " AIOWYbdfhijklmnpstuvwzæðŋɑɔəɚɛɜɡɪɹɾʃʊʌʒʤʧθ"
_CLASSES = (
    "AIOWYiueɛæɑɔɪʊʌɜ",
    "əɚ",
    "mnŋ",
    "wljɹ",
    "ɾ",
    "ðvʒz",
    "θfsʃ",
    "hʰ",
    "ptk",
    "bdɡ",
    "ʤʧ",
)
_PLACES = (
    "pbm",
    "vf",
    "θð",
    "tdsnzlɾ",
    "ʃʒʧʤ",
    "kɡŋ",
    "hwjɹ",
    "iɪAeɛ",
    "æIɑʌW",
    "uɔOYoʊ",
    "əɚɜ",
)
_GROUPS = (
    "AIOWY",
    "iɪɛæ",
    "ɑʌʊɔu",
    "əɚɜ",
    "mnŋ",
    "ɹlw",
    "ʧʤ",
    "pbmfvw",
    "ɜɚɹ",
    "ʒʃzsʧʤ",
    "ptkʧθfsʃhʰ",
    "bdɡʤðvzʒ",
    "ʃʒʧʤɹ",
    "kgɡŋ",
    "tdsznɾðθl",
    "uiYj",
    "ɔWuʊOw",
)
_SPEAKER = {"af_heart": 1.0, "am_michael": -1.0}


def _one_hot(symbols, groups):
    index = [
        next((i for i, group in enumerate(groups) if symbol in group), len(groups)) for symbol in symbols
    ]
    return np.eye(len(groups) + 1)[index]


def _frame_phones(score):
    end = np.array([phone.end for phone in score.phones])
    sample = np.minimum(np.arange(score.frame_count) * HOP, score.samples - 1)
    return sample, np.searchsorted(end, sample, side="right")


def native_pitch(score):
    """Keep the written frequency and interpolate across silent intervals."""
    hz = score.pitch_hz
    active = np.flatnonzero(hz > 0.0)
    if not active.size:
        return np.full(score.frame_count, 180.0)
    if active.size == hz.size:
        return hz.astype(float)
    # Only fill rests; their motion needs a valid absolute pitch.
    return np.interp(np.arange(score.frame_count), active, hz[active])


def cues(score: Score):
    """Return the trained auditory model's 297 float32 columns per 5 ms."""
    rows = _score_rows(score)
    phones = score.phones
    symbols = [phone.symbol for phone in phones]
    sample, index = _frame_phones(score)

    def neighbor(values, offset):
        return values[(index + offset).clip(0, len(phones) - 1)]

    def context(values):
        return np.column_stack((values[index], 0.63 * neighbor(values, -1), 0.63 * neighbor(values, 1)))

    start = np.array([p.start for p in phones])
    end = np.array([p.end for p in phones])
    width = (end - start) / RATE
    age = (sample - start[index]) / RATE
    remaining = (end[index] - sample) / RATE
    phase = age / width[index]
    progress = sample / score.samples
    relative_pitch = np.log2(native_pitch(score) / 185.0).clip(-1.4, 1.55)
    sung = np.array([rows[p.block].sung for p in phones])
    stress = np.array([p.stress for p in phones])
    onset = np.array([p.word_start for p in phones])
    coda = np.r_[onset[1:], True]
    edge = coda | np.array([p.symbol == " " for p in phones[1:]] + [True])
    spelling = _one_hot(symbols, _PHONES)
    family = _one_hot(symbols, _CLASSES)
    place = _one_hot(symbols, _PLACES)
    properties = np.array(
        [
            [symbol in group for group in _GROUPS] + [p.nucleus]
            for symbol, p in zip(symbols, phones, strict=True)
        ]
    )
    tempo = np.column_stack(
        (
            sung[index],
            relative_pitch,
            np.log(width[index] / 0.109).clip(-1.75, 1.95),
            stress[index],
            onset[index],
            coda[index],
            2.0 * phase - 1.0,
            4.0 * phase * (1.0 - phase),
            progress,
            np.exp(-progress / 0.07),
            np.exp(-(1.0 - progress) / 0.09),
            index == 0,
            index == len(phones) - 1,
            *(
                np.exp(-distance / scale)
                for scale in (0.012, 0.055, 0.18)
                for distance in (age, remaining)
            ),
            np.full(len(index), _SPEAKER[score.profile]),
        )
    )
    padded = np.pad(relative_pitch, 12, mode="edge")
    span = 2.0 * (np.column_stack((padded[:-24], padded[24:])) - relative_pitch[:, None])
    base = np.column_stack(
        (
            tempo,
            span,
            2.0 * spelling[index],
            context(family),
            place[index],
            0.55 * context(properties),
        )
    ).astype(np.float32)
    before = neighbor(spelling, -1) * np.exp(-age / 0.093)[:, None]
    after = neighbor(spelling, 1) * np.exp(-remaining / 0.093)[:, None]
    flags = np.array(
        [(p.nucleus, p.stress, p.word_start, p.aspiration, p.offglide_samples > 0) for p in phones]
    )
    near = np.column_stack((flags, np.log((end - start) / 2400.0).clip(-2.0, 2.0), sung))
    elapsed = start[index] / RATE + age
    left = np.maximum(0.0, score.samples / RATE - elapsed)
    turn = np.column_stack(
        (
            edge[index],
            np.exp(-elapsed / 0.25),
            np.exp(-left / 0.36),
            np.exp(-left / 0.08),
            left.clip(max=1.0),
            elapsed.clip(max=1.0),
        )
    )
    return np.column_stack(
        (base, before, after, turn, *(neighbor(near, n) for n in (-2, -1, 0, 1, 2)))
    ).astype(np.float32)


def pitch(score: Score, goal, amount=0.86):
    """Return strictly positive absolute-motion pitch, preserving written notes."""
    rows = _score_rows(score)
    goal = np.asarray(goal)
    if (
        goal.shape != (score.frame_count, GOAL_COLUMNS)
        or goal.dtype.kind not in "fiu"
        or not np.isfinite(goal).all()
    ):
        raise ValueError(f"expected {score.frame_count} finite rows of {GOAL_COLUMNS} auditory goals")
    if (
        isinstance(amount, bool)
        or not isinstance(amount, (int, float, np.integer, np.floating))
        or not 0.0 <= amount <= 1.0
    ):
        raise ValueError("pitch amount must be a number from 0 to 1")
    native = native_pitch(score)
    if amount == 0.0:
        return native.astype(np.float32)

    _, index = _frame_phones(score)
    protected = np.array(
        [
            p.symbol == " " or rows[p.block].sung > 0.0 or bool(rows[p.block].pitches)
            for p in score.phones
        ]
    )[index]
    guard = np.pad(protected, 1, mode="edge")
    fixed = guard[:-2] | guard[1:-1] | guard[2:]
    wanted, voiced = goal[:, 71], goal[:, 70].clip(0.0, 1.0)
    strength = (0.20 + 0.80 * voiced) * (~fixed)
    difference = np.clip(wanted - np.log2(native / 180.0), -0.83, 0.83)
    shift = (
        amount
        * gaussian_filter1d(difference * strength, 3.6)
        / np.maximum(0.01, gaussian_filter1d(strength, 3.6))
    )
    fade = gaussian_filter1d((~fixed).astype(float), 4.25)
    hz = np.clip(native * np.exp2(shift * fade), 66.0, 850.0)
    return np.where(fixed, native, hz).astype(np.float32)
