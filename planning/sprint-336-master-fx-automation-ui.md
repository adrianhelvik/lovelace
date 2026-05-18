# Lovelace DAW — Sprint 336: Master FX param automation UI

Sprint 315 shipped the master FX rack and Lovelace β.0 / PL-000009 made
it audible. The engine has supported `EffectSpec.param_automation` on
master effects since then (the per-track and master emit paths share
`EffectSpec::to_call`) — but the ⌇ button on the master rack was an
explicit no-op with the comment "the curve framework is keyed by trackId.
No-op until a master-level automation slot lands." This sprint lands
that slot, closing the long-standing UI gap.

## Behaviour

- Open the master FX rack from the mixer master strip's FX button.
- Click ⌇ next to any param. The rack closes and a **Master automation**
  floating panel appears above the status footer, hosting an
  AutomationOverlay scoped to that master FX param.
- The panel acts the same as the per-track automation overlay:
  - click empty space to add a point
  - drag a point to move it (x = beat, y = value, clamped to the param's
    range)
  - right-click a point to delete; right-click empty to add / clear / hide
  - the "auto" cue on the param's slider reflects automation presence
- The curve is **immediately audible** — `EffectSpec.param_automation`
  is already emitted as a Lovelace `line { … }` envelope by sprint
  109's `automation_curve_lace` helper, which the master block's
  `fx.to_call(beats_per_bar)` call uses unchanged.
- The panel's `✕` button closes the panel (clears
  `master_automation_view`); the curve data stays. Re-opening (click ⌇
  again on the same param) brings the panel back.
- `master_automation_view` is persisted in the project file, so a
  re-opened project shows the same panel state.

## Why a floating panel, not a master track row

The natural Ableton model is "master track at the bottom of the
arrangement, with its own automation lane". That would mean reworking
the Arrangement view to render a master row that knows about
`session.master_effects` instead of `Track.effects`, plus all the
folding-related plumbing (the master isn't a Track and doesn't have
clips). A floating panel ships the feature with minimal disruption.

The panel sits above the status footer at `bottom-8`, centred
horizontally, sized to the song span (capped 360..800px). Same
`AutomationOverlay` component as the track lanes — no parallel
implementation.

## Implementation

`daw/src-tauri/src/session.rs`:
- `Session.master_automation_view: Option<String>` with
  `#[serde(default)]` for forward-compat. Doc comments link it to
  `Track.automation_view`.
- Perl-anchored update added `master_automation_view: None,` after every
  `loop_region: None,` literal across `session.rs` / `midi.rs` /
  `project.rs` / `lace_import.rs` (14 literals total — the same
  recurring annoyance noted in the memory).

`daw/src/types.ts`:
- `Session.master_automation_view?: string` mirrors the Rust side.

`daw/src/App.tsx`:
- `handleAutomateMasterParam(effectIdx, paramIdx)` — seeds a flat
  2-point curve at the param's current value (unless one already exists)
  and sets `master_automation_view = "fx:i:j"`. Mirrors the per-track
  `handleAutomateParam`, but writes into `master_effects` and the
  session-level view field instead of a track.
- `handleSetMasterCurve(points)` — onChange for the panel; writes
  through to `master_effects[i].param_automation[j]`.
- `handleCloseMasterAutomation()` — clears the view field.
- Master rack's `onAutomateParam` (previously the documented no-op) now
  calls `handleAutomateMasterParam`.
- New floating panel rendered above the status footer when
  `master_automation_view` is set. Uses `AutomationOverlay` directly,
  resolves the effect / param via the same regex `^fx:(\d+):(\d+)$`
  the per-track resolver uses.

Backend tests: 106 passed (no test changes — the schema field is
optional and emit-ignored).

## Not done / follow-ups

- The Arrangement view doesn't yet have a master row. The floating panel
  is the right MVP, but a true master lane (showing the curve over the
  full song timeline alongside the tracks) is the canonical Ableton
  surface. Worth a separate sprint to model.
- No "show / hide master automation" toggle in the EffectRack besides
  the per-param ⌇ button. A header button could list all master FX
  curves the way the track-header automation submenu does for tracks.
- The panel uses a fixed pixel-per-beat that's derived from the panel
  width, not the arrangement zoom. That keeps the panel readable
  regardless of arrangement zoom, but means the master curve's visual
  timeline doesn't align with the arrangement's timeline. A future
  sprint can sync the two.
