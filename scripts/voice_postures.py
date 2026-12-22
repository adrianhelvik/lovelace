"""Search for alternative tongue and jaw postures from the passive tract response.

The estimated source is held fixed only for this proposal step. Shortlisted
postures are always tested with the pressure and fold simulation running.
"""

import numpy as np
from scipy.fft import idct

from voice_geometry import NEUTRAL, oral_postures
from voice_harmonics import bands, db, derivatives, project
from voice_inversion import ease

# Deliberately narrower than the instrument's limits for closures and jets.
# A vowel can vary freely within these search bounds in square millimetres.
LOW = np.r_[[7.] * 3, [4.] * 17, [2.] * 2, 0.]
HIGH = np.r_[150., 165., 200., [680.] * 8, [980.] * 9, 690., 680., 160.]
WIDTH_STEP = .23


def widths(areas):
    """Use log oral widths and linear nasal width to allow a closed port to open."""
    result = np.empty_like(areas, dtype=float)
    result[..., :22] = .5 * np.log(areas[..., :22].clip(.05) / NEUTRAL)
    result[..., 22] = np.sqrt(areas[..., 22]) * .1
    return result / WIDTH_STEP


def areas(width):
    result = np.empty_like(width, dtype=float)
    result[..., :22] = NEUTRAL * np.exp(2. * WIDTH_STEP * width[..., :22])
    result[..., 22] = 100. * (WIDTH_STEP * np.maximum(width[..., 22], 0.)) ** 2
    return result.clip(LOW, HIGH)


# A cosine basis changes nearby widths together. Omit uniform oral dilation
# and reserve the last axis for the aperture to the nose.
_MODES = 14
BASIS = np.zeros((23, _MODES + 1))
BASIS[:22, :-1] = idct(np.eye(22), axis=0, norm="ortho")[:, 1:_MODES + 1]
BASIS[22, -1] = .7
COST = np.r_[1. + .86 * (np.arange(1, _MODES + 1) / 10.) ** 4, 3.]


def source_estimate(renderer, tract, observed, orders):
    """Remove the simulated load from a few moments in the current performance."""
    ix = np.unique(np.rint(np.linspace(0, len(tract) - 1, 13)).astype(int))
    frequencies = observed.pitch[ix, None] * orders
    gain, _ = renderer.tract_response(tract[ix], frequencies.clip(0., 11990.))
    source = db(observed.power[ix] + 5.e-10) - gain
    return np.median(source - source[:, :1], axis=0)


class Stationary:
    def __init__(self, renderer, target, source):
        self.renderer = renderer
        self.source = source
        self.hz = np.median(target.reference.pitch) * target.orders
        self.bands = bands(self.hz)
        power = np.median(target.reference.power, axis=0)
        power /= power.sum().clip(1.e-15)
        self.goal = db(np.r_[power, power @ self.bands] + 2.e-6)
        tone = self.goal[:-3]
        weight = (.074 + ease(tone, -50., -20.)) * (.15 + 1.6 * ease(tone, -37., -17.))
        weight[:6] *= 1.48
        weight *= self.hz < 8200.
        broad = (.11 + ease(self.goal[-3:], -55., -30.)) * [1.22, 2.32, .75]
        self.weights = np.r_[weight, broad]
        self.weights /= self.weights.sum()

    def evaluate(self, mouth, offset):
        coordinates = mouth + offset @ BASIS.T
        bounded = coordinates.clip(widths(LOW), widths(HIGH))
        gain, slopes = self.renderer.tract_response(areas(bounded), self.hz)
        power = 10. ** ((gain + self.source) / 10.)
        power /= power.sum(axis=1, keepdims=True)
        groups = np.broadcast_to(self.bands, (*power.shape, 3))
        error = self.goal - db(project(power, groups) + 2.e-6)
        score = (np.hypot(error, 3.) - 3.) @ self.weights
        score += .003 * (offset ** 2 @ COST) + .13 * np.sum((coordinates - bounded) ** 2, axis=1)
        jacobian, _ = derivatives(power, groups, WIDTH_STEP * (slopes @ BASIS))
        return score, error, jacobian, bounded

    def solve(self, starts):
        """Move the whole pool in parallel, damping each solve independently."""
        start = widths(starts.clip(LOW, HIGH))
        offset = np.zeros((len(start), len(COST)))
        score, error, jacobian, poses = self.evaluate(start, offset)
        damping = np.full(len(start), 2.)
        diagonal = np.arange(len(COST))
        for _ in range(16):
            weight = self.weights / np.hypot(error, 3.)
            gram = np.einsum("nki,nk,nkj->nij", jacobian, weight, jacobian, optimize=True)
            gradient = np.einsum("nki,nk->ni", jacobian, weight * error) - .006 * offset * COST
            gram[:, diagonal, diagonal] += (1. + damping[:, None]) * .006 * COST

            step = np.linalg.solve(gram, gradient[..., None])[..., 0]
            size = np.max(abs(step @ BASIS.T), axis=1)
            trial = offset + step / np.maximum(1., size[:, None] / .72)
            score2, error2, jacobian2, poses2 = self.evaluate(start, trial)
            keep = score2 < score
            for current, proposed in ((offset, trial), (score, score2), (error, error2),
                                      (jacobian, jacobian2), (poses, poses2)):
                current[keep] = proposed[keep]
            damping = np.clip(damping * np.where(keep, .56, 4.5), .005, 400.)
        return poses, score


def alternatives(renderer, tract, target, observed, limit=5):
    """Return distinct solutions. Several starts can lead to the same vowel."""
    center = areas(np.median(widths(tract), axis=0))
    inventory = oral_postures()[:, :23].astype(float)
    inventory[:, 22] = np.maximum(inventory[:, 22], 1.)
    source = source_estimate(renderer, tract, observed, target.orders)
    candidates, score = Stationary(renderer, target, source).solve(np.vstack((center, inventory)))

    selected = []
    for i in np.argsort(score):
        if selected and np.min(np.linalg.norm(candidates[i] - selected, axis=1)) < 3.:
            continue
        selected.append(candidates[i])
        if len(selected) >= limit:
            break
    return selected
