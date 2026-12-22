"""Fit sustained vowels with a moving airway and pressure-driven vocal folds."""

from dataclasses import asdict, dataclass

import numpy as np
from scipy.ndimage import binary_closing, gaussian_filter1d as smooth

from voice_gesture import LARYNX, STEP, Gesture
from voice_harmonics import Difference, Spectrum, Target, db, measure
from voice_inversion import (
    GAINS, PITCH, PITCH_TRACKS, analyze, ease, level, power_spectrum, spectral_frames,
)
from voice_motion import (
    HOP, MEDIAL_MAXIMUM, MEDIAL_MINIMUM, MEDIAL_NAMES, NAMES, RATE, Renderer,
)
from voice_postures import BASIS, WIDTH_STEP, alternatives, areas, widths
from voice_sustain_joins import HoldJoins, joins_preserved

_BODY = [MEDIAL_NAMES.index(name) for name in (
    "pressure_pa", "adduction_fraction", "tension_relative", "weight_relative", "spread_fraction",
    "medial_depth_ratio", "medial_rounding_ratio",
)]
_AIR = slice(NAMES.index("aspiration_fraction"), NAMES.index("spread_fraction"))
_AIR_FLOOR = np.array([.006, .00016])
_ORAL = slice(0, 23)
_GAIN = GAINS.start
_FADE = 12


def _change(series):
    """Absolute change over 60 ms on a 10 ms analysis grid."""
    center = np.arange(len(series))
    return abs(series[(center + 3).clip(max=len(series) - 1)] - series[(center - 3).clip(min=0)])


def intervals(wave, track, recovered=None):
    """Yield inclusive 5 ms row bounds within slowly changing, voiced material."""
    hz, voice = (sequence[::2] for sequence in track)
    frames = spectral_frames(np.arange(len(hz)) * 2 * HOP, len(wave))
    power, energy = power_spectrum(wave, frames)
    envelope = db(energy[:, 0])
    spectrum = db(smooth(power, 6., axis=1)[:, 5:223:4] + 1.e-6)
    change = np.mean(_change(smooth(spectrum, 1.4, axis=0)), axis=1)
    gate = max(-54., np.percentile(envelope, 94) - 21.)
    if recovered is not None:
        # Keep the same stability requirements. Only allow a deeper dip
        # where the extra observation has actually established a period.
        gate = np.where(recovered[::2], -83., gate)
    ceiling = np.where(recovered[::2], 855., 720.) if recovered is not None else 720.
    audible = (voice > .83) & (hz >= 90.) & (hz <= ceiling) & (envelope > gate)
    stable = (change < 3.8) & (_change(12. * np.log2(hz)) < 1.85) & (_change(envelope) < 6.8)
    safe = binary_closing(audible & stable, np.ones(5)) & audible

    edges = np.flatnonzero(np.diff(np.r_[False, safe, False]))
    previous = -_FADE
    for left, right in edges.reshape(-1, 2):
        # Keep a little contextual padding, without crossing a voicing gap.
        for _ in range(3):
            if left > 0 and audible[left - 1]:
                left -= 1
            if right < len(audible) and audible[right]:
                right += 1
        first = max(previous + 2 * _FADE, (left + 5) * 2)
        last = (right - 6) * 2
        if last - first >= 76:
            yield int(first), int(last)
            previous = last


@dataclass
class _Take:
    controls: np.ndarray
    wave: np.ndarray
    observed: Spectrum
    difference: Difference


@dataclass
class _Change:
    position: np.ndarray
    tuning: np.ndarray


class _Vowel:
    def __init__(self, renderer, reference, track, controls, bounds, *, quiet=False):
        self.quiet = quiet
        self.air_scale = 1.
        self.renderer = renderer
        first, last = bounds
        self.rows = np.arange(first, last + 1, 2)
        self.grid = np.arange(first - _FADE + 1, min(len(controls), last + _FADE))
        self.path = Gesture(self.grid, self.rows)
        count = int(np.clip(np.ceil(7600. / np.median(track[0][self.rows])), 12, 64))
        self.orders = np.arange(1, count + 1)
        self.target = Target(measure(reference, self.rows, self.orders, track, quiet=quiet), self.orders)
        self.raw = controls
        self.original = controls[self.grid].astype(float)
        distance = np.maximum(first - self.grid, self.grid - last)
        self.fade = 1. - ease(distance, 0., _FADE)
        self.base = self._start(first, last)
        self.changes = widths(self.base[:, _ORAL])

    def _start(self, first, last):
        """Quiet fast controller fluctuations without flattening the melody."""
        portion = self.raw[first:last + 1, :_GAIN + 1].astype(float)
        portion[:, _ORAL] = widths(portion[:, _ORAL])
        mean = smooth(portion, 9., axis=0)
        mean[:, _ORAL] = areas(mean[:, _ORAL])
        base = self.original.copy()
        base[:, :_GAIN + 1] = mean[(self.grid - first).clip(0, last - first)]
        base[:, PITCH] = np.interp(self.grid, self.rows, smooth(self.target.reference.pitch, .58))
        # Ordinary notes start close to dry. Quiet notes can contain
        # deliberate breath, so retain their fitted source for comparison.
        if not self.quiet:
            base[:, _AIR] = _AIR_FLOOR
        return base

    def controls(self, tract, change):
        pose = self.base.copy()
        movement, body = self.path.movement(change.position)
        pose[:, _BODY] += body
        pose[:, _ORAL] = areas(tract + movement)
        cents, gain, air = [np.interp(self.grid, self.rows, row) for row in change.tuning]
        pose[:, PITCH] *= np.exp2(cents / 1200.)
        pose[:, _GAIN] *= 10. ** (gain / 20.)
        if self.quiet:
            pose[:, _AIR] = np.maximum(pose[:, _AIR] * self.air_scale, _AIR_FLOOR)
        pose[:, _AIR] *= 10. ** (air[:, None] / 20.)
        pose = pose.clip(MEDIAL_MINIMUM, MEDIAL_MAXIMUM)
        result = self.raw.copy()
        result[self.grid] = self.original + self.fade[:, None] * (pose - self.original)
        return result

    def assess(self, controls, wave):
        observed = measure(wave, self.rows, self.orders, quiet=self.quiet)
        return _Take(controls, wave, observed, self.target.compare(observed))

    def play(self, tract, change):
        controls = self.controls(tract, change)
        return self.assess(controls, self.renderer.render(controls))

    def starts(self):
        """Keep the current tongue gesture and audition several other candidates."""
        tuning = np.zeros((3, len(self.rows)))
        variation = .23 * (self.changes - np.median(self.changes, axis=0)).clip(-1., 1.)
        direct, others = [], []
        # Also try a deeper, sharper medial surface with more driving
        # pressure. Both candidates must sustain the reference pitch.
        for seed in (np.zeros_like(STEP), np.array([144., 0., 0., .44, 0., .25, -.30])):
            initial = _Change(self.path.start(seed), tuning)
            take = self.play(self.changes, initial)
            direct.append((self.changes, initial, take))
            if take.difference.agreement < .90:
                continue
            guesses = alternatives(self.renderer, take.controls[self.rows, _ORAL],
                                   self.target, take.observed)
            tracts = [shape + variation for shape in guesses]
            poses = np.stack([self.controls(tract, initial) for tract in tracts])
            for tract, pose, wave in zip(tracts, poses, self.renderer.batch(poses), strict=True):
                others.append((tract, initial, self.assess(pose, wave)))

        # A common level offset is easy to correct. Rank chiefly by vowel
        # identity and continuity of voicing before spending time refining.
        def rank(option):
            difference = option[2].difference
            return difference.cost - .15 * difference.level_db

        yield min(direct, key=rank)
        if others:
            yield min(others, key=rank)

    def _sensitivity(self, tract, change, take):
        """Perturb the moving fold system toward the inside of each control range."""
        controls = []
        differences = []
        for i, index in enumerate(_BODY):
            limit = MEDIAL_MAXIMUM[index] if STEP[i] > 0 else MEDIAL_MINIMUM[index]
            values = take.controls[self.rows, index]
            delta = -.34 if np.median((limit - values) / STEP[i]) < .27 else .34
            position = change.position.copy()
            position[:, LARYNX.start + i] += delta
            controls.append(self.controls(tract, _Change(position, change.tuning)))
            differences.append(delta)

        derivatives, loudness = [], []
        original = take.observed
        levels = self.target.levels(original)
        for delta, wave in zip(differences, self.renderer.batch(np.stack(controls)), strict=True):
            trial = measure(wave, self.rows, self.orders, quiet=self.quiet)
            valid = trial.voiced & (abs(1200. * np.log2(trial.pitch / original.pitch)) < 45.)
            slope = (self.target.levels(trial) - levels) / delta
            derivatives.append(slope.clip(-15., 15.) * valid[:, None])
            loudness.append(((trial.level - original.level) / delta).clip(-7., 7.) * valid)
        return (smooth(np.stack(derivatives, axis=-1), 3., axis=0),
                smooth(np.column_stack(loudness), 3., axis=0))

    def _direction(self, take, change, response, damping):
        observed = take.observed
        hz = observed.pitch[:, None] * self.orders
        _, slope = self.renderer.tract_response(take.controls[self.rows, _ORAL], hz.clip(0., 11990.))
        jacobian, gain = self.target.response(observed, WIDTH_STEP * (slope @ BASIS))
        combined = np.concatenate((jacobian, response[0]), axis=-1)
        step = self.path.solve(combined, self.target.weights, self.target.error(observed),
                               change.position, damping)
        step = self.path.limit(change.position + step) - change.position
        level_slopes = np.column_stack((gain, response[1]))
        level = np.sum((self.path.samples @ step) * level_slopes, axis=1)
        return step, smooth(level.clip(-4., 4.), 1.1)

    def refine(self, tract, change, take):
        damping = .8
        cost = take.difference.cost + self.path.cost(change.position)
        for step in range(12):
            if step in (1, 5, 9):
                response = self._sensitivity(tract, change, take)
            feedback = self.target.corrections(take.observed)
            tuning = change.tuning + np.array([.69, .94, .58])[:, None] * feedback
            limits = np.array([36., 10., 15.])[:, None]
            tuning = np.clip(tuning, -limits, limits)
            # The first step adjusts only pitch, level and air. Re-evaluate
            # every proposal in the running, nonlinear physical instrument.
            if step:
                motion, level_change = self._direction(take, change, response, damping)
            else:
                motion, level_change = 0., 0.
            for scale in ((1., .44, .15, 0.) if step else (0.,)):
                adjusted = tuning.copy()
                adjusted[1] = np.clip(tuning[1] - .79 * level_change * scale, -10., 10.)
                candidate = _Change(change.position + scale * motion, adjusted)
                trial = self.play(tract, candidate)
                loss = trial.difference.cost + self.path.cost(candidate.position)
                if (loss < cost - .0001 and trial.difference.agreement >= .98
                        and not self._overloaded(trial.wave)):
                    take, cost, change = trial, loss, candidate
                    damping = max(damping * .5, .055)
                    break
            else:
                damping *= 5.
                if damping > 8.:
                    break
        return take

    def _overloaded(self, wave):
        # Earlier phrases can already exceed the safety margin. An edit
        # cannot introduce new peaks there, in the note, or in its wake.
        return np.any(abs(wave) > self.peak_limit)

    def _acceptable(self, trial, baseline, cost):
        result = trial.difference
        # The combined cost can reward a clearer vowel even after losing
        # its breath. Limit growth in the separately measured diffuse error.
        return not (result.cost >= cost - .01 or result.timbre >= baseline.timbre
                    or result.agreement < max(.98, baseline.agreement - .01)
                    or result.pitch_cents > max(3., baseline.pitch_cents + .5)
                    or result.level_db > max(.55, baseline.level_db + .22)
                    or (self.quiet and result.noise_db > baseline.noise_db + 2.)
                    or self._overloaded(trial.wave))

    def _baseline(self, wave):
        self.peak_limit = np.maximum(.98, abs(wave))
        original = self.assess(self.raw, wave)
        if self.quiet:
            # Keep the fitted breath unless it consistently exceeds the
            # reference. This changes the starting posture only.
            excess = self.target.excess_air_db(original.observed)
            reduction = np.clip(excess - 3.5, 0., 24.)
            self.air_scale = 10. ** (-reduction / 20.)
        return original

    def improve(self, wave, reference):
        original = best = self._baseline(wave)
        # Recheck the entrance and release on an independent short-time
        # level clock. The motion outside the fades remains untouched.
        edges = np.r_[self.rows[0] + np.arange(-15, 3), self.rows[-1] + np.arange(-2, 16)] * HOP
        wanted = level(reference, edges)
        previous = abs(level(wave, edges) - wanted)
        baseline = original.difference
        for start in self.starts():
            trial = self.refine(*start)
            if not self._acceptable(trial, baseline, best.difference.cost):
                continue
            added = abs(level(trial.wave, edges) - wanted) - previous
            if added.mean() < 1. and np.max(added) < 4.:
                best = trial
        return original, best

    def improve_joins(self, wave, reference):
        original = best = self._baseline(wave)
        baseline = original.difference
        merit = baseline.cost
        joins = HoldJoins(self.rows[[0, -1]], reference, wave)
        if not joins.complete:
            return original, best, {"status": "incomplete context"}
        receipt = {"status": "no safe improvement"}
        for start in self.starts():
            trial = self.refine(*start)
            if trial.difference.cost > merit + .18 or trial.difference.agreement < .97:
                continue
            for joined in joins.trials(self.renderer, self.raw, trial.controls, trial.wave, _FADE):
                if not joined.safe.all():
                    continue
                take = trial if joined.controls is trial.controls else self.assess(joined.controls, joined.wave)
                score = take.difference.cost + joined.penalty
                if score < merit - .01 and self._acceptable(take, baseline, baseline.cost):
                    best, merit = take, score
                    receipt = joined.receipt()
        return original, best, receipt


def refine_holds(renderer: Renderer, reference, controls, wave, pitch_track="standard", *,
                 balance_joins=False, refine_release=False):
    """Refine sustained notes, with optional checks on joins and the final release."""
    if pitch_track not in PITCH_TRACKS:
        raise ValueError("expected standard, singing or dynamic pitch analysis")
    if not isinstance(balance_joins, bool):
        raise ValueError("balance_joins must be a boolean")
    if not isinstance(refine_release, bool):
        raise ValueError("refine_release must be a boolean")
    if balance_joins or refine_release:
        if (reference.ndim != 1 or not reference.size or wave.shape != reference.shape
                or not np.isfinite(reference).all() or not np.isfinite(wave).all()):
            raise ValueError("refinement requires aligned finite mono audio")
    clock = np.arange(0, len(reference), HOP) / RATE
    reference, track, recovered = analyze(reference, clock, pitch_track)
    results = []
    original = wave
    spans = list(intervals(reference, track, recovered))
    for bounds in spans:
        raw = controls
        if raw.shape[1] == len(NAMES):
            raw = np.column_stack((raw, np.ones((len(raw), 2), dtype=np.float32)))
        quiet = recovered is not None and recovered[bounds[0]:bounds[1] + 1].any()
        vowel = _Vowel(renderer, reference, track, raw, bounds, quiet=quiet)
        if balance_joins:
            before, after, join = vowel.improve_joins(wave, reference)
            if after is not before and len(spans) > 1 and not joins_preserved(reference, original, after.wave, spans):
                after = before
                join = {"status": "overlapping transitions"}
        else:
            before, after = vowel.improve(wave, reference)
        if after is not before:
            controls, wave = after.controls, after.wave
        results.append({
            "start_ms": bounds[0] * 5, "end_ms": bounds[1] * 5, "accepted": after is not before,
            "before": asdict(before.difference), "after": asdict(after.difference),
            **({"join_refinement": join} if balance_joins else {}),
        })
    if refine_release and spans:
        from voice_release import refine_release as release

        # An unchanged vowel can still have an excessively bright tail.
        # Record that decision separately from acceptance of the vowel.
        candidate, replay, receipt = release(renderer, reference, controls, wave, spans[-1][1])
        if replay is not wave and not joins_preserved(reference, original, replay, spans):
            receipt = {"status": "overlapping transitions", "replays": receipt["replays"]}
        else:
            controls, wave = candidate, replay
        results[-1]["release_refinement"] = receipt
    return controls, wave, results
