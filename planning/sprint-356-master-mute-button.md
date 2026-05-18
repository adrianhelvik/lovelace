# Lovelace DAW — Sprint 356: Master mute button

Per-track mute existed (`Track.muted`); master FX bypass exists
(`master_fx_bypass` from sprint 346). But there was no one-click
"silence the whole output" gesture — to A/B-listen between the mix
and "no DAW playback" you had to drag the master fader down (lossy,
since you forget exactly where it was) or mute every track in turn.

This sprint adds `Session.master_muted` plus an M button on the master
strip. Clicking it silences the bounce by folding 0 into every track's
emitted volume scale, *without* touching the static `master_volume`
slider — so toggling back off restores the previous level exactly.

## Behaviour

- New M button at the top of the master strip header. Bright red when
  active, panel-neutral when off.
- When muted:
  - Every track's emitted `vol_scale` becomes
    `group_volume * 0 = 0` — the lace renders silently.
  - The static `master_volume` field is preserved (the slider keeps
    its position; the readout shows `MUTED` in red instead of dB).
  - The volume fader itself dims to `opacity-40` so the muted state
    is unambiguous from a glance.
- Toggle is a single setSession patch — undo-coalescable with
  surrounding edits per the existing history semantics.

## Implementation

`daw/src-tauri/src/session.rs`:
- `Session.master_muted: bool` with `#[serde(default)]` for
  forward-compat.
- Emit path: `master_static = if master_muted { 0.0 } else {
  self.master_volume }`, folded into `vol_scale` as before.
- New test `master_muted_silences_the_bounce` — sets `master_muted =
  true`, renders, asserts `peak < 1e-4`, also asserts the static
  `master_volume` is preserved.
- Sibling `master_muted: false,` appended after every
  `master_fx_bypass: false,` struct-literal across
  `session.rs` / `lace_import.rs` / `midi.rs` / `project.rs`.

`daw/src/types.ts`:
- `Session.master_muted?: boolean` mirroring the Rust side.

`daw/src/components/Mixer.tsx`:
- Two new props: `masterMuted`, `onToggleMasterMute`.
- Master strip header reflowed: `Master` label + M button side-by-
  side. Fader gets `opacity-40` when muted; readout flips to
  `MUTED` in red.

`daw/src/App.tsx`:
- Wires the two props at the Mixer call site; toggle handler patches
  `session.master_muted`.

Backend tests: 108 passed (one new — `master_muted_silences_the_bounce`).

## Not done / follow-ups

- No keyboard shortcut bound for "Master mute" yet. The transport
  bar's existing shortcut palette is the natural home.
- Master mute doesn't cooperate with the per-track solo system —
  it's a separate output-stage flag. If the user solos a track *and*
  master-mutes, the output is still silent. That matches the
  "master is downstream of tracks" model but could surprise.
- The audio engine doesn't pause its scheduler during master mute —
  audio still flows through the FX chain to the (zeroed) output. A
  future sprint could short-circuit the engine for CPU savings when
  the user holds a long mute (e.g. while focusing on tweaking the
  arrangement).
