"""Writes random rooms in Strøk's own language: rooms.py <dir> <count> [first]"""
import math
import random
import sys

MATTE = "paint paper rubber plaster concrete linen velvet leather snow terrazzo oak walnut planks".split()
SHINY = "plastic ceramic lacquer marble dark-marble tiles gold silver copper brass steel brushed-steel aluminium iron chrome hammered-copper".split()
CLEAR = "glass frosted-glass water diamond ice rippled-water".split()
SOFT = "wax skin milk".split()
FLOORS = "oak walnut planks tiles concrete marble dark-marble terrazzo plaster linen paint paper lacquer leather water".split()
LAMPS = "studio softbox window rim".split()
SKIES = "noon golden-hour blue-hour overcast night".split()


def color(r):
    if r.random() < 0.25:
        g = r.randint(20, 245)
        return "#%02x%02x%02x" % (g, g, g)
    return "#%02x%02x%02x" % tuple(r.randint(15, 250) for _ in range(3))


def material(r, indent):
    kind = r.choices([MATTE, SHINY, CLEAR, SOFT], [5, 5, 2, 0.7])[0]
    out = [f"{indent}material {r.choice(kind)}"]
    if kind is not CLEAR and r.random() < 0.5 or r.random() < 0.2:
        out.append(f"{indent}  fill {color(r)}")
    if r.random() < 0.2 and kind is not CLEAR:
        out[0] += f" roughness={r.uniform(0.02, 1):.2f}"
    return out


def drawing(r, name):
    """A flat picture: a few shapes and maybe a word."""
    out, shapes = [], []
    for i in range(r.randint(2, 9)):
        kind = r.choice(["rectangle", "ellipse", "triangle", "text", "rectangle"])
        out.append(f"shape {name}-{i} template={kind}")
        if kind == "text":
            word = "".join(r.choice("abcdefghijklmnoprstuvy") for _ in range(r.randint(2, 8)))
            out += [f'  content "{word}"', f"  font-size {r.randint(14, 90)}", "  font-family Helvetica"]
        out.append(f"  fill {color(r)}")
        at = f"at={r.randint(0, 160)},{r.randint(0, 160)}"
        size = "" if kind == "text" else f" size={r.randint(10, 160)}x{r.randint(10, 160)}"
        shapes.append(f"  place {name}-p{i} shape={name}-{i} {at}{size}")
    out += [f"shape {name}-back template=rectangle", f"  fill {color(r)}", f"component {name}",
            f"  place {name}-paper shape={name}-back at=0,0 size=256x256", *shapes]
    return out


def room(r):
    top, inside = [], []
    lit = r.random()
    if lit < 0.5:
        light = r.choice(LAMPS)
        inside.append(f"  light {light} strength={r.uniform(0.6, 1.5):.2f}")
    elif lit < 0.93:
        light = r.choice(SKIES)
        extra = ""
        if r.random() < 0.6:
            extra = f" sun={r.uniform(4, 70):.0f} heading={r.uniform(0, 360):.0f}"
        inside.append(f"  light {light}{extra}")
    else:
        light = "dark"
        inside.append("  light dark")
    floor = r.random()
    if floor < 0.1:
        inside.append("  floor shadow")
    elif floor < 0.95:
        inside.append(f"  floor {r.choice(FLOORS)}")
        if r.random() < 0.3:
            inside.append(f"    fill {color(r)}")
    back = r.random()
    if back < 0.12:
        inside.append(f"  backdrop {color(r)}")
    elif back < 0.2:
        inside.append("  backdrop none")

    walls = r.random() < 0.4
    reach = r.uniform(0.6, 1.6)
    if walls:
        paint = color(r)
        inside += [f"  place back-wall solid=box at=0,0,{-reach - 0.6:.2f} size=6x3x0.1", *material(r, "    ")]
        if r.random() < 0.6:
            inside += [f"  place side-wall solid=box at={r.choice([-1, 1]) * (reach + 0.7):.2f},0,0 size=0.1x3x5",
                       "    material paint", f"      fill {paint}"]
    things = []
    lamps = r.randint(1, 3) if light in ("dark", "night") else int(r.random() < 0.2)
    for i in range(r.randint(2, 13) + lamps):
        name = f"t{i}"
        kind = r.choice(["sphere", "box", "cylinder", "cone", "torus", "capsule", "text", "lathe", "card", "sphere", "box"])
        size = r.uniform(0.12, 0.7)
        x, z = r.uniform(-reach, reach), r.uniform(-reach, reach)
        turn = f" rotation={r.uniform(0, 360):.0f}"
        if r.random() < 0.15:
            turn = " rotation=" + ",".join(f"{r.uniform(-60, 60):.0f}" for _ in range(3))
        lift = r.uniform(0.2, 1.2) if r.random() < 0.15 else 0
        where = f"at={x:.2f},{lift:.2f},{z:.2f}"
        if i < lamps:
            inside += [f"  place {name} solid={r.choice(['sphere', 'box', 'cylinder'])} at={x:.2f},{r.uniform(0, 1.5):.2f},{z:.2f}"
                       f" size={r.uniform(0.08, 0.4):.2f}", f"    material paint glow={r.uniform(1, 12):.1f}",
                       f"      fill {r.choice(['#ffffff', '#ffd9a0', '#ffb060', color(r)])}"]
            things.append(name)
            continue
        if kind == "text":
            word = "".join(r.choice("ABCDEGHKMNRSTUVWXYZabcdegkostu") for _ in range(r.randint(1, 5)))
            top += [f"shape {name}-word template=text", f'  content "{word}"', "  font-size 200",
                    f"  font-family {r.choice(['Helvetica', 'Georgia', 'Courier'])}",
                    f"solid {name}-solid template=extrude shape={name}-word depth={r.uniform(0.03, 0.3):.2f} bevel={r.choice([0, 0.005, 0.01])}"]
            inside.append(f"  place {name} solid={name}-solid {where} size={size * 1.6:.2f}xauto{turn}")
        elif kind == "lathe":
            pts = [(0, 0)]
            y = 0
            for k in range(r.randint(3, 6)):
                y += r.uniform(10, 45)
                pts.append((r.uniform(8, 60), y))
            top += [f"shape {name}-line template=path"]
            top += [f"  addpoint a{k} at={px:.0f},{py:.0f} mode=catmull-rom" for k, (px, py) in enumerate(pts)]
            top += [f"  addpoint z at=0,{y:.0f}", "  fill #888888", f"solid {name}-solid template=lathe shape={name}-line"]
            inside.append(f"  place {name} solid={name}-solid {where} size={size:.2f}")
        elif kind == "card":
            top += drawing(r, name + "-art")
            inside.append(f"  place {name} shape={name}-art {where} size={size * 1.4:.2f}{turn}")
            if r.random() < 0.3:
                inside.append(f"    material paint glow={r.uniform(0.3, 4):.1f}")
            things.append(name)
            continue
        else:
            dims = f"{size:.2f}"
            if kind == "box" and r.random() < 0.6:
                dims = "x".join(f"{r.uniform(0.08, 0.8):.2f}" for _ in range(3))
            inside.append(f"  place {name} solid={kind} {where} size={dims}{turn}")
        inside += material(r, "    ")
        things.append(name)
    lens = r.choice([24, 35, 50, 50, 85, 100])
    far = r.uniform(1.0, 3.5) * lens / 50 + 0.4
    blur = f" aperture={r.choice([1.4, 2, 2.8, 4, 5.6])}" if r.random() < 0.35 else ""
    around = r.uniform(-60, 60) if walls else r.uniform(-180, 180)
    inside.append(f"  camera c orbit={around:.0f},{r.uniform(2, 55):.0f} distance={far:.2f} look={r.choice(things)} lens={lens}{blur}")
    return "\n".join(["documentsize 256x256", *top, "world room", *inside]) + "\n"


where, count = sys.argv[1], int(sys.argv[2])
first = int(sys.argv[3]) if len(sys.argv) > 3 else 0
for i in range(first, first + count):
    open(f"{where}/r{i:05}.strok", "w").write(room(random.Random(i)))
