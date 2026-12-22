"""Fit the airway and the larynx as smooth, coupled gestures."""

import numpy as np
from scipy.interpolate import BSpline
from scipy.sparse import bsr_matrix, diags, eye, kron
from scipy.sparse.linalg import spsolve

from voice_postures import BASIS, COST

# Pressure, adduction, tension, weight, posterior spread, depth and rounding.
# A positive change on the last axis produces a sharper medial edge.
STEP = np.array([155., .10, .25, .36, .17, .17, -.22])
_LOWER = np.array([-1.5, -1.5, -1.47, -1.7, -1., -.25 / .17, -.15 / .22])
_UPPER = np.array([1.85, 1.15, 1.6, 1.73, 1.6, .25 / .17, .30 / .22])
_TRACT = slice(0, len(COST))
LARYNX = slice(len(COST), None)
_DIMENSIONS = len(COST) + len(STEP)


def _penalty(n):
    """Keep the tissue settings slower than the changing vocal tract."""
    speed = diags([-1., 1.], [0, 1], shape=(n - 1, n))
    bend = diags([1., -2., 1.], [0, 1, 2], shape=(n - 2, n))
    rest = diags(np.r_[.009 * COST, np.full(len(STEP), .011)])
    velocity = diags(np.r_[.018 * COST, .095, .12, .13, .16, .15, .25, .25])
    bending = diags(np.r_[.027 * COST, .11, .13, .14, .18, .16, .29, .29])
    return ((kron(eye(n), rest) + kron(speed.T @ speed, velocity)
             + kron(bend.T @ bend, bending)) / n).tocsr()


class Gesture:
    """A cubic spline for each control, with knots about 70 ms apart."""

    def __init__(self, grid, rows):
        start, end = rows[[0, -1]]
        count = max(3, 1 + round((end - start) / 14.))
        knots = np.r_[[start] * 3, np.linspace(start, end, count), [end] * 3]
        self.curve = BSpline.design_matrix(grid.clip(start, end), knots, 3)
        self.samples = BSpline.design_matrix(rows, knots, 3)
        self.design = kron(self.samples, eye(_DIMENSIONS), format="csr")
        self.penalty = _penalty(self.curve.shape[1])

    def start(self, body):
        pose = np.zeros((self.curve.shape[1], _DIMENSIONS))
        pose[:, LARYNX] = body / STEP
        return pose

    def movement(self, pose):
        curves = self.curve @ pose
        return curves[:, _TRACT] @ BASIS.T, curves[:, LARYNX] * STEP

    def limit(self, pose):
        result = pose.copy()
        width, _ = self.movement(pose)
        result[:, _TRACT] /= max(1., np.max(abs(width)) / 1.32)
        result[:, LARYNX] = result[:, LARYNX].clip(_LOWER, _UPPER)
        return result

    def cost(self, pose):
        return .5 * pose.ravel() @ (self.penalty @ pose.ravel())

    def solve(self, jacobian, weights, error, pose, damping):
        """Use a robust quadratic approximation to the measured acoustic error.

        Each frame touches only four adjacent spline knots. Build the normal
        equations in frame blocks, then solve the sparse system in time order.
        """
        weight = weights / np.hypot(error, 3.)
        gram = (jacobian.transpose(0, 2, 1) * weight[:, None]) @ jacobian
        partial = np.einsum("tci,tc->ti", jacobian, weight * error)
        n, k = len(gram), _DIMENSIONS
        blocks = bsr_matrix((gram, np.arange(n), np.arange(n + 1)), shape=(n * k, n * k))
        normal = self.design.T @ blocks @ self.design + self.penalty
        normal += damping * diags(self.penalty.diagonal())
        rhs = self.design.T @ partial.ravel() - self.penalty @ pose.ravel()
        step = spsolve(normal.tocsc(), rhs, permc_spec="NATURAL").reshape(pose.shape)
        step[:, LARYNX] = step[:, LARYNX].clip(-.65, .65)
        return step
