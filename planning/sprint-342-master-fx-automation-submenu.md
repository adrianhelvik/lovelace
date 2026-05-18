# Lovelace DAW — Sprint 342: Master FX automation submenu

Sprint 336 added master FX param automation behind a floating panel. To
*reach* a specific master curve, you had to: open the master rack →
scroll to the right effect → click ⌇ next to the right param. With a
busy master chain (limiter + EQ + saturator + compressor, each
automating one or two params) that's a chain of clicks just to surface
the curve you already drew.

Sprint 340 added the `⌇ N` density badge inside the rack, sprint 341
extended that hint to the external `FX · N` button. This sprint closes
the loop: right-click the master FX button to *jump* to any individual
master curve.

## Behaviour

- Right-click the mixer master strip's `FX · N ⌇M` button.
- The context menu lists one entry per automated master FX param,
  shaped `Show {Effect Label} · {param name} automation` (or `Hide …`
  if that curve is already on screen). Click toggles
  `master_automation_view` between the key and `undefined`.
- A separator + `Open master rack…` entry lives at the bottom so the
  right-click also works as the long-form path to the rack.
- When the master chain has no automated params, the menu just shows
  `Open master rack (empty)…` — the gesture is never a dead-end.
- The title hint on the FX button now mentions "right-click to jump to
  a curve" when automation is present.

Mirrors the per-track header's automation submenu (the one that lets
you re-surface a track-FX param curve without opening the track's
rack).

## Implementation

`daw/src/components/Mixer.tsx`:
- New props: `masterEffects: EffectSpec[]`, `masterAutomationView: string |
  undefined`, `onSetMasterAutomationView: (key) => void`.
- New `onContextMenu` on the FX button. Walks `masterEffects`,
  enumerates the automated param indices (≥2 breakpoint curves only),
  builds menu items by looking up `effectDef(fx.kind)` for the label
  and param name. Trailing `Open master rack…` fallback.

`daw/src/App.tsx`:
- Passes the three new props at the existing Mixer call site. The
  `onSetMasterAutomationView` setter writes through to
  `session.master_automation_view`, which the floating panel already
  reads.

No backend / schema changes. The master_automation_view session field
already exists from sprint 336.

## Not done / follow-ups

- The same kind of submenu would help on the per-track `fx·N` badge —
  the track's context menu has the equivalent entries but they live
  under the *track* context menu, not the fx button itself. Could be a
  consistency polish.
- The submenu doesn't yet offer a "clear all master curves" entry —
  bulk-removing automation is a more destructive action that probably
  belongs inside the rack.
- The menu items don't show a glyph for "currently visible" — they
  encode the state as Show/Hide in the label. Could grow a checkmark
  prefix when `selected = (key === masterAutomationView)` to read
  faster at a glance.
