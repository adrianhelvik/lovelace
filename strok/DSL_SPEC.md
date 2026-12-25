# Strøk DSL Specification

The `.strok` file format is a human-readable text DSL for vector documents. It is the source of truth — the format agents and humans read, write, and edit directly. The CLI renders, previews, and inspects it but does not own the state.

## Design Principles

1. **Readable geometry.** Points are named. Curves are described by intent (catmull-rom, tension) not mechanism (bezier control handles). Coordinates are small numbers in a local space.
2. **Small concepts.** `shape` defines reusable geometry + style. Scene nodes place
   that geometry or compose named placements without destroying their source.
3. **Indentation-based structure.** Shape operations are indented under the
   `shape` line. Group children and boolean operands are indented under their
   parent line. No braces.
4. **Progressive complexity.** Simple documents are simple. Advanced features (effects, modules, arcs) are available but never required.

---

## Document Structure

```
documentsize 600x800

shape bg template=rectangle
  fill #0d1117

shape face template=ellipse
  fill #f5c6a0

place bg shape=bg at=0,0 size=600x800
place face shape=face at=220,210 size=160x180
```

The `documentsize` line declares canvas dimensions. Everything else is either a shape definition or a scene node (place, group, boolean, createlink).

### Comments

```
# This is a line comment
// C-style line comments are also supported (matching Lovelace `.lace` files)
```

Both `#` and `//` start line comments (full-line or inline, outside quoted strings; `#rrggbb`/`#rrggbbaa` hex colors and `://` URL schemes are preserved). There are no block comments.

### Whitespace

Indentation (two spaces) determines nesting: operations inside shapes, children inside groups. Blank lines are ignored.

---

## Shapes

Shapes define reusable geometry and style. A shape has a name and a template.

```
shape <name> template=<template>
  <operations...>
```

### Templates

| Template | Default points | Closed | Description |
|---|---|---|---|
| `rectangle` | tl, tr, br, bl | yes | Four corners at (0,0), (w,0), (w,h), (0,h) |
| `ellipse` | top, right, bottom, left | yes | Cardinal points with catmull-rom for circle approximation |
| `triangle` | top, br, bl | yes | Three vertices |
| `line` | start, end | no | Two endpoints |
| `path` | (none) | no | Empty — you define all points with `addpoint` |
| `text` | (none) | no | Text element — use `content`, `font-size`, etc. |
| `polygon sides=N` | v1..vN | yes | Regular N-gon (3–64, default 6), first vertex at 12 o'clock, clockwise |
| `star points=K inner=F` | tip1, dip1, … | yes | 2K alternating vertices (K 3–32, default 5); `inner` is the inner radius as a fraction of the outer (0–1 exclusive, default 0.4) |
| `spiral turns=T` | start, turn1, …, end | no | Geometric spiral: a 3/4 outer sweep then shrinking half-turns (T 0–12, default 2, rounded to a constructible sweep); its bounding box fills the authored box, so square placements keep the turns circular. Give it a stroke |
| `arc from=A to=B` | start, mid1, …, end | no | Open arc segment; degrees, 0° at 12 o'clock, clockwise from A to B (default 0→270) |
| `image` | tl, tr, br, bl | yes | Raster image (`src`, `fit`, `crop`, `round-corners`, `stroke`) — composites cleanly inside vector frames |
| `video` | tl, tr, br, bl | yes | Video clip / screen recording (`src`, `start`, `from`, `speed`, `loop`, `fit`, `crop`, `round-corners`, `stroke`) — frame-accurate sync with `$t` |

The parametric templates (polygon/star/spiral/arc) carry their parameters on
the `shape` line and round-trip verbatim. Geometry is inscribed in the
authored box like `ellipse` (non-square boxes stretch elliptically), and the
result is ordinary named points, so `round-corners`, `movepoint`, `notch`,
and point editing all compose:

```
shape hex template=polygon sides=6
  round-corners 5                     # a soft hexagon badge
  fill $panel

shape burst template=star points=4 inner=0.38
  fill $accent                        # a four-point sparkle in one line

shape gauge template=arc from=-135 to=135
  stroke $accent
  stroke-width 4
  stroke-linecap round                # a 270° gauge sweep
```

Unknown `key=value` tokens on a `shape` line are parse errors (a typo like
`insner=0.4` would otherwise silently produce a default shape).

### Geometry Operations

Operations are indented under the shape line:

```
shape stem template=path
  addpoint base at=200,385
  addpoint mid at=192,300 after=base mode=catmull-rom tension=0.3
  addpoint tip at=188,220 after=mid mode=catmull-rom tension=0.3
  stroke #3a7d44
  stroke-width 5
```

#### Adding points

```
addpoint <name> at=x,y [after=<point>] [mode=catmull-rom tension=N] [mode=arc rx=N ry=N (sweep=0|1|cw|ccw | bulge=left|right) large=0|1]
addpoint <name> at=x,y [after=<point>] [mode=controls c1=x,y c2=x,y]
addpoint <name> at=x,y [after=<point>] [mode=controls-relative c1=dx,dy c2=dx,dy]
```

- `after=<point>` — insert after this named point (default: append to end)
- Curve modes belong to segments: the mode on point B controls the segment arriving at B (A→B). It does not also change B→C.
- `mode=catmull-rom` — makes the segment from the previous point to this point part of a smooth spline. `tension` controls curvature (0 = smooth default, negative = more curved, positive = tighter). Smooth every consecutive segment endpoint in the intended run; a lone smooth point does not smooth both sides of that anchor. **Use catmull-rom only for organic curves** (leaves, fur, freehand strokes); for UI/geometric shapes (rounded rects, circles, arches, cylinders) use `round-corners`, `mode=arc`, or `mode=sharp` — catmull-rom threaded through near-collinear points produces wavy, faceted edges.
- `mode=arc` — SVG arc segment from previous point to this one. `rx`/`ry` are radii, `large` is the large-arc flag. Pick the bulge side with **`bulge=left|right`** (order-independent — relative to the direction of travel from the previous point, so reversing point order keeps the bulge on the same logical side) **or** the raw SVG `sweep` flag `sweep=0|1` (`cw`/`ccw` accepted as synonyms for `1`/`0`). If both are given, `bulge` wins. Omitting both is unchanged (`sweep` defaults to `1`).
- `mode=controls` — explicit cubic Bézier handles in document coordinates
- `mode=controls-relative` — explicit cubic Bézier handles as offsets from the point itself

Both handle modes accept the same expressions as `at=`. For example,
`c1=20,10+8*sin($t) c2=40,10-8*sin($t)` bends a segment between fixed anchors.

Example:

```
addpoint start at=0,0
addpoint crest at=100,80 mode=controls c1=25,0 c2=110,60
addpoint tail at=160,40 mode=controls-relative c1=-30,20 c2=0,0
```

#### Moving points

```
movepoint <point> to=x,y              # absolute position
movepoint <point> dx=N dy=N           # relative delta
pullpoint <point> dir=up|down|left|right N%   # percentage of coord space
```

#### Curve mode

```
smooth <point> [tension=N]            # make the segment arriving here catmull-rom
smooth-corner <point> [tension=N]     # smooth both segments adjacent to this anchor
sharpen <point>                       # make the segment arriving here straight
smooth all [tension=N]                # set ALL points to catmull-rom
sharpen all                           # set ALL points to sharp corners
convert-point <point> to=<mode>       # convert one point's mode in place
```

`convert-point` (C4 / E2.5) changes the segment mode arriving at a single point
while keeping its position. `to=` is one of `sharp`, `smooth`, `arc`, or `controls`. Unlike
`smooth`/`sharpen` it also reaches `arc` (radius derived from the chord) and
explicit cubic `controls` (handles at 1/3 and 2/3 of the chord — a straight
default you then bend). A missing point is a no-op (never an error).

`smooth-corner` is the anchor-oriented form agents usually intend when they say
“smooth this corner.” Internally modes still belong to incoming segments, so the
operation sets the named point and the next point in the same contour to one
Catmull-Rom tension. Use plain `smooth` when controlling a specific segment.

The `smooth all` + `sharpen` pattern is useful for mostly-curved shapes:

```
shape drop template=path
  addpoint tip at=32,8
  addpoint p2 at=48,30
  addpoint p3 at=50,42
  addpoint p4 at=32,56
  addpoint p5 at=14,42
  addpoint p6 at=16,30
  close
  smooth all tension=0.3
  sharpen tip
```

#### Rounded corners

```
round-corners <radius>                 # uniform — every corner the same
round-corners tl=8 tr=8 br=0 bl=0      # per-corner, by point name (C5 / E2.6)
```

Replaces corner points with tangent circular-arc pairs, producing true-radius
fillets on any closed path with at least three points (including triangles,
shields, and logo polygons). The tangent distance is derived from the corner
angle; when adjacent edges are too short the radius shrinks to avoid overlap.

**The radius is measured in placed space:** when the shape is placed with a
`size=`, the corner still measures `<radius>` document units on the final
canvas (a circular corner, even under a non-uniform fit). It is *not* scaled by
`size / authored-bbox` — `round-corners 8` means 8px wherever the element lands.

```
shape badge template=rectangle
  round-corners 8
  fill #3b82f6
```

**Per-corner (C5 / E2.6):** give a radius per corner *by point name* — rectangles
use `tl`/`tr`/`br`/`bl`. A corner not listed (or `=0`) is left sharp. This makes
tabs / cards / corner-folds one op:

```
shape card template=rectangle
  round-corners tl=16 tr=16 br=0 bl=0   # rounded top, square bottom
  fill #c8863a
```

The uniform and per-corner forms each round-trip verbatim.

#### Notch / tail (C5 / E2.6)

```
notch edge=<top|bottom|left|right|p1,p2> dir=<out|in> shape=<square|triangle> pos=N width=N depth=N
```

A first-class primitive for folder tabs, speech-bubble tails, and corner-folds —
the rounded-rect-plus-separate-sharp-path boilerplate authors used to hand-compose
(Feedback #3). It inserts points along an **edge**:

- `edge=` — a rectangle edge (`top`/`bottom`/`left`/`right`), or `p1,p2` to span
  the segment between two named points on a `path`.
- `dir=out` pushes a protrusion outward (folder tab, bubble tail); `dir=in` cuts a
  bite inward (slot, fold). Default `out`.
- `shape=square` is a rectangular step; `shape=triangle` is a point. Default `square`.
- `pos` is the notch center along the edge, `0..1` from the edge's start (default `0.5`).
- `width` is the span along the edge; `depth` is perpendicular. **Both are measured
  in placed space** (like `round-corners`): when the shape is placed with a bbox-fit
  `size=`, `width`/`depth` still measure their authored value on the final canvas
  rather than being scaled by `size / authored-bbox` (EXP-5). At scale ≈ 1 (e.g. a
  24px icon) this is a no-op.

```
shape folder template=rectangle               # a folder tab in one op:
  notch edge=top dir=out shape=square pos=0.28 width=8 depth=3
  round-corners tl=2 tr=2 br=2 bl=2
  stroke currentColor

shape bubble template=rectangle               # a speech bubble, one op:
  notch edge=bottom dir=out shape=triangle pos=0.32 width=8 depth=8
  round-corners tl=6 tr=6 br=6 bl=6
  fill #3b82f6
```

Apply `notch` **before** `round-corners` when you want the corners rounded too
(the inserted notch points are not corner names, so per-corner rounding skips
them). A notch whose edge endpoints aren't found is a no-op (never an error).

#### Topology

```
close                                 # close the path (connect last→first)
open                                  # open a closed path
subpath                               # start a new closed contour at the next point
splitline <from>→<to> name=<name> [t=0.5]   # insert point on segment
deletepoint <point> [reconnect=join|gap]
```

`subpath` begins a fresh contour: the next `addpoint` starts a new `M` in the
emitted path. This lets one `path` shape carry **holes** (a ring = an outer
contour + an inner `subpath` contour, with `fill-rule even-odd`) and **disjoint
pieces**. It is the representation the boolean / `outline-stroke` / `offset` CLI
ops emit; you can also write it by hand. A `subpath` with no following point is a
no-op. (Single-contour paths never need it — omitting it is the default.)

#### Sculpting

```
sculpt at=x,y dx=N dy=N [radius=N] [falloff=N] [axis=x|y] [lock-endpoints]
sculpt at=<point> dx=N dy=N [radius=N] [falloff=N]
```

Pushes nearby points by (dx,dy) with distance-based falloff.

### Attributes

All shapes support these style operations:

```
fill #rrggbb | none | currentColor
fill radial(center, 80%, #d8b480, transparent)    # stops accept #hex, $token, or transparent
fill linear(top, bottom, $sky-top, $sky-low)
fill-rule nonzero | even-odd          # interior rule for self-intersecting/holey paths
stroke #rrggbb | none | currentColor
stroke-width 4
stroke-linecap round | butt | square
stroke-linejoin miter | round | bevel
stroke-miterlimit 4                    # miter length limit (only with linejoin=miter)
stroke-dasharray 5 3                  # dash-gap pattern
opacity 0.8                           # 0–1
blur 3                                # gaussian blur radius
```

`fill-rule even-odd` is required for shapes with holes (e.g. a ring built from
two nested subpaths) and a prerequisite for the upcoming boolean operators. It
maps to SVG `fill-rule="evenodd"`; `nonzero` is the SVG default and may be
omitted. `stroke-miterlimit` only affects `stroke-linejoin miter` joins.

### Text Operations

For `template=text` shapes:

```
content "Hello world"
font-size 48
font-family "Georgia"
font-weight bold | normal | 100–900
font-style normal | italic
text-anchor start | middle | end
letter-spacing 4                      # extra horizontal tracking in px
```

Text elements have an **estimated bounding box** (embedded Helvetica metrics,
scaled by `font-size`, `text-anchor`-aware): anchors (`at=label.right`),
`measure`, `query` and relative placement all work on text. The estimate is
accurate for the default sans stack and approximate for other faces — treat it
as layout-grade, not glyph-exact. Text flowed on a path (`textpath=`) has no
bbox. A plain `at=x,y` (no `align=`) positions the run by its **baseline start**.
For node labels and annotations, prefer intent-bearing placement such as
`at=node.center align=center`, `below=node gap=8`, or
`at=node.left align=right offset=-8,0`; these survive font and geometry edits
better than guessed baseline coordinates. `strok guide diagram` shows the full
authoring loop, and `strok audit` reports high-confidence partial text/shape
collisions with a concrete anchor rewrite.

**Relative placement works on text (EXP-5).** `at=<target>.<anchor>`,
`align=<self-anchor>`, `offset=dx,dy` and `below=/above=` behave the same as for
geometric places, measured against the estimated text box: `at=box.right` lands
the box flush against `box`'s right edge, `align=center` centers the text box on
the target point, `below=box gap=8` stacks the text under `box`. (Earlier
versions silently placed anchored text at `(0,0)` — that is now impossible; see
the no-silent-origin rule under *Placement*.)

### Effects

Non-destructive, render-time effects:

```
applyeffect droop 0.2 [direction=down]
applyeffect curl 0.3 [from=<point>]
applyeffect jitter 0.1 [seed=42]
applyeffect taper start=100% end=0%
applyeffect wave <amplitude> span=<length> [phase=<degrees>] [direction=<degrees>]
                 [origin=<x,y>] [falloff=smooth|linear|none]
```

Write the wave command on one line. It bends a vector path sideways as the
wave travels along its local axis. `direction=0` (the default) runs to the
right and `direction=-90` runs up. The origin marks the pinned cross-section
perpendicular to that axis. It defaults to the rearmost anchor along the axis.
Amplitude and span use authored coordinate units. Span must be positive and
sets the wavelength and the distance needed to reach full amplitude.

The default `smooth` falloff eases from zero displacement at the origin to
full amplitude one span away. `linear` uses a straight ramp. Both keep the
points behind the origin fixed. Use `none` for full amplitude everywhere.
Numeric values and both origin coordinates accept scalar expressions. Phase defaults to zero. Increase it to send the
wave forward, such as `phase=($p * 360)` for one cycle per timeline. A static
render evaluates the same wave at time zero.

Waves run after the other effects and deform explicit Bézier controls along
with anchors. Splines are rebuilt from their displaced anchors. Straight and
arc segments retain their segment types, so add intermediate points where
the outline needs to bend. Placement fits and flips the rest shape, so the
pinned end stays put as the silhouette moves. See
[`examples/animation/kelp.strok`](examples/animation/kelp.strok) for a loop.

---

## Scene Nodes

### Place

Places a shape instance in the scene:

```
place <name> shape=<ref> at=x,y [size=WxH|Wxauto|autoxH|auto] [rotation=45deg] [flip=x|y|xy] [skew=deg|degx,degy] [clip=<shape>[,<shape>…]] [mask=<shape>] [textpath=<place>] [opacity=0.8] [blend=<mode>] [blur=3]
```

Shapes render in file order — last placed = on top.

- **Auto-aspect sizing**: `size=Wxauto`, `size=autoxH`, and `size=auto` derive the missing dimension(s) from the placed media's intrinsic pixel dimensions (accounting for any `crop`) or a vector shape's natural bounding box. Works with `center=`, `align=`, `below=`, and `above=`.
- **Whitespace in expressions**: Spaces are allowed inside parenthesized expressions (`at=($cx + 10, $cy - 20)`, `rotation=(-14 * (1 - $e))deg`), around commas (`at=100, 200`), around `size=`'s `x` separator (`size=$w x $h`, `size=1152 x auto`), and around infix arithmetic operators (`+`, `-`, `*`, `/`).

#### Text on a path (C5 / E2.7)

`textpath=<place>` flows a **text** shape's content along the geometry of another
placed shape, emitting `<textPath href="#…">`. The renderer and SVG export share
the referenced path's `d`. Only meaningful when `shape=` resolves to a `text`
shape; ignored otherwise.

```
place arch shape=arch at=0,0
place label shape=label at=0,0 textpath=arch   # "label" rides "arch"
```

#### Transforms (C4 / E2.3)

`rotation`, `flip`, and `skew` all flow through one unified 2-D affine. Translate
and scale (`at`/`size`) bake into the element's path `d`; rotation/skew ride as
the element's `transform` matrix, composed about the element's center. The placed
bounding box is **transform-aware** — a rotated or skewed element's bbox is the
AABB of its mapped corners, so anchors / relative placement land correctly on it.

- `skew=20` skews 20° on X; `skew=20,10` skews X and Y.

#### Clip & mask (C4 / E2.4)

- `clip=<shape>` clips the element to that shape's geometry (hard edge).
  `clip=a,b` clips to the **union** of multiple shapes.
- `mask=<shape>` applies an alpha/luminance mask: the masking shape is treated as
  white, so its luminance (and opacity) gates the element's alpha (soft edge).
  `clip` and `mask` may be combined. Both are available on `place` and `group`.

#### `at` and `size` semantics

- **With `size=WxH`**: bbox-fit. The shape's authored bounding box is scaled into the `W×H` region, with its top-left corner landing at `at`. Works the same for every template: the placed element occupies exactly the `(at, size)` rectangle.
- **Without `size=`**: translate-only. Scale is 1:1 and points render at their authored coordinates plus `at`. Useful when a path is authored in document coordinates (e.g. a bicycle wheel at `(277,380)..(357,540)` placed `at=0,0` renders in-place).

For path shapes with local-coordinate authoring (e.g. points in `0..10 × 0..10`), always use `size=` — `(at, size)` then fully determines where and how big the path renders.

If only a `stroke` is specified (no `fill`), the element is rendered hollow — fill defaults to `none` rather than SVG's implicit black.

#### Direct-geometry placement (sugar for `at`/`size`)

Three sugars desugar at parse time to plain `at` + `size` (they round-trip as
`at`/`size`; everything downstream is unchanged):

```
place slit shape=slit from=16,8 to=8,16       # a line by its two endpoints
place hub  shape=hub  center=12,12 radius=5   # center + radius (size = 2r x 2r)
place e    shape=e    center=12,12 size=8x4   # center + explicit size
place o    shape=o    at=2,2 radius=6,4       # radius alone also works with at=
```

- `from=x1,y1 to=x2,y2` — the placed shape's bbox is fitted from the first point
  to the second; direction is preserved (the desugared size may be negative or
  zero on an axis, e.g. a vertical line). Intended for `template=line` shapes but
  valid for any template. `from` and `to` must appear together and cannot be
  combined with `at`/`size`/`on`/`center`/`radius`/`align`/`below`/`above`.
- `center=cx,cy` — anchors the placement by its center. Needs an extent
  (`size=` or `radius=`). Cannot be combined with `at`/`on`/`align`/`below`/`above`.
- `radius=r` or `radius=rx,ry` — expresses the size as radii
  (`size=2rx x 2ry`). Cannot be combined with `size=`.

These replace the old hand-computed idioms (`place slit at=16,8 size=-8x8` for a
directed line; top-left arithmetic for circles) — those still work verbatim.

#### Relative placement

```
place <name> shape=<ref> at=<target>.<anchor> [align=<self-anchor>] [offset=dx,dy] [size=WxH]
```

Anchor points: `tl  top  tr  left  center  right  bl  bottom  br`

- `at=` picks a point on the target's bounding box
- `align=` picks which point on THIS shape goes there (default: tl)
- `offset=` nudges from the resolved position

```
place body shape=body at=seat.top align=bottom size=70x80
place beak shape=beak at=head.right align=left offset=0,5
place hub shape=hub at=wheel.center align=center size=16x16
```

**Anchors resolve top-to-bottom, and never fall back to the origin (EXP-5).** A
placement whose target does not exist is a positioned error that names the missing
target and suggests the closest element (`did you mean \`head\`?`). A target that
*does* exist but is declared **later** in the file is also an error — anchors are
resolved in document order, so the target must appear before the element that
anchors to it. (This holds for both geometric and `template=text` places; the old
silent `(0,0)` collapse is gone.)

#### Stacking anchors

```
place <name> shape=<ref> below=<other> [gap=5] [size=WxH]
place <name> shape=<ref> above=<other> [gap=5] [size=WxH]
```

#### Inline overrides

Attribute overrides indented under a place line:

```
place eye-dark shape=eye at=60,70 size=20x20
  fill #1a1a1a
  opacity 0.8
```

`opacity=`, `blend=` and `blur=` can also stand on the place line itself:

```
place glow shape=eye at=60,70 size=20x20 opacity=0.8 blend=screen blur=3
```

They mean the same as the lines below it and are written out as such. Saying one
of them in both places is an error.

For `template=text` shapes, `content "…"` is also a valid override — one text
shape (one font/size/fill definition) can serve many labels:

```
shape pct template=text
  font-size 20
  fill #262019

place bar1-pct shape=pct at=760,200
  content "46%"
place bar2-pct shape=pct at=620,260
  content "31%"
```

### Group

Groups establish scope and can carry transforms:

```
group <name> [at=x,y] [scale=s|sx,sy] [rotation=Ndeg] [flip=x|y|xy] [skew=deg|degx,degy] [clip=<shape>[,<shape>…]] [mask=<shape>] [opacity=0.8] [blend=<mode>]
  place ...
  instance ...
  group ...
```

Children are indented under the group line. Use a single scale factor for both
axes or a pair for independent axes. Each factor can be a scalar expression.
Scaling acts about the group's local origin before flip, skew, rotation, and
translation. Nested groups compose their transforms with their children's
transforms. A group's `clip` and `mask` apply to all its children as a unit.
Multi-shape `clip=a,b` clips to the union. The `mask=` option applies a soft
alpha or luminance mask.

### Timing a video placement

```strok
shape recording template=video
  src "./vote.mp4"
  from 1.25
  speed 2
place phone shape=recording at=30,40 size=360x640
  start 3
```

`start` is a time in the scene, and `from` is a time in the recording. Both
are seconds, default to zero, and can be set on the shape or overridden
per placement. In a sequence, the scene clock starts at the shot boundary.
This example holds the frame at 1.25 seconds until the scene reaches 3 seconds,
then plays at double speed. At 4 seconds the viewer sees the frame at 3.25
seconds. Animate opacity separately to hide the phone before it enters.

### Boolean

A `boolean` block combines named placed shapes into one rendered path while
keeping every operand readable and editable in the source:

```text
shape head template=ellipse
shape neck template=rectangle

boolean horse-silhouette op=union
  place head shape=head at=8,5 size=24x20 rotation=-8
  place neck shape=neck at=18,18 size=16x22 skew=-6
  fill #f7f3ea
  stroke none
```

`op=` is `union`, `subtract`, `intersect`, or `exclude`. A block requires at
least two `place` operands. The children do not render separately; Strøk resolves
their complete document-space geometry—including size, flip, rotation, and
skew—and emits the result as one path with the boolean block's name and style.

Unlike the destructive `strok bool` CLI command, a live boolean does not bake
the result into a new path shape. Moving an operand or refining its source shape
recomputes the compound on the next `render` or `watch` refresh. `inspect` still
reports the boolean and its named operands, making this the preferred form for
compound illustrations that need continued refinement.

In the current syntax, boolean blocks are top-level and their direct operands
are places. Build more involved operand geometry as reusable path shapes, then
place those shapes in the block.

### Createlink

Linked copy of a shape with its own attribute overrides:

```
createlink <name> from=<shape>
  fill #variant
  opacity 0.8
```

Geometry comes from the source shape; the link carries its own fill/stroke/opacity.

### Defaults

Inherited by all shapes that don't explicitly set the attribute:

```
defaults
  fill #2d5a1e
  stroke-width 1.5
```

---

## Colorschemes

Name colors once in a `palette`, then swap them per theme with `scheme` blocks.
Reference a token anywhere a color is accepted (`fill`, `stroke`, or `linear(...)`/`radial(...)` gradient stops) as `$name` (or `$color.name`).

```
palette
  hero #e8a840
  accent #c8863a

scheme dark
  hero #f4c266          # overrides; tokens not listed fall back to the palette

shape cup template=path
  fill $hero
  stroke $accent
```

Tokens resolve at render time, not in the file — the `.strok` keeps `$name`
intact. A `scheme` only needs to override the tokens that change; everything
else falls back to the base `palette`. Token values must be a hex color,
`currentColor`, or `none` (not gradients or other tokens).

Selecting a scheme is a render/inspect concern, not a file concern:

```
strok -f icon.strok render --out icon.png --scheme dark    # one theme
strok -f icon.strok render --out icon.png --scheme default # base palette only (or 'base')
strok -f icon.strok render --out icon.png                  # base + every scheme,
                                                           # → icon.png, icon-dark.png
strok -f icon.strok inspect --svg --scheme dark           # resolved SVG for a theme
```

---

## `currentColor` — themeable fills/strokes

`fill` and `stroke` accept the CSS keyword **`currentColor`** (case-insensitive)
anywhere a hex color is accepted, including as a `palette` token value:

```
shape icon template=path
  fill none
  stroke currentColor
```

`currentColor` is kept **verbatim** in emitted SVG (`inspect --svg`, `export svg`),
so the element inherits the surrounding CSS `color` — the idiomatic way to let a
host stylesheet (e.g. a design-system token) drive an icon's color without editing
the file. Because a raster target has no inherited color, **PNG render substitutes
a concrete ink** for `currentColor`: pass `--color <hex>` (default black) to
`render`/`export png`/`batch`. This is the recommended coloring model for icon sets
— see also `strok guide icon`, the explicit `new --profile icon-*` choices, and
the `batch` command in `CLI_SPEC.md`.

## Computation: expressions, `let`, `repeat` (C13)

The DSL has a small **compile-time** computation layer: scalar arithmetic
expressions, named `let` bindings, and `repeat` blocks that expand into concrete
nodes. It is **additive and backwards-compatible** — every pre-C13 file parses,
renders, and round-trips unchanged, because a plain number is still a plain
number (the evaluator fast-paths it). Everything here happens at **parse time**:
the scene stores plain numbers, and (except `let`, which keeps its source for
round-trip) the expression text does not survive.

### Scalar expressions

Anywhere a scalar number is accepted on a scene-node or shape-op line you may
write an arithmetic expression:

```
expr   := term (('+' | '-') term)*
term   := factor (('*' | '/' | '%') factor)*
factor := '-' factor | '(' expr ')' | number | '$' name
```

The operators `* / %` bind more tightly than `+ -`. Use parentheses to group
terms. Coordinates, dimensions, rotations, gaps, corner radii and group scales
accept expressions. On a path, both anchors (`at=`) and Bézier handles (`c1=`,
`c2=`) can move over time.

Spaces inside parentheses are fine. A rotation expression can end in `deg`.
For `radius=` and group `scale=`, a comma outside a function call separates the
two axes. For instance, `scale=max(0.1,$p),1` stretches only the horizontal axis.

```
place bar shape=bar at=310,190+$i*60 size=20x20
group turn at=120,80 scale=(1 + 0.2*sin($t)) rotation=(30 * $t)deg
  place hub shape=dot center=0,0 radius=max(5,8*$p)
shape card template=rectangle
  round-corners $radius*2
```

`$name` resolves against the environment built from `let` bindings and `repeat`
loop variables. An undefined name is a positioned error that suggests the closest
known name; division or modulo by zero is an error.

### `let` bindings

A top-level `let <name> <expr>` binds a name to an `f64`:

```
let col 310
let inner $col+20        # later lets may reference earlier ones
```

Reference it as `$name` in any expression. A `let` name may **not** shadow a
`palette`/`tokens` entry of the same name (it would make `$name` ambiguous
between the number and the color token) — that is a positioned error. `let`
blocks round-trip verbatim: `emit` re-emits `let <name> <expr>` in declaration
order, before the shapes.

### `repeat` blocks

`repeat <var> <count>` expands its indented body `count` times. Allowed at the
top level and inside groups.

```
repeat i 4
  place dot shape=dot center=40+$i*60,40 radius=6
```

- `<count>` is an expression (evaluated with the `let` environment); it must be a
  non-negative integer ≤ 10000, else a positioned error.
- For `i` in `0..count`, the body is expanded with `$<var>` bound to `i`.
- Every `place` / `instance` / `group` / `createlink` **name** defined directly or nested in
  the body gets `-<i>` appended (`dot` → `dot-0`, `dot-1`, …) so names stay
  unique. References inside the same iteration to a sibling name defined in the
  same repeat body (`at=dot.center`, `clip=`, `mask=`, `textpath=`,
  `below=`/`above=`) are rewritten to the suffixed name; references to names
  outside the body are untouched.
- Nested repeats append their index after the outer one (`dot-0`, then inner
  → `dot-0-0`, `dot-0-1`, …).
- A `repeat` var may not shadow a `let` name or an enclosing `repeat` var
  (positioned error).

**Flattening caveat:** expansion happens at parse time, so the scene contains
only the expanded nodes — a `repeat` block does **not** survive in the model. Any
CLI command that re-emits the file (`inspect`, boolean ops, `transform`, …)
writes the concrete expanded nodes, not the original `repeat`.

## Modules

Shapes can be imported from other `.strok` files:

```
use "./face.strok"
use "./face.strok" as face
```

Namespaced import — shapes referenced as `face.eye`, `face.nose`:

```
use "./components.strok" as ui
place btn shape=ui.button at=10,10 size=100x40
```

Module files contain shape definitions (and their own `use` imports). The importing file provides the scene structure.

**Round-trip note:** an imported shape is re-emitted as its `use` line, not
inlined — re-saving a document that imports a module does not duplicate the
module's shape definitions into the file.

### Standard library (EXP-1)

Strøk ships a small standard library of reusable shapes **embedded in the
`strok` binary itself** — no files on disk needed. Import a module with a
`std/` path:

```
use "std/figures" as fig
use "std/arrows" as arr

place p shape=fig.person-standing at=0,0 size=40x100
  fill #2d5a1e
place a shape=arr.arrow-right at=60,20 size=60x24
  fill #c8863a
```

`std/<module>` (with or without the `.strok` suffix, with or without a `./`
prefix) is intercepted before any filesystem lookup — it works from any
document, in any directory, with nothing installed. Omitting `as <ns>` puts
the module's shapes in the bare namespace (`shape=person-standing`).

Available modules (list with `strok lib list`, or explore interactively with
`strok lib show <module>` / `strok lib search <query>`):

| Module | Shapes |
|---|---|
| `std/figures` | `person-standing`, `person-pointing`, `person-sitting`, `person-walking`, `head-side` |
| `std/arrows` | `arrow-right`, `arrow-curved`, `arrow-double`, `chevron` |
| `std/bubbles` | `speech-bubble`, `thought-bubble`, `callout-rounded`, `banner-ribbon` |
| `std/devices` | `phone`, `laptop`, `browser-window`, `projector-screen` |
| `std/furniture` | `table`, `chair-side`, `plant`, `whiteboard`, `sticky-note` |
| `std/nature` | shaders: `fjord`, `sky`, `stars`, `northern-lights`, `snowfall`, `rain`, `flames`, `smoke` |
| `std/lens` | shaders for `finish`: `water`, `heat`, `fringe`, `rays` |

The modules `std/nature` and `std/lens` hold [shaders](#6-shaders-pictures-computed-per-pixel).
Every shape in the others is geometry-only (no `fill`/`stroke` baked in) so a `place`
override decides the color — the same convention as any other imported shape.
Each is authored as ONE `template=path` shape using `subpath` for disjoint
parts (head vs. torso vs. limbs, table top vs. legs, …), because only shapes
(not groups or components) survive a cross-module `use` — see
`strok-core/src/dsl_parse.rs::resolve_imports`.

The library's source of truth lives in the repo at `std/<module>.strok` —
ordinary `.strok` files (parsed by the same parser as everything else) baked
into the binary via `include_str!` in `strok-core/src/stdlib.rs`.

---

## UX primitives: frames, layout, tokens, components (C8)

Above the geometry layer (shapes/places) the DSL has a UX layer for building
real UI: layout containers, generalized design tokens, and reusable components.
These are **additive and backwards-compatible** — every pre-C8 file parses,
renders, and round-trips unchanged. The UX layer is what `strok emit react|solid|
vanilla|tailwind|dtcg` turns into real component trees + token files (see
`CLI_SPEC.md`).

**Text as first-class UI (C9):** a `place` whose shape is `template=text` lowers
to a real, selectable, accessible DOM `<span>` carrying the text content — not
glyphs rasterized inside an SVG. Its `font-family`/`font-size`/`fill`/`text-anchor`
become `font-*`/`text-*` utility classes (symbolic where a `$font.body` token
exists). A `$font.<name>` reference also resolves to its token value in the
*rendered* SVG, so font tokens flow to both the code/token emit and the canvas.
The **`dtcg`** emit target writes the same generalized token system as a W3C DTCG
`design-tokens.json` (`{"$value", "$type"}` grouped by category) for interop with
Style Dictionary / Tokens Studio. The end-to-end fixture is
`test-fixtures/design-system.strok`.

### `tokens` — generalized design tokens

`palette` carries colors. `tokens` generalizes to every design-system category —
spacing, radius, type scale, shadows, motion — each referenceable as
`$category.name` (dotted spelling) anywhere a value is accepted:

```
tokens
  color.accent   #c8863a     # equivalent to a palette entry
  space.md       16
  radius.md      12
  radius.sm      6
  font.body      "IBM Plex Sans"
```

`palette` colors are *also* tokens, surfaced under the `color` category — so
`$copper` and `$color.copper` resolve to the same value. Tokens flow to the
Tailwind target's `@theme` (`--color-*`, `--spacing-*`, `--radius-*`, `--font-*`,
`--shadow-*`). A bare `name value` line (no dot) is filed under `color`.

The symmetric promise holds at render time: a color defined in a `tokens` block
(bare or `color.<name>`) resolves in `fill`/`stroke` exactly like a `palette`
entry — both the `$name` and `$color.name` spellings. On a name conflict the
`palette` definition wins (schemes only override palette entries).

### `frame` — a layout container

A frame is a clipping/layout box (a Figma frame / artboard) — distinct from
`group`, which is a transform-only geometry grouping. A frame carries a layout
policy and its own fill/radius/opacity, and lowers to a styled `<div>`:

```
frame card layout=flex(col, gap=12, padding=16) size=320x200 at=0,0
  fill $surface
  round-corners $radius.md
  place title shape=ui.heading at=0,0 size=200x20
  place body  shape=ui.paragraph at=0,30 size=200x40
```

Layout values:

```
layout=none
layout=flow
layout=flex(row|col [, gap=N] [, padding=N | x,y | t,r,b,l] [, align=start|center|end|stretch] [, justify=start|center|end|between])
layout=grid(columns=N [, gap=N])
```

A frame's children are `place` / `frame` / `group` / `instance` lines, indented.
Its attrs (`fill`, `round-corners` — a number or `$radius.*` token, `opacity`)
precede the children. In the SVG/PNG preview a frame renders as a `<g>` with a
background rect; in code emit the `layout=` becomes flex/grid CSS.

### `component` / `instance` — reusable UI

A `component` is a named, parameterizable subtree with declared variants and
props; an `instance` places one with overrides. Each component emits its own
component file (`Button.tsx`); instances become `<Button variant=… prop=… />`.

```
component button variants=[primary, ghost] props=[label:text]
  frame root layout=flex(row, gap=8, padding=10,16)
    fill $accent
    round-corners $radius.sm
    place icon shape=ui.dot at=0,0 size=10x10

instance cta from=button variant=primary label="Get started" at=20,160
```

- `variants=[a, b, …]` — declared variant names (first is the default).
- `props=[name:type, …]` — props that drive the emitted component's props.
- `instance <name> from=<component> [variant=v] [prop=value …] [at=x,y] [size=WxH]`.

> **Round-trip + eyes invariant (non-negotiable):** every UX construct survives
> `parse(emit(scene)) == scene` and renders to SVG/PNG, so an agent can always
> inspect it as an image. (Variant-scoped *style overrides* are reserved for a
> later slice; instances carry the variant as a prop today.)

---

## Worlds: solid things in real light

A `world` is a room with depth inside the drawing. It is lit by tracing paths of
light, so shadows, reflections, glass and blur behave as they do in a photo.
The room is an ordinary layer: flat shapes can lie below it, on top of it, and
stand inside it.

```strok
documentsize 1280x720

shape logo template=text
  content "Lace"
  font-size 200
solid letters template=extrude shape=logo depth=0.12
  material brass

world room
  light window
  floor oak
  place letters solid=letters at=0,0,0 size=1.4xauto
  place ball solid=sphere at=0.9,0,0.4 size=0.2
    material glass
  camera wide from=1.2,1.1,3.2 look=letters aperture=2.8
```

Positions are `x,y,z`: right, up, and towards the viewer. A length of 1 is about
a meter. Things stand on the floor, so `at=0,0,0` puts the bottom of a thing in
the middle of it.

### `world`

`world <name> [at=x,y] [size=WxH] [opacity=] [blend=] [exposure=] [samples=]`

`at` and `size` are the rectangle on the page, which is the whole page unless
something else is said. `exposure` is in stops. Rooms can stand in groups, frames
and components. The lines inside it:

| | |
|---|---|
| `light <name>` | Where the light comes from. Lamps: `studio` (the usual), `softbox`, `window`, `rim`, `dark`. Skies: `noon`, `golden-hour`, `blue-hour`, `overcast`, `night`. |
| `light "place.hdr"` | A photo of a real place, all the way around, as the light and the backdrop. |
| `floor <material>` | A floor. `floor shadow` is invisible and only receives shadows. `height=` moves it, and the things that stand on it follow. |
| `backdrop none`, `sky` or `#hex` | What is seen behind the things. With `none` the page shows. |
| `place <name> solid=` or `shape=` | One thing. |
| `camera <name>` | Where it is seen from. The first camera is used, and a timeline can go to the others. |
| `repeat i 5` | The lines below it, five times. |

Every light has `strength=`. A sky also has `sun=` (degrees above the horizon),
`heading=` (degrees around), `haze=` and `clouds=`. A photo has `heading=`,
`strength=` and `eye=`, the height above the floor it was taken from.

**A photo is the fastest way to a believable picture.** With `backdrop sky` and
`floor shadow` the ground of the photo becomes the floor, and things leave their
shadows on it:

```strok
world outside
  light "forest.hdr" heading=40
  backdrop sky
  floor shadow
  place chair solid=chair
  camera a from=1.2,1,3 look=chair
```

### `place` in a world

`place <name> solid=<solid>|shape=<shape or component>`, with

- `at=x,y,z` for where it stands, or `center=x,y,z` for where its middle is.
- `on=<thing>` to stand on top of something. `at` then moves it from there.
- `size=`: one number for the longest side, `WxH` or `WxHxD`, where one of them can be
  `auto`. A `sphere`, `box`, `cylinder`, `cone`, `torus` or `capsule` needs no
  `solid` line of its own.
- `rotation=30` around the upright axis, or `rotation=x,y,z`.
- `scale=`, and any material attribute.
- `visible=false` to leave it out of the picture, together with its shadow. It keeps
  its place: what stands `on=` it stays there, and a camera that looks at it does not
  move. A number works too, where 0 is hidden.

`shape=` stands a flat drawing up in the room, like a poster or a screen. A
component works too, with everything that moves in it. It is as large as the page,
so what it leaves empty counts in its size. Its colors are exactly those of the
drawing.

### `solid`

`solid <name> template=<kind> [size=] [bevel=]` makes a thing that can be placed
many times. The kinds are the six above and

- `extrude shape=<shape> depth=`: a drawing or a text with thickness.
- `lathe shape=<shape>`: a profile turned around its left edge, for vases, cups and
  lamps.
- `model src="chair.glb"`: a 3D model from another tool, in glTF format. It keeps
  its own size and materials. `clip="Walk"` runs one of its animations with the
  clock, and `moment=$t*2` decides how many seconds into it. Compressed files
  (Draco, meshopt, KTX2) are not read.

### Materials

`material <name>` below a solid, a place or a floor. Built-in names:

`paint` `paper` `plastic` `rubber` `ceramic` `lacquer`, `gold` `silver` `copper`
`brass` `steel` `brushed-steel` `aluminium` `iron` `chrome` `hammered-copper`, `glass`
`frosted-glass` `water` `rippled-water` `diamond` `ice`, `wax` `skin` `milk`, `marble`
`dark-marble` `concrete` `plaster` `terrazzo` `oak` `walnut` `planks` `tiles`, `linen`
`velvet` `leather` `snow`.

`fill` changes the color, and takes gradients and shaders. Give your own a name
with a `material` line at the top level:

```strok
material rust from=iron fill=#a04020 roughness=0.8 texture=concrete
```

The values go from 0 to 1 unless something else is said:

| | |
|---|---|
| `metal` `roughness` `clear` | metal or not, polished to matte, how much light goes through |
| `coat` `fuzz` `soft` | varnish on top, cloth that lights up at its edges, light that sinks in |
| `glow` | gives light. 1 is as bright as white paper |
| `bend` | how much light bends in it: 1.33 for water, 1.5 for glass |
| `texture` `grain` `bump` `wear` | the pattern of another material, its size, its depth, and small scratches |

### `camera`

- `from=x,y,z` is where it stands. `orbit=right,up` in degrees with `distance=` goes
  around instead. Without either it finds a view that shows everything.
- `look=` is a thing or a point. A camera follows a thing that moves.
- `lens=` in millimeters: 24 is wide, 50 is usual, 100 is close.
- `aperture=2.8` blurs what is not in focus, and 16 hardly does. `focus=` is another
  thing or point than the one it looks at.
- **`fit=<thing>` stands right in front of a flat drawing, so that it fills the
  picture.** The drawing then looks just as it does without a world. Go from there to
  another camera, and a flat page turns out to stand in a room. See
  [Make it real](../examples/make-it-real/).

### Between flat and solid

A thing in a world has a rectangle on the page. Flat shapes can use it like any
other: `place label shape=note at=room.ball.top align=bottom offset=0,-12` follows the
ball wherever it and the camera go. While the ball is behind the camera, the label is
not drawn.

### Speed

Worlds need a graphics card that can trace rays, and an error says so when there is
none. `samples=` in the document decides what full quality is, and `--quality 0.1`
gives a draft in a tenth of the light. A picture of a room where nothing moves is
kept, and drawn once.

Few samples leave grain. A small neural network that comes with Strøk finds the
neighbours that show the same light, and the renderer averages those. That makes a
draft at `--quality 0.03` good enough to judge light and color by, and
`--quality 0.25` good enough for most films. Full quality is for stills, for glass and for
the small shadows between things. The network never paints anything of its own, and
[you can train it again](denoiser/README.md).

When a film has a score, the finished song is kept on disk in the folder for caches.
The next picture from the same film then starts at once.

## Full Example

```
documentsize 200x200

shape head template=ellipse
  fill #ffcc88

shape eye template=ellipse
  fill #333333

shape mouth template=path
  addpoint left at=0,0
  addpoint mid at=30,15 mode=catmull-rom
  addpoint right at=60,0 mode=catmull-rom
  stroke #a0522d
  stroke-width 3

shape badge template=rectangle
  round-corners 6
  fill #3b82f6
  stroke #2563eb
  stroke-width 1

place head shape=head at=0,0 size=200x200
place left-eye shape=eye at=60,70 size=20x20
place right-eye shape=eye at=120,70 size=20x20
place smile shape=mouth at=70,130 size=60x15
place nametag shape=badge at=50,170 size=100x24
```

---

## File Format Details

### Encoding

UTF-8 text. File extension: `.strok`.

### String Values

Attribute values containing spaces use double quotes:

```
font-family "Helvetica Neue"
content "Hello World"
```

Simple values (colors, numbers, unspaced names) are unquoted.

### Compilation

The CLI compiles `.strok` text to an internal representation for rendering. The text file is always the source of truth.

```
strok -f mascot.strok render --out mascot.png    # parse → render → PNG
strok -f mascot.strok export svg --out mascot.svg # parse → emit SVG
strok -f mascot.strok inspect                     # print DSL
strok -f mascot.strok inspect --svg               # print resolved SVG
```

### Diagnostics & error recovery (C6 / E3.1)

Parse errors are **positioned**: they report the line + column of the offending
token, draw a caret snippet under it, and — for a mistyped keyword, operation, or
attribute — suggest the closest valid spelling ("did you mean …?", by edit
distance). A bare positional `x,y` where a keyed `at=x,y` is required is called
out specifically. See `CLI_SPEC.md § DSL parse diagnostics` for examples.

The library also exposes an **error-recovering** parser
(`dsl_parse::parse_file_recover`): one malformed top-level block no longer aborts
the whole parse — the parser skips it, records a diagnostic, and keeps going,
returning a best-effort scene plus every diagnostic. The DSL itself is unchanged
and remains **additive / backwards-compatible**; diagnostics only improve the
*reporting* of invalid input.


---

## Motion & Video (Strøk Motion)

Every animated `.strok` file is a still drawing as well. `strok render` draws it as
it is written, before the timeline moves anything, and `strok render --at 2s` draws a
moment of the film. Two composable layers drive motion:

### 1. Procedural time expressions

Any numeric expression (`at=`, `size=`, `rotation=`, `offset=`, `opacity`,
`blur`, `stroke-width`, `let`, `repeat`) can reference built-in time variables:

- `$t` — elapsed seconds (`0.0` in static renders)
- `$p` — normalized progress `0..1` across the animation duration
- `$frame` — zero-based frame index
- `$fps` — frames per second (default `30`)
- `$duration` — total duration in seconds

And built-in math / easing functions: `sin`, `cos`, `tan`, `atan2`, `deg`, `rad`, `abs`, `sqrt`,
`floor`, `ceil`, `round`, `min`, `max`, `pow`, `exp`, `log`, `sign`, `mod`, `fract`, `step`, `lerp`,
`mix`, `clamp`, `smoothstep`, `wave` (`0..1` smooth oscillation), `pingpong`,
`ease_in`, `ease_out`, `ease_in_out`, `ease_in_quad`, `ease_out_quad`,
`ease_in_out_quad`, `ease_in_cubic`, `ease_out_cubic`, `ease_in_out_cubic`,
`ease_in_sine`, `ease_out_sine`, `ease_in_out_sine`, `ease_out_back`,
`ease_in_out_back`, `ease_out_bounce`, `ease_out_elastic`, `spring`, plus
constants `pi` and `tau`.

Three more help motion look natural:

- `noise(x)` drifts smoothly between -1 and 1. `at=noise($t*2)*6,noise($t*2+40)*6`
  is a hand-held camera. Add a number to `x` to get another, unrelated drift.
- `hash(x)` is a random number from 0 to 1, always the same for the same `x`.
  Use it to scatter things in a `repeat`.
- `remap(x, a, b, c, d)` moves the range `a` to `b` onto `c` to `d`, and stops at
  the ends. `opacity remap($beat, 4, 8, 0, 1)` fades in from beat 4 to beat 8.

### 2. Declarative `timeline` blocks

```strok
timeline duration=6s fps=30
  0s..6s scheme base -> dawn ease=in-out-sine
  0s..3s token glow #ffd670 -> #ffffff ease=out
  0s..6s moon at 160,120 -> 260,60 ease=in-out
  1s..5s telescope rotation -28deg -> -12deg ease=in-out-cubic
  0s..2s title opacity 0 -> 1 ease=out-back
```

Track kinds:
- `<start>..<end> scheme <from> -> <to> [ease=<curve>]` — morphs every palette
  `$token` (including gradient stops!) in perceptually uniform **Oklab** color
  space (`base` or `default` selects the base palette).
- `<start>..<end> token <name> <#hex1> -> <#hex2> [ease=<curve>]` — morphs a
  single palette token in Oklab.
- `<start>..<end> <target> <prop> [<from>] -> <to> [-> <to>…] [ease=<curve>]` — animates a
  named `place`, `group`, `frame`, `instance`, `boolean` or `world`. Supported
  properties: `at`, `offset`, `size`, `scale`, `rotation`, `opacity`, `blur`, `fill`,
  `stroke`. A property that the target does not have is an error.
- `<start>..<end> <target> enter|leave [<look>] [by=<distance>] [ease=<curve>]` — brings
  something into view, or takes it away.

**Leave out what the timeline can find out.** A movement without a start goes on
from wherever the thing is, and it can pass several values in equal parts of the
time:

```strok
timeline duration=8s
  0s..1s title enter rise
  1s..2s moon at -> 260,60
  2s..5s moon at -> 300,90 -> 340,60 -> 300,30
  7s..8s title leave fade
```

`enter` hides a thing until the line starts, and `leave` hides it after the line
ends. The looks are `fade`, `rise`, `fall`, `left`, `right`, `pop` and `type`, where a
text appears one letter at a time. `by=` is how far it moves.

**`stagger=<time>` lets many things go one after another.** `dot-*` is everything with
a name that starts with `dot-`. With `stagger`, a group, a frame or a placed component moves the things inside it.
A negative time starts with the last one.

```strok
  0s..0.6s dot-* enter pop stagger=0.08s
  2s..3s menu offset 0,0 -> 0,20 stagger=-0.1s
```

**Moments can have names.** `cue <name> <time>` gives one a name, and the sections of
an attached `.lace` score have names already. Add or subtract a time from either.
When a section is played several times, `chorus.2` is the second one. A section called
"Big Drop" is `big_drop` here, and `section="Big Drop"` in a `shot`. In a shot of a
`sequence`, times count from where the shot begins, and the names still mean the same
moments of the score.

```strok
timeline duration=8bars audio="song.lace"
  cue drop chorus+4beats
  drop-1beat..drop title leave fall
  drop..drop+1bar logo enter pop
```

**A dot goes inside.** `room.mug` is the mug in the world `room`, and `card.title` is the
title in the component `card`, in every copy of it. When `first` is one copy, placed
with `instance`, `first.title` is the title in that copy only, on top of what every copy
does.

| In a world | |
|---|---|
| `room.mug at`, `rotation`, `scale`, `glow` | moves or lights up one thing |
| `room.mug visible false -> true` | changes when the line ends, with nothing in between. `3s..3s` is a cut |
| `room.mug enter pop` | solid things use `pop`, `rise`, `fall`, `left` and `right` |
| `room.camera flat -> wide` | goes from one camera to another |
| `room.light sun`, `heading`, `haze`, `clouds`, `strength`, `eye` | changes the light |
| `room.exposure 0 -> 1` | in stops |

A group `scale` track replaces the group's authored scale at each frame.
Endpoints can be uniform or per-axis, for example
`0s..2s emblem scale 0.5 -> 1,1.25 ease=in-out`.

Easing curves: `linear`, `in`, `out`, `in-out`, `in-quad`, `out-quad`,
`in-out-quad`, `in-cubic`, `out-cubic`, `in-out-cubic`, `in-sine`, `out-sine`,
`in-out-sine`, `out-back`, `in-out-back`, `out-bounce`, `out-elastic`, `spring`.

### 3. Virtual `camera` tracks

These move over the flat page. The cameras of a `world` have
names of their own, as above. Animate the viewport (`viewBox`) smoothly without transforming every element:

```strok
timeline duration=5s fps=30
  0s..5s camera view 0,0,640,360 -> 140,40,360,202.5 ease=in-out-sine
  0s..3s camera zoom 1 -> 1.4 ease=in-out
  2s..5s camera pan 0,0 -> 60,-20 ease=in-out-cubic
```

`camera view` animates the base `(x, y, w, h)` rectangle; `camera zoom` zooms
about the view center; `camera pan` shifts `(x, y)`. All three compose cleanly.

### 4. Multi-file imports & `sequence` movies

`use "./shared/palette.strok"` imports `palette` tokens, `scheme` blocks,
`component` definitions, and `shape` definitions (with local definitions taking
precedence and diamond imports supported). Time variables (`$t`, `$p`, …) flow
into imported files.

Assemble multi-shot movies with a top-level `sequence` block:

```strok
documentsize 1280x720

sequence fps=30 audio="./audio/score.wav"
  shot "./shots/01_intro.strok" transition=fade(0.8s,#050816)
  shot "./shots/02_main.strok" duration=5s transition=crossfade(0.9s)
  shot "./shots/03_outro.strok" scheme=dawn transition=wipe-right(0.6s)
```

Supported shot transitions: `cut`, `fade(<dur>[,<#color>])`,
`crossfade(<dur>)`, `wipe-left(<dur>)`, `wipe-right(<dur>)`.

### 5. Lovelace `.lace` audiovisual sync & audio-reactive variables

Attach a Lovelace `.lace` score directly to a `sequence` or `timeline` via
`audio="./audio/score.lace"` (or a pre-rendered `.wav` file):

```strok
sequence fps=30 audio="./audio/score.lace"
  shot "./shots/01_title.strok" section=intro transition=fade(1beat,#040712)
  shot "./shots/02_vigil.strok" section=vigil transition=crossfade(1beat)
  shot "./shots/03_signal.strok" section=signal transition=crossfade(1beat)
```

- **Musical units**: durations, track spans, and transitions accept `bars`/`bar`
  and `beats`/`beat` in addition to `s`/`ms` (resolved from the `.lace` tempo
  map or explicit `bpm=<N>`).
- **Section locking**: `section=<name>` pins a shot directly to the exact
  start/end boundaries of a named `section` in the `.lace` song; overlapping
  transitions center across the barline so subsequent sections never drift.
- **Audio-reactive expression variables** (all default gracefully when rendered
  statically without audio):
  - Musical clock: `$bpm`, `$beat`, `$bar`, `$beat_phase` (`0..1`)
  - Spectral & dynamics (`0..1`): `$audio_rms`, `$audio_peak`, `$audio_bass`,
    `$audio_mid`, `$audio_high`, `$audio_onset`
  - Isolated Lovelace stems (`0..1`): per-track `$stem_<track_name>`, cross-section group `$stem_<group_name>`, and post-FX mixing bus `$stem_<bus_name>`

A picture that is shown with a song in Lovelace needs no `audio=`. The signals, the
stems and the names of the sections then come from the mix of that song, and the
picture changes when the song does. The stems have the names that the tracks have in
the text of the song: a track called "Lead Vocal" is `$stem_lead_vocal`. An `audio=`
of its own always wins. A stem that does not exist is 0, and the preview says which
ones there are. While the song has an error, a preview is shown as if the song was
silent and says why. An export stops with the error.

### 6. Shaders: pictures computed per pixel

When a gradient is too plain, a `shader` computes the color of every pixel. It
runs on the graphics card, so a mountain landscape at 1280x720 takes a few
hundredths of a second.

```strok
shader sea calm=0.5 deep=#06263a light=#ffd9a0
  fn swell(p: vec2f) -> f32 {
    return fbm(p * vec2f(3.0, 14.0) + vec2f(time * 0.2, -time * 0.5), 5);
  }
  let h = swell(uv) * (1.0 - calm);
  return vec4f(mix(deep, light, smoothstep(0.1, 0.5, h)), 1.0);

shape water template=rectangle
  fill shader(sea, calm=0.3 + 0.2*sin($t))

place water shape=water at=0,360 size=1280x360
```

The first line declares **parameters with their defaults**. A number becomes an
`f32` and a `#hex` color becomes a `vec3f`. The indented lines below are
[WGSL](https://www.w3.org/TR/WGSL/) statements that end by returning a
`vec4f(red, green, blue, opacity)`. Helper functions sit beside them.

A paint is `shader(<name>, <param>=<value>, …)`, and works for the `fill` and
`stroke` of shapes and text. Values are expressions, so they follow `$t`,
`$audio_bass` and a `let`. A color value is a `#hex` or a palette `$token`.

Every body can read:

| | |
|---|---|
| `uv` | position in the shape, from `0,0` at the top left to `1,1` |
| `pos` | the same position in document units |
| `size` | the size of the shape in document units |
| `time` | seconds, the same as `$t` |

And call:

| | |
|---|---|
| `hash(p)` `hash3(p)` | a random value from 0 to 1, always the same for the same `p` |
| `noise(p)` `noise3(p)` | smooth noise from -1 to 1 |
| `fbm(p, octaves)` `fbm3(p, octaves)` | layered noise: clouds, rock, water |
| `voronoi(p)` | `x` is the distance to the nearest scattered point, `y` a random value for that cell |
| `rotate(radians) * p` `smin(a, b, k)` | turn a point, melt two distances together |
| `linear(c)` `srgb(c)` | convert a color to light and back |
| `luma(c)` `tonemap(light)` | brightness, and bright light to a color that fits the screen |

Colors arrive the way they are written in the document. Convert them with
`linear` before adding light together, and return through `tonemap` or `srgb`.
Add `samples=4` to the first line when a shader has hard edges of its own.

Mistakes are reported with the line in the `.strok` file. `use` imports shaders
together with shapes, so `use "std/nature" as nature` gives
`shader(nature.fjord)`.

### 7. `finish`: treat the whole picture like film

A `finish` block runs on every finished frame, one line after the other:

```strok
finish
  shutter 180 samples=12
  shader(lens.water, level=0.7)
  bloom 0.5 threshold=0.8 radius=40
  grade exposure=0.2 contrast=1.08 saturation=1.05
  vignette 0.3
  grain 0.04 size=1.5
```

- `shutter <degrees> [samples=<n>]` — **motion blur**. 180 degrees keeps the
  shutter open for half of each frame, like most film. Each frame is drawn
  `samples` times, so exports take that much longer.
- `bloom <amount> [threshold=] [radius=]` — bright areas glow.
- `grade [exposure=] [contrast=] [saturation=]` — exposure is in stops.
- `vignette <amount>` — darker corners.
- `grain <amount> [size=]` — film grain that changes with every frame.
- `shader(<name>, …)` — any shader. It reads the picture with `frame(uv)`.

In a `sequence`, each shot has its own `finish` block.

### 8. `blend`: how a layer meets what is below it

`blend <mode>` belongs beside `fill` in a shape or a `place`. A place and a group
also take `blend=<mode>`. The modes are those of CSS: `multiply`, `screen`, `overlay`,
`darken`, `lighten`, `color-dodge`, `color-burn`, `hard-light`, `soft-light`,
`difference`, `exclusion`, `hue`, `saturation`, `color`, `luminosity`.

Use `screen` for things that give light, such as fire, stars and glows. Use
`multiply` for shadows and ink.

