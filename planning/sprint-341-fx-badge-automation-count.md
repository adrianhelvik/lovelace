# Lovelace DAW — Sprint 341: Automation count on external fx badges

Sprint 340 added an `⌇ N` automation-density chip *inside* the Effect Rack
header. But from the arrangement and mixer (the views you spend most of
your time in), the only FX surface was the `fx·N` / `FX · N` chip, which
counted slots but said nothing about how much automation lived inside.
You had to open the rack to find out.

This sprint extends the same `⌇ N` cue to the two external chips so the
automation density is legible at a glance.

## Behaviour

- **Track header `fx·N` chip** (`daw/src/components/TrackHeader.tsx`):
  when the track's FX chain contains *any* effect param with an
  automation curve (≥2 breakpoints), the chip renders `fx·N ⌇M` where
  `M` is the total automated-param count. `M` uses the accent tint so
  it pops next to the slot count without changing the chip's footprint.
- **Mixer master `FX · N` button** (`daw/src/components/Mixer.tsx`):
  same treatment on the master strip — when master FX have automated
  params, the button shows `FX · N ⌇M`.
- Both chips' `title` tooltips also append "— M params automated", so
  hovering tells you the rest of the story.

The badge inside the rack (sprint 340) is unchanged. The three surfaces
now agree: open the rack, look at the track header, look at the master
strip — same `⌇` glyph, same accent colour, same count semantics
(automated params in the chain).

## Implementation

- `TrackHeader.tsx`: new `fxAutomationCount()` derived signal that
  reduces `track.effects` summing each effect's `Object.values(param_automation)
  .filter(pts ⇒ pts.length ≥ 2).length`. Mirrors the count logic that
  sprint 340 placed in `EffectRack.tsx`. The chip's `<Show>` block
  renders `⌇M` when the count > 0; the title gets a corresponding
  suffix.
- `Mixer.tsx`: new `masterFxAutomationCount: number` prop on the strip
  (the Mixer doesn't carry the full `master_effects` array, only the
  scalar counts). The master FX button shows `⌇M` and an updated
  title when the count > 0.
- `App.tsx`: passes the new prop, computed inline with the same reducer
  shape used elsewhere.

No backend / schema changes. Three derived counts, two small JSX
additions, one prop. ~30 LOC across three files.

## Not done / follow-ups

- The chip is still not clickable — clicking it opens the whole rack,
  not the specific automated param. A "fan-out popover listing every
  automated param with a jump-to button" is a more substantial UX
  sprint and stays open.
- No equivalent indicator yet for *track-level* automation (volume / pan /
  delay curves). The header already shows `Vᵃ` / `Pᵃ` letters per
  slider, so there's redundant signal there — but a single roll-up
  badge near the track name would be even faster to scan.
