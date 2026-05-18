# Lovelace DAW — Sprint 346: Master FX chain bypass

Per-track tracks have had a `fx_bypass` flag for ages: flip the whole
chain off without dismantling it, so you can A/B the bus dry-vs-
processed in one click. The master rack had no counterpart — to
compare with vs without the master limiter / EQ / glue-compressor,
you had to disable each effect inside the rack one at a time and re-
enable them after.

This sprint mirrors per-track `fx_bypass` on the master rack with a
`master_fx_bypass` flag, surfaced as a toggle on the existing
right-click submenu of the mixer's master FX button (sprint 342) and
as a visible bypass cue on the button itself.

## Behaviour

- Right-click the master `FX · N ⌇M` button → new entry **Bypass
  master FX chain** (or **Re-enable master FX chain** when already
  bypassed) sits above the `Open master rack…` fallback. The chain
  count and saved presets remain accessible.
- When bypassed, the button renders with a `line-through` and the
  muted-panel background — same visual language per-track `fx_bypass`
  uses in the mixer strip. The tooltip switches to "master FX chain
  (N) — BYPASSED (right-click to re-enable)".
- At emit time the whole `master { mix -> fx... }` block is dropped
  while the chain is bypassed, so the audio matches "no master FX".
  The chain itself is preserved in the project file so flipping the
  toggle restores the previous limiter / EQ / compressor exactly.

## Implementation

`daw/src-tauri/src/session.rs`:
- New `Session.master_fx_bypass: bool` with `#[serde(default)]` for
  forward-compat. The emit path replaces the master-FX-active filter
  with `Vec::new()` when bypassed, so the post-`master { … }` block
  disappears.
- New test `master_fx_bypass_skips_the_chain_at_emit` asserting the
  emitted lace gains/loses the `master {` block as the flag flips.
- Sibling `master_fx_bypass: false,` appended after every
  `master_automation_view: None,` struct-literal across `session.rs`
  / `lace_import.rs` / `midi.rs` / `project.rs` (14 spots — the
  recurring annoyance noted in earlier sprint memories).

`daw/src/types.ts`:
- `Session.master_fx_bypass?: boolean` mirroring the Rust side.

`daw/src/components/Mixer.tsx`:
- Two new props: `masterFxBypass: boolean`, `onSetMasterFxBypass:
  (bypass: boolean) => void`. Button `classList` gains a
  `line-through` branch for the bypassed-and-non-empty case. Title
  changes accordingly.
- Right-click submenu grows a conditional "Bypass / Re-enable master
  FX chain" entry between the preset list and the "Open master
  rack…" footer.

`daw/src/App.tsx`:
- Wires the two new props at the Mixer call site; the setter writes
  through to `session.master_fx_bypass`.

Backend tests: 107 passed (the new test landed clean; existing tests
unaffected).

## Not done / follow-ups

- The master rack header itself doesn't yet show the bypass state.
  Inside the rack, you'd open the master and see effects active even
  though the bypass is on. A small visual cue ("(BYPASSED)" suffix
  in the rack title) would close that gap.
- No keyboard shortcut bound for "Bypass master FX" yet. Per-track
  bypass has one (via a chord); could add the master parallel.
- `master_fx_bypass` is a session-level flag; the toggle is *not*
  undo-coalesced. For consistency with track `fx_bypass` (which is
  a transaction-bound change) it could use the same history
  machinery, but the current behavior matches similar one-shot
  master flags.
