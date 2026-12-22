"""Trains the network: train.py <folder with recordings> <weights.pt> [steps]

Starts from the weights in the file if it exists. Prints how far off the
pictures are, in displayed levels from 0 to 255, for rooms that are never
trained on: the error of single pixels, and the blotches that are left when
those are averaged out.
"""
import glob
import math
import os
import sys
import time

import numpy as np
import torch
import torch.nn.functional as F

from network import RECORDED, Net, denoise, encode, film

COUNTS = [4, 8, 16, 32, 96]
SIZE = 256
BATCH, CROP = 8, 128
DEVICE = torch.device("mps" if torch.backends.mps.is_available() else "cuda" if torch.cuda.is_available() else "cpu")


def load(path):
    """Noisy pictures with ever more samples, and a clean one of 4 numbers."""
    numbers = np.memmap(path, "<f2", "r", 16)
    width = sum(RECORDED)
    noisy = SIZE * SIZE * width * len(COUNTS)
    return numbers[:noisy].reshape(len(COUNTS), SIZE, SIZE, width), numbers[noisy:].reshape(SIZE, SIZE, 4)


class Rooms:
    def __init__(self, files):
        self.files = [load(f) for f in files]

    def batch(self, rng, size, crop, vary=True):
        noisy, clean, counts = [], [], []
        while len(noisy) < size:
            x, t = self.files[rng.integers(len(self.files))]
            i = rng.integers(len(COUNTS))
            top, left = (2 * rng.integers((SIZE - crop) // 2 + 1) for _ in range(2))
            cut = slice(top, top + crop), slice(left, left + crop)
            a, b = x[i][cut].astype(np.float32), t[cut].astype(np.float32)
            if (a[..., 13] > 0).mean() < 0.2:
                continue
            if vary:
                a, b = varied(rng, a, b)
            noisy.append(a)
            clean.append(b)
            counts.append(COUNTS[i])
        stack = lambda v: torch.from_numpy(np.stack(v)).permute(0, 3, 1, 2).contiguous().to(DEVICE)
        return stack(noisy), stack(clean), torch.tensor(counts, dtype=torch.float32, device=DEVICE)


def varied(rng, a, b):
    """The same room mirrored, with other colors, and brighter or darker."""
    if rng.random() < 0.5:
        a, b = a[:, ::-1].copy(), b[:, ::-1].copy()
        a[..., 6] *= -1
    if rng.random() < 0.3:
        a, b = a[::-1].copy(), b[::-1].copy()
        a[..., 7] *= -1
    order = rng.permutation(3) if rng.random() < 0.5 else np.arange(3)
    a[..., :3], a[..., 3:6], a[..., 14:17], b[..., :3] = (
        a[..., order], a[..., 3 + order], a[..., 14 + order], b[..., order])
    gain = 2.0 ** rng.uniform(-1.5, 1.5)
    lit = a[..., 13] == 1
    a[lit, :3] *= gain
    a[lit, 12] *= gain
    a[..., 14:17] *= gain
    b[..., :3] *= gain
    return a, b


def compare(net, x, clean, samples):
    kind = x[:, 13:14]
    got = denoise(x, net(encode(x, samples)))
    want = torch.where(kind == 2, clean[:, 3:4].expand(-1, 3, -1, -1).clamp(0, 1), film(clean[:, :3]))
    error = (got - want) * (kind > 0)
    # The eye forgives a speck but not a blotch, so errors that are left after
    # averaging count once more.
    blotches = sum(F.avg_pool2d(error, size).abs().mean() for size in (4, 16))
    return error, blotches


def main():
    folder, weights = sys.argv[1:3]
    steps = int(sys.argv[3]) if len(sys.argv) > 3 else 5000
    files = sorted(glob.glob(f"{folder}/*.bin"))
    unseen, seen = Rooms(files[::25]), Rooms([f for i, f in enumerate(files) if i % 25])
    exam = [unseen.batch(np.random.default_rng(7 + i), 8, SIZE, vary=False) for i in range(6)]

    torch.manual_seed(0)
    net = Net().to(DEVICE)
    if os.path.exists(weights):
        net.load_state_dict(torch.load(weights, map_location=DEVICE))
    optimizer = torch.optim.Adam(net.parameters(), lr=1e-3)
    fade = lambda i: min(1, i / 200) * (0.02 + 0.98 * 0.5 * (1 + math.cos(math.pi * i / steps)))
    schedule = torch.optim.lr_scheduler.LambdaLR(optimizer, fade)

    rng = np.random.default_rng(1)
    began = time.time()
    for i in range(steps + 1):
        error, blotches = compare(net, *seen.batch(rng, BATCH, CROP))
        optimizer.zero_grad()
        (error.abs().mean() + blotches).backward()
        torch.nn.utils.clip_grad_norm_(net.parameters(), 1.0)
        optimizer.step()
        schedule.step()
        if i % 250 == 0:
            with torch.no_grad():
                found = [compare(net, *room) for room in exam]
            pixels = np.mean([e.square().mean().sqrt().item() for e, _ in found]) * 255
            blotches = np.mean([b.item() for _, b in found]) * 255
            print(f"{i:6} {time.time() - began:6.0f} s  pixels {pixels:.2f}  blotches {blotches:.2f}", flush=True)
            torch.save(net.state_dict(), weights)


if __name__ == "__main__":
    main()
