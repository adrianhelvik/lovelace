# Lovelace DAW — Sprint 577: Automation recording

Sprints 361–375 gave the DAW automation *curves* — track volume / pan /
transpose lanes and master vol / pan lanes, all stored as `AutoPoint[]`
(`{beat, value, curve?}`) and hand-drawn in `AutomationOverlay`. Sprint 571
added macro knobs. The piece those docs still left open: **automation
recording** — capturing a *live control gesture* (a fader / pan drag during
playback) straight into an automation curve, the way every linear DAW records
a mix move. That is this sprint.

## What ships

- A global **Automation Write** arm in the transport bar — an `Auto` chip,
  **OFF by default**, red-tinted (`--color-record`) when armed and pulsing while
  it's actually capturing (armed **and** playing). When off, dragging any
  control behaves exactly as before.
- When armed **and** the transport is playing, dragging an automatable control —
  **track volume, track pan, master volume, master pan** — captures timestamped
  `(beat, value)` samples for the length of the gesture. The live beat comes
  from `transport.positionBeats(bpm())`; the drag still moves the underlying
  control as always (so you hear and see the move), and the recording rides on
  top.
- On gesture end (pointer-up, or a 350 ms idle safety net for native
  `<input>` sliders whose pointer-up we don't observe), the samples are
  **thinned** and **spliced** into that parameter's automation curve over the
  exact beat range the gesture spanned — points outside the range are preserved,
  points inside are replaced. The result is plain linear `AutoPoint`s, so it
  round-trips through save / emit / import identically to hand-drawn automation.
- Visual feedback: the affected lane updates immediately (it's the same
  `handleChangeAutomation` / `handleSetMaster*Curve` the overlay uses, so the
  overlay redraws for free), and while armed-and-playing the mixer faders / pan
  sliders show the red `--color-record` accent so it's obvious a drag is being
  written.

## The pure core — `daw/src/automationRecord.ts`

A total, dependency-free module (no Solid, no DOM), unit-tested in isolation:

- `sampleToBeat(positionSamples, channels, sampleRate, bpm)` — the
  beat-timestamping math, mirroring `transport.ts`'s `samplesToBeats`, guarded
  against degenerate params. (The App samples `transport.positionBeats` directly,
  but the math is duplicated here so it's covered by a test.)
- `thinSamples(samples, tolerance)` — a **vertical-error Ramer–Douglas–Peucker**:
  it keeps the sample whose *value* deviates most from the straight line between
  a segment's endpoints and recurses while that deviation exceeds `tolerance`.
  Endpoints are always kept; perfectly collinear runs collapse to two points.
  Deviation is measured on the value axis only (not perpendicular distance in
  mixed beat/value units) because automation error is a *value* error.
- `dedupeByBeat(samples)` — sorts by beat and keeps the last value at a shared
  beat, so a stalled clock can't defeat the thinner.
- `spliceCurveRange(existing, points, startBeat, endBeat)` — replaces every
  existing point inside the **closed** range `[start, end]`, preserves those
  strictly outside, returns sorted-by-beat. Tolerates a reversed range.
- `recordIntoCurve(existing, samples, tolerance)` — the full pipeline: dedupe →
  thin → splice over the gesture's own beat span. Empty gesture ⇒ curve
  untouched.

Tolerances (value units): pan `0.02`, volume `0.015` — chosen so a deliberate
move survives while dither from a shaky hand collapses.

## App wiring — `daw/src/App.tsx`

- `autoWrite` signal + `autoWriteActive` memo (`autoWrite() && playing`).
- A mutable per-gesture buffer (`autoRecGesture`) keyed by target
  (`track-vol:<id>` / `track-pan:<id>` / `master-vol` / `master-pan`).
  `recordAutoSample(target, value)` is a **no-op unless armed and playing**, so
  the four commit handlers call it unconditionally:
  `handleChangeVolume`, `handleChangePan`, `handleChangeMasterVolume`, and the
  new `handleChangeMasterPan` (which replaces two inline master-pan setters).
- `finalizeAutoGesture()` reads the target's current curve, runs
  `recordIntoCurve`, and writes it back through the *existing* curve setters
  (`handleChangeAutomation` for tracks, `handleSetMaster*Curve` for master) —
  one undo step per gesture. It fires on pointer-up (window listener), on the
  idle timer, when the transport leaves `playing`, and when disarming.
- `Auto` chip in `TransportBar.tsx`; red fader / pan accents plumbed into
  `Mixer.tsx` via one `autoWriteActive` prop.

## Scope / exclusions

- **Touch-write only.** We write while the pointer is down and replace the beat
  range the gesture spanned. No latch (hold last value to the next touch) and no
  read/trim modes — deliberately, to keep the semantics obvious. *Future work.*
- **Macro knobs are excluded.** A macro is one knob → *many* params
  (`Track.macros`, sprint 571) with no single automatable lane of its own, so a
  knob turn doesn't map cleanly onto one recordable curve. Recording the
  macro's *position* would need a new `macro:<i>` automation lane the model and
  emitter don't have. Left out on purpose; the underlying effect/synth params it
  drives aren't in the four-control scope either.
- Effect-param (`fx:i:j`) lanes exist and could be recorded the same way, but
  are out of this sprint's scope.

## Round-trip

Recorded curves are ordinary `AutoPoint[]` written into `Track.automation` /
`Session.master_automation` — the same fields the overlay writes and the
Rust emitter already reads (`automation_curve_lace`, sprints 361–375). No model
or schema change, so `.lvld` save/load and `.lace` emit are byte-identical to
hand-drawn automation. No Rust touched.

## Tests

`daw/src/automationRecord.test.ts` (Vitest, 17 cases): `sampleToBeat`
tempo/channel math + degenerate guards; `thinSamples` endpoint-keeping,
collinear collapse, tolerance keep/drop, recursive multi-corner; `dedupeByBeat`;
`spliceCurveRange` replace-inside / preserve-outside / inclusive boundaries /
empty curve / reversed range; `recordIntoCurve` full pipeline + empty-gesture
no-op + plain-linear (no `curve` field) output.

`pnpm test` (209 vitest green), `tsc --noEmit` clean.
