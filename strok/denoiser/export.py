"""Writes the weights in the order the shaders read them: export.py <weights.pt> <denoise.bin>"""
import sys

import numpy as np
import torch

ORDER = "e0 e1 e2 e3 e4 e5 d3 c3 d2 c2 d1 c1 out".split()

state = torch.load(sys.argv[1], map_location="cpu")
parts = []
for name in ORDER:
    weight, bias = state[f"{name}.weight"].numpy(), state[f"{name}.bias"].numpy()
    # The shaders work on four numbers at a time, so a weight is a 4x4 matrix.
    said, seen = weight.shape[0] // 4, weight.shape[1] // 4
    start = np.zeros((said, 4, 4), "f4")
    start[:, 0] = bias.reshape(said, 4)
    parts.append(start.ravel())
    # [neighbour, group seen, group said, number seen, number said]
    parts.append(weight.reshape(said, 4, seen, 4, -1).transpose(4, 2, 0, 3, 1).ravel())
numbers = np.concatenate(parts).astype("<f2")
assert np.isfinite(numbers).all()
numbers.tofile(sys.argv[2])
print(f"{len(numbers) * 2} bytes")
