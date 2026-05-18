# Lovelace DAW — Sprint 340: Automation count badge in the Effect Rack header

The Effect Rack title bar showed just "Effect Rack · <trackname>". A
rack that had automation curves on multiple params gave no at-a-glance
indication of that — you had to scroll through the params looking for
the dimmed sliders and the `auto` cue. This sprint adds a tiny header
badge summarising the count.

## Behaviour

- When the rack has any effect param whose `param_automation` has ≥2
  breakpoints, a small `⌇ N` chip appears next to the title.
- `N` is the total count across every effect in the chain.
- The badge uses the accent tint and is title-tipped:
  `"N params automated across this rack"`.
- Track racks AND the master rack both use this — same component, same
  badge logic. So the master rack from sprint 336 also gets the count
  surface, closing the loop on the master-automation feature.

## Implementation

`daw/src/components/EffectRack.tsx`:

- After the existing `<h2>` title, a `Show when={total() > 0}` block
  renders the badge. `total()` reduces `props.effects` summing
  `Object.values(fx.param_automation ?? {}).filter(pts => pts.length >=
  2).length`.

No backend / schema changes. Three lines of state, eight lines of
JSX, no new props or types.

## Not done / follow-ups

- The badge isn't clickable. Could fan out into a popover listing every
  automated `effect.param` with a click-to-show button — useful when a
  rack has many curves and the user wants to jump straight to one.
  That's a more substantial UX sprint.
- No counterpart on the track header (the track-header automation
  submenu already lists automated params individually). Could add a
  similar inline count next to the existing `fx·N` badge.
