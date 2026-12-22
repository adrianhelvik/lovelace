"""The denoiser, in the same steps as `denoise.wgsl` and `develop.wgsl` take."""
import torch
import torch.nn as nn
import torch.nn.functional as F

# Numbers per pixel that `record.rs` writes, and that the network sees.
RECORDED = [3, 3, 3, 1, 1, 1, 1, 1, 3, 1]
SEES = 20
# What the network says about a pixel: eight numbers that are alike where the
# light is, four that are alike where the finished color is, and strengths.
SAYS = 28
LIGHT_ROUNDS = (1, 2, 4, 8, 16)
COLOR_ROUNDS = (1, 2, 4)
KERNEL = (1.0, 0.6667, 0.1667)
LUMINANCE = (0.2126, 0.7152, 0.0722)


def luminance(c):
    return (c * c.new_tensor(LUMINANCE).view(1, 3, 1, 1)).sum(1, keepdim=True)


def encode(x, samples):
    """What the network sees, from what was recorded."""
    light, own, normal, far, direct, cover, noise, kind, source, share = x.split(RECORDED, 1)
    return torch.cat([
        torch.log2(1 + light), own.clamp(0, 4).sqrt(), normal, 0.3 * torch.log2(far + 1e-2),
        direct, cover, torch.log2(1 + noise), (noise / (luminance(light) + 0.05)).clamp(max=4),
        (kind == 2).float(), (torch.log2(samples) / 8).view(-1, 1, 1, 1).expand_as(far),
        torch.log2(1 + source), share], 1)


def conv(a, b, size=3):
    return nn.Conv2d(a, b, size, padding=size // 2)


class Net(nn.Module):
    """A small U-Net that works on half the picture's size."""

    def __init__(self):
        super().__init__()
        a, b, c, d = 32, 48, 64, 80
        self.e0, self.e1 = conv(4 * SEES, a), conv(a, a)
        self.e2, self.e3 = conv(a, b), conv(b, c)
        self.e4, self.e5 = conv(c, d), conv(d, d)
        self.d3, self.c3 = conv(d + c, c), conv(c, c)
        self.d2, self.c2 = conv(c + b, b), conv(b, b)
        self.d1, self.c1 = conv(b + a, a), conv(a, a)
        self.out = conv(a, 4 * SAYS, 1)

    def forward(self, x):
        halve = lambda v: F.max_pool2d(v, 2)
        join = lambda v, beside: torch.cat([F.interpolate(v, scale_factor=2, mode="nearest"), beside], 1)
        mix = lambda v, *layers: [v := F.relu(layer(v)) for layer in layers][-1]
        x1 = mix(F.pixel_unshuffle(x, 2), self.e0, self.e1)
        x2 = mix(halve(x1), self.e2)
        x3 = mix(halve(x2), self.e3)
        x4 = mix(halve(x3), self.e4, self.e5)
        y = mix(join(x4, x3), self.d3, self.c3)
        y = mix(join(y, x2), self.d2, self.c2)
        y = mix(join(y, x1), self.d1, self.c1)
        return F.pixel_shuffle(self.out(y), 2)


def average(value, likeness, kind, narrow, centre, width, trust=None):
    """Every pixel becomes the average of 25, by how alike they are."""
    h, w = value.shape[-2:]
    reach = 2 * width
    around = lambda v: F.pad(v, (reach,) * 4)
    likes, values, kinds = around(likeness), around(value), around(kind)
    total = centre if trust is None else centre * trust
    trusts = None if trust is None else around(trust)
    out = value * total
    for y in range(-2, 3):
        for x in range(-2, 3):
            if x == 0 and y == 0:
                continue
            top, left = reach + y * width, reach + x * width
            there = (..., slice(top, top + h), slice(left, left + w))
            gap = (likes[there] - likeness).square().sum(1, keepdim=True)
            weight = torch.exp(-narrow * gap) * (kinds[there] == kind) * (KERNEL[abs(x)] * KERNEL[abs(y)])
            if trusts is not None:
                weight = weight * trusts[there]
            out = out + weight * values[there]
            total = total + weight
    return out / total.clamp(min=1e-12)


def denoise(x, said):
    """The finished picture, from what was recorded and what the network said."""
    light, own, _, _, _, _, _, kind, source, share = x.split(RECORDED, 1)
    light_like, color_like, narrow, centre, trust, color_narrow, color_centre, _ = said.split(
        [8, 4, 5, 5, 1, 3, 1, 1], 1)
    narrow = 8 * torch.exp(narrow.clamp(-6, 6))
    centre = torch.exp(centre.clamp(-6, 6))
    trust = torch.exp(trust.clamp(-8, 4))
    # Where nothing but sky is seen, there is no light to smooth.
    smoothed = kind * ((share > 0) | (kind == 2))
    for i, width in enumerate(LIGHT_ROUNDS):
        light = average(light, torch.tanh(light_like), smoothed, narrow[:, i:i + 1], centre[:, i:i + 1],
                        width, trust if i == 0 else None)
    color = torch.where(kind == 2, light.clamp(0, 1), film(light * own * share + source))
    narrow = 8 * torch.exp(color_narrow.clamp(-6, 6))
    centre = torch.exp(color_centre.clamp(-6, 6))
    for i, width in enumerate(COLOR_ROUNDS):
        color = average(color, torch.tanh(color_like), kind, narrow[:, i:i + 1], centre, width)
    return color


INTO = [[0.842479062253094, 0.0784335999999992, 0.0792237451477643],
        [0.0423282422610123, 0.878468636469772, 0.0791661274605434],
        [0.0423756549057051, 0.0784336, 0.879142973793104]]
BACK = [[1.19687900512017, -0.0980208811401368, -0.0990297440797205],
        [-0.0528968517574562, 1.15190312990417, -0.0989611768448433],
        [-0.0529716355144438, -0.0980434501171241, 1.15107367264116]]


def film(light):
    """`film` in `develop.wgsl`, without the last step from one screen curve to
    another, which hardly changes anything."""
    turn = lambda m, v: torch.einsum("ij,bjhw->bihw", v.new_tensor(m), v)
    low, high = -12.47393, 4.026069
    x = torch.log2(turn(INTO, light.clamp(0, 5e4)).clamp(min=1e-10)).clamp(low, high)
    x = (x - low) / (high - low)
    x2 = x * x
    x4 = x2 * x2
    x6 = x4 * x2
    x = (-17.86 * x6 * x + 78.01 * x6 - 126.7 * x4 * x + 92.06 * x4 - 28.72 * x2 * x
         + 4.361 * x2 - 0.1718 * x + 0.002857)
    x = x.clamp(min=1e-5) ** 1.3
    grey = luminance(x)
    return turn(BACK, grey + (x - grey) * 1.32).clamp(0, 1)
