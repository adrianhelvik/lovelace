# Lovelace DAW — Sprint 579: MIDI CC learn for macros

Sprint 571 gave each track up to four **macro knobs** — one 0..1 position that
sweeps a set of effect / synth params at once. Sprints 573–574 brought **live
MIDI input**: the midir backend forwards note-on/off, CC and pitch-bend over the
`midi://event` channel, and the frontend plays the *armed* track's instrument.
So far only CC64 (sustain) was consumed; every other CC was dropped.

This sprint closes the loop between hardware and the sculpting surface: **MIDI
CC learn** — point a physical knob at a macro and turn it to control the whole
mapped timbre, hands-on.

## The gesture

Open a track's macro panel, hit **Learn** on a knob (it pulses copper —
"Listening…"), then twist a hardware knob. The next incoming CC (any channel,
controller ≠ 64) binds to that macro; the button becomes a **CC 74** chip with an
unbind (×). From then on, turning that hardware knob moves the macro live — the
knob slider slides, every mapped effect/synth slider moves, and the audio
re-voices, exactly as if you dragged the macro by hand.

## Model — one optional field

A macro gains a single optional field: `cc` — the controller number bound to it,
or unset. It rides along with the rest of the macro through save/load; the
emitter never sees it (like the whole macro construct, it's DAW-layer metadata).

- Frontend `daw/src/types.ts`: `Macro.cc?: number`.
- Rust `daw/src-tauri/src/session.rs`: `Macro.cc: Option<u32>`, with
  `#[serde(default, skip_serializing_if = "Option::is_none")]` — older project
  files (predating the field) load unchanged, and unbound macros stay out of the
  JSON. All `Macro { … }` initializers (project.rs tests) carry the field;
  `Track.macros` initializers in lace_import.rs are `Vec::new()` and untouched.

## Learn / bind state machine — `daw/src/macros.ts`

Pure, total, Solid-free, so the conflict rules are unit-testable:

- `RESERVED_CC = 64` — the sustain-pedal controller. Never bindable: a knob would
  fight the pedal's key-up deferral. Learn ignores it and `bindMacroCc` refuses.
- `ccToPosition(value) = clamp01(value / 127)` — 0 → 0, 64 → ~0.504, 127 → 1.
- `macroBoundToCc(macros, cc)` — index of the macro holding `cc`, or −1.
- `bindMacroCc(macros, i, cc)` — binds `cc` to macro `i`, **stealing** it from any
  other macro on the same track that held it (a CC drives ≤1 macro per track —
  the conflict rule). Pure: returns a new array, no-op (same ref) on a reserved
  CC or out-of-range index.
- `unbindMacroCc(macros, i)` — drops macro `i`'s binding.

### Coalescing dense CC — `MacroCcBatch`

A hardware knob emits many CC messages per animation frame; resolving each one
would thrash the audio graph (each macro move rewrites effect params + the
instrument string and re-voices). `MacroCcBatch` folds the stream into at most
one move per `(trackId, macroIndex)` per flush: `push` overwrites the pending
value so the **latest wins**, `drain` returns and clears. It is pure (no rAF, no
DOM) so the last-value-wins contract is unit-testable; `App.tsx` owns the single
`requestAnimationFrame` that flushes it. The final value is never dropped —
whatever is pending when the frame fires is applied, and a frame always follows.

## Wiring — `App.tsx`

The `midi://event` CC handler grew three branches:

1. **CC64** → unchanged sustain logic (reserved).
2. **Learn**: if a macro is listening (`macroLearnIndex` set, its panel open),
   the next CC binds via `bindMacroCc` on that panel's track and clears the learn
   state. Binding is its own undo step (a `onChangeMacros` mapping change), like
   add/rename/remap.
3. **Response**: otherwise, the CC moves the **armed** track's macro bound to it.
   The move goes through `scheduleMacroCc` → `MacroCcBatch` → one `handleTurnMacro`
   per frame — the same non-transactional path a knob drag uses, so sliders move
   and audio re-voices for free. It is **not** recorded as automation (macros were
   excluded from automation-write in sprint 577; verified no interaction).

### Target-track convention (documented)

Learn binds to the macro whose **panel is open** (`macroPanelTrackId`) — you're
looking at it. Live response follows the **armed** track (`armedTrackId`), the
same convention as live notes sounding the armed instrument (sprint 573).
Different tracks may share a CC number; only the armed track's bound macro
responds, so one hardware knob can mean different things per armed track. Binding
is independent of arming, so you can map a knob without arming first.

## UI — `MacroPanel.tsx`

Each knob row gains a control between the name and remove buttons:

- Unbound: a **Learn** chip. Clicking arms learn (pulsing copper, "Listening…");
  clicking again cancels. Closing the panel or Esc clears learn state.
- Bound: a copper **CC N** chip with an unbind (×). Its tooltip nudges you to arm
  the track if this panel's track isn't the armed one ("bound to CC N — arm this
  track for it to respond").

## Tests

- **`daw/src/macros.test.ts`** (+12 cases): `ccToPosition` 0/64/127 + clamping;
  `macroBoundToCc` lookup; `bindMacroCc` bind / steal / reserved-refusal /
  out-of-range no-op / non-mutation; `unbindMacroCc`; `MacroCcBatch` last-value
  coalescing, distinct-macro separation, empties after drain.
- **`daw/src-tauri/src/project.rs`**: the sprint-571 round-trip test now sets and
  asserts `cc: Some(74)` survives save/load.

`pnpm test` (230 vitest green), `tsc --noEmit` (clean) and `cargo test` (green)
all pass.
</content>
</invoke>
