# The denoiser

A picture of a world starts out grainy, because light is followed along random
paths. `strok-render` removes the grain with a small neural network that comes
with it. This folder holds everything that made the network.

The network never paints. For every pixel it only says which neighbours show the
same light and the same color, and the renderer then averages those. So a result
is always a mix of light that was really traced, and a mistake looks like blur or
grain, and never like something that is not there. The method is from Işık et al.,
[Interactive Monte Carlo Denoising using Affinity of Neural Features](https://doi.org/10.1145/3450626.3459793)
(2021).

It learned from random rooms, written in Strøk's own language and drawn by this
renderer. No photos, no downloaded models and no other network went into it.

## Train it again

Do this when `Pixel` in `trace.wgsl` or the network changes. It needs a graphics
card that can trace rays, Python with PyTorch and NumPy, and 8 GB of disk.

```sh
cargo build --release && cd denoiser
mkdir -p work/rooms work/data

# Write random rooms, and draw each of them noisy and clean.
python3 rooms.py work/rooms 1000
for room in work/rooms/*.strok; do
  STROK_RECORD=work/data/$(basename "$room" .strok).bin \
    ../target/release/strok -f "$room" render --width 256 --out work/picture.png
done

# Learn from them, and put the result into the renderer.
python3 train.py work/data work/weights.pt 5000
python3 export.py work/weights.pt ../strok-render/src/world/denoise.bin
```

`train.py` prints how far off the pictures are for rooms that it never trains on.
Stop it whenever that is good enough: the weights are saved every 250 steps, and
the next run goes on from them.

## What is where

| File | What it does |
| --- | --- |
| `rooms.py` | Writes random rooms as `.strok` files |
| `network.py` | The network and the averaging, as in the shaders |
| `train.py` | The training |
| `export.py` | Writes the weights the way the shaders read them |
| `../strok-render/src/world/record.rs` | Writes down what the renderer saw |
| `../strok-render/src/world/denoise.rs` | Runs the network on the graphics card |
| `../strok-render/src/world/develop.wgsl` | Averages pixels by what the network said |
