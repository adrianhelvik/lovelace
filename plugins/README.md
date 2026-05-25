# Lovelace plugins

A **plugin** is an ordinary Lovelace package — a `.lace` file in this directory
that declares one or more `instrument`s and/or `effect`s and `export`s them by
name. The DAW scans this directory on startup, reads each device's parameter
schema, and surfaces them in its pickers with auto-generated knobs. There is no
binary plugin format and no separate SDK: **the language is the plugin format.**

This is the same module system any `.lace` file uses (`from "pack" import { … }`,
see SPEC §10) — the DAW just discovers the packages for you and wires the
imports automatically.

## Where plugins live

- **Bundled:** this `plugins/` directory in the repo. The two starter packs
  (`bass.lace`, `fx.lace`) live here.
- **Override:** set `LOVELACE_PLUGINS_DIR` to point the DAW at a different
  directory.

One `.lace` file is one **pack**; it can export any number of devices. The file
stem (`bass` for `bass.lace`) is the import name.

## Authoring an instrument

An `instrument` is a note-driven sound source. It reads the incoming note via
`@pitch` (and `@velocity`, `@gate`, …) and produces a signal at `out`.

```lovelace
instrument round_bass(cutoff: 200hz..6000hz = 1200hz, res: 0.0..1.0 = 0.4, punch: 0.02..0.6 = 0.18) {
  node osc = saw(freq: @pitch)
  out = osc -> lpf(freq: cutoff, res: res) -> adsr(a: 0.005, d: punch, s: 0.6, r: 0.15)
}

export instrument round_bass
```

A few things to note:

- **Declare, then export by name.** `export instrument round_bass` goes on its
  own line *after* the declaration. `export instrument foo(...) { … }` (an inline
  declaration) does **not** parse — this is the one easy mistake to make.
- **Parameters carry a range and a default:** `name: min..max = default`. The
  range bounds may carry units (`200hz..6000hz`, `-24db..6db`, `20ms..2s`); the
  default may too. The DAW turns each into a labelled slider.
- `out = …` is the instrument's output. Anything in scope (`saw`, `lpf`, `adsr`,
  the params) composes with `->`.

## Authoring an effect

An `effect` is a signal processor: it takes the incoming signal and transforms
it. The body is a signal chain that the upstream signal flows into.

```lovelace
effect warmth(drive: 0.0..1.0 = 0.3, tone: 2000hz..18000hz = 9000hz) = saturate(drive) -> lpf(freq: tone)

export effect warmth
```

Used as `… -> warmth(drive: 0.5)`, the incoming signal feeds the first node of
the body (`saturate`), and the effect's output is the end of the chain (`lpf`).
Parameters work exactly as they do for instruments (`min..max = default`, with
optional units).

## How parameters become DAW knobs

For every parameter the DAW reads, from the declaration:

| From the language | DAW control |
| --- | --- |
| `min..max` range | slider bounds |
| `= default` | initial value & double-click reset |
| unit on a bound/default (`hz`, `khz`, `db`, `ms`, `s`) | value-readout suffix |

A parameter with no numeric range/default (e.g. a string-union param like
`vowel: "a" \| "o"`) has no slider. Instrument knobs only appear when **all** of
an instrument's parameters are numeric (so editing one can't corrupt a string
param); such an instrument is still usable — you just edit its call text.

## Using plugins in the DAW

- **Instruments** appear in the Instrument Library under a **Plugins** category.
  Pick one and the track's instrument becomes a ready-to-edit call with default
  arguments (`round_bass(cutoff: 1200, res: 0.4, punch: 0.18)`). The library then
  shows a **parameters panel** with a slider per param — drag to tune; the call
  is rewritten live (and a trailing `-> …` chain is preserved).
- **Effects** appear in the Effect Rack's "Add effect" picker tagged **plugin**,
  with the same auto-generated knobs the built-in effects get.
- **Imports are automatic.** You never manage import lines: when the project is
  played, bounced, or exported, the backend scans the session for plugin device
  names and emits the right `from "pack" import { … }` lines. This also means a
  plugin device typed by hand into a track's instrument expression just works.

## Using plugins in raw `.lace`

Outside the DAW, a pack is a normal module:

```lovelace
from "bass" import { round_bass }
from "fx"   import { warmth }

synth lead = round_bass(cutoff: 1800) -> warmth(drive: 0.4)
```

When rendering a file directly, imports resolve relative to the file's
directory (or the plugins directory the host passes).

## Samples

Plugins are **code, not content.** Keep packs sample-free — they are tiny,
diffable text and belong in version control. Sample-bearing instruments are
intentionally out of scope for now; if that changes, sample payloads will be
kept separate from the repo (never committed to git).

## Checklist for a new pack

1. Create `plugins/<name>.lace`.
2. Declare your `instrument`/`effect`(s) with `min..max = default` parameters.
3. `export instrument <name>` / `export effect <name>` (by name, on their own
   lines).
4. Restart the DAW — the devices appear in the pickers. (Packs are scanned
   once at startup; there is no in-app reload yet.)
