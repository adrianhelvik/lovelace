# Lovelace DAW — Sprint 362: Master volume automation

Sprint 351 attempted this and surfaced PL-000019 (`|> volume(curve)`
silent runtime no-op). Sprint 361 fixed that runtime bug. This sprint
finally lands master volume automation end-to-end: schema, emit, UI,
test.

## Behaviour

- Click the new `⌇` button next to the master volume readout on the
  mixer's master strip. If no master volume curve exists, a flat
  2-point curve is seeded at the current static `master_volume`; the
  floating master-automation panel opens scoped to volume.
- The panel reuses the existing `AutomationOverlay` component
  (same as sprint 336's master FX param panel and the per-track
  lane overlays). Range: [0, 1.5] (matches the master volume
  slider). Drag to add points, drag to move, right-click to delete.
- The master volume fader on the strip dims to `opacity-40` while
  automated; the readout flips to `auto` (accent-tinted).
- Emit: the curve is appended as an extra `|> volume(line { … })` on
  every track's transforms, composing multiplicatively with each
  track's own volume transform. The static `master_volume` is
  *not* applied while the curve is present.
- Audio: PL-000019's fix evaluates the curve at every note onset,
  so the volume curve attenuates audibly.

## Implementation

`daw/src-tauri/src/session.rs`:
- New `Session.master_automation: HashMap<String, Vec<AutoPoint>>`
  with `#[serde(default)]`. Today only `"volume"` is read; the map
  shape leaves room for future master params.
- Emit: `master_volume_curve =
  self.master_automation.get("volume").filter(|pts| pts.len() >=
  2)`. When present, the per-track `vol_scale` drops the static
  `master_volume` factor (set to 1.0) and an extra
  `master_volume_transform = " |> volume(line { … })"` is appended
  to each track's line.
- New test `master_volume_automation_attenuates_the_bounce`:
  inserts a flat 0.25 curve, renders, asserts peak ≈ 0.25× of dry.
- Sibling `master_automation: HashMap::new()` after every
  `master_muted: false,` across the four session-construction sites.

`daw/src/types.ts`:
- `Session.master_automation?: Record<string, AutoPoint[]>` mirroring
  the Rust side.

`daw/src/App.tsx`:
- `handleAutomateMasterVolume`: seeds a flat 2-point curve at the
  current static value (when no curve exists) and sets
  `master_automation_view = "volume"`.
- `handleSetMasterVolumeCurve`: updates
  `master_automation.volume` from the AutomationOverlay's onChange.
- Floating panel reused; the `<Show>` branches on
  `master_automation_view`: `"volume"` → master-volume curve panel,
  `"fx:i:j"` → existing master-FX-param path.

`daw/src/components/Mixer.tsx`:
- Two new props: `masterVolumeAutomated`, `onAutomateMasterVolume`.
- Master strip's volume readout now has a sibling `⌇` button;
  fader + readout dim and tint when automated.

Backend tests: 111 passed (one new). DAW typecheck + build clean.

## Not done / follow-ups

- The master volume curve's UI panel uses the same shape as the
  master FX curve panel. The two panels show one at a time (mutex
  via `master_automation_view`'s single-slot state). Could grow
  a list-style overlay if a user has both running.
- No keyboard shortcut to toggle the master volume automation
  panel.
- Per-track volume automation may still suffer the same audio-
  rate sampling limit (PL-000019 fixed the per-onset path; held
  notes don't hear curve changes within their sustain). Sprint
  361 noted this as a follow-up.
- Master volume curve doesn't carry the new `⌇N` density chip the
  rack-internal cluster surfaces — could surface it inline next to
  the master automation panel header for consistency.
