"""Retiming and level balance around the ends of one refined hold."""

from dataclasses import dataclass

import numpy as np
from scipy.ndimage import gaussian_filter1d as smooth

from voice_inversion import GAINS, ease, level
from voice_motion import HOP

_GAIN = GAINS.start
_EDGE = 18  # Observe 90 ms on either side of either boundary.
_BALANCE = slice(_EDGE - 11, _EDGE + 3)
_BALANCE_GATE = ease(np.arange(14), -1., 2.) * (1. - ease(np.arange(14), 10., 14.))


def _safe(added):
    return (added.mean(axis=1) < 1.) & (added.max(axis=1) < 4.)


def joins_preserved(reference, original, wave, spans):
    """Check the cumulative change against the take before any hold edits.

    Two 90 ms windows can overlap even when their movement rows are
    disjoint. An acceptable second edit can push the first over a limit.
    """
    centers = np.asarray(spans).reshape(-1, 1)
    samples = (centers + np.arange(-_EDGE, _EDGE + 1)) * HOP
    complete = (samples[:, 0] >= 0) & (samples[:, -1] < len(reference))
    samples = samples[complete]
    if not len(samples):
        return True
    wanted = level(reference, samples)
    added = abs(level(wave, samples) - wanted) - abs(level(original, samples) - wanted)
    return bool(_safe(added).all())


@dataclass(frozen=True)
class JoinTrial:
    controls: np.ndarray
    wave: np.ndarray
    error: np.ndarray
    added: np.ndarray
    fades: tuple[int, int]
    balanced: bool = False

    @property
    def safe(self):
        return _safe(self.added)

    @property
    def priority(self):
        return self.added.mean(axis=1) + .39 * self.added.max(axis=1)

    @property
    def penalty(self):
        return .075 * max(0., self.added.mean()) + .021 * max(0., self.added.max())

    def receipt(self):
        sides = {name: {"fade_ms": 5 * fade, "mean_added_db": float(side.mean()), "max_added_db": float(side.max())}
                 for name, fade, side in zip(("entrance", "release"), self.fades, self.added, strict=True)}
        return {"status": "accepted", "level_balanced": self.balanced, **sides}


class HoldJoins:
    """Compare join errors on a shared clock before accepting any motion."""

    def __init__(self, bounds, reference, original_wave):
        self.first, self.last = bounds
        offset = np.arange(-_EDGE, _EDGE + 1)
        self.rows = np.stack((self.first + offset, self.last - offset))
        self.samples = self.rows * HOP
        self.complete = (self.first < self.last and self.samples.min() >= 0
                         and self.samples.max() < len(reference))
        if self.complete:
            self.wanted = level(reference, self.samples)
            self.original = abs(level(original_wave, self.samples) - self.wanted)

    def measure(self, controls, wave, fades, balanced=False):
        error = level(wave, self.samples) - self.wanted
        return JoinTrial(controls, wave, error, abs(error) - self.original, fades, balanced)

    def retime(self, original, refined, old_fade, fades):
        """Keep the plateau and follow the same blend path in fewer hops."""
        if any(not 0 < width <= old_fade for width in fades):
            raise ValueError("join fades must be positive and no longer than the fitted fade")
        grid = np.r_[max(0, self.first - old_fade + 1):self.first,
                     self.last + 1:min(len(refined), self.last + old_fade)]
        distance = np.maximum(self.first - grid, grid - self.last)
        shorter = np.where(grid < self.first, fades[0], fades[1])
        weight = (1. - ease(distance, 0., shorter)) / (1. - ease(distance, 0., old_fade))
        changed = grid[weight < 1.]
        amount = weight[weight < 1., None]
        result = refined.copy()
        anchor = original[changed].astype(float)
        blended = anchor + amount * (refined[changed] - anchor)
        result[changed] = np.where(blended == anchor, anchor, blended)
        return result

    def trials(self, renderer, original, controls, wave, fade):
        if not self.complete:
            return
        stock = self.measure(controls, wave, (fade, fade))
        yield stock
        # Keep joins that already add almost no error, without replaying
        # several indistinguishable alternatives.
        if np.all(stock.added.max(axis=1) <= .5) and np.all(stock.added.mean(axis=1) <= 0.):
            return

        lengths = (9, 6)  # 45 ms and 30 ms.
        poses = [self.retime(original, controls, fade, (length, length)) for length in lengths]
        options = [stock]
        for length, pose, rendered in zip(lengths, poses, renderer.batch(np.stack(poses)), strict=True):
            trial = self.measure(pose, rendered, (length, length))
            options.append(trial)
            yield trial

        key = np.array([trial.priority for trial in options]) + np.array([0., .075, .25])[:, None]
        # Keep a stock entrance or release only if that boundary already
        # clears its independent guard.
        key[0, ~stock.safe] = np.inf
        left, right = np.argmin(key, axis=0)
        if left == right:
            selected = options[left]
        else:
            fades = (options[left].fades[0], options[right].fades[1])
            pose = self.retime(original, controls, fade, fades)
            selected = self.measure(pose, renderer.render(pose), fades)
            yield selected

        rows = self.rows[:, _BALANCE]
        initial = selected.controls[rows, _GAIN].astype(float)
        correction = np.zeros_like(initial)
        for _ in range(2):
            adjustment = -.94 * smooth(selected.error[:, _BALANCE], .7, axis=1) * _BALANCE_GATE
            correction = (correction + adjustment).clip(-9., 6.)
            gain = np.minimum(initial * 10. ** (correction / 20.), np.maximum(initial, 24.))
            gain = gain.astype(selected.controls.dtype)
            if np.array_equal(gain, selected.controls[rows, _GAIN]):
                break
            pose = selected.controls.copy()
            pose[rows, _GAIN] = gain
            balanced = self.measure(pose, renderer.render(pose), selected.fades, balanced=True)
            yield balanced
            if (np.all(balanced.safe) and np.all(balanced.added.max(axis=1) <= .5)
                    and np.all(balanced.added.mean(axis=1) <= 0.)):
                break
            if np.max(balanced.priority) >= np.max(selected.priority):
                break
            selected = balanced
