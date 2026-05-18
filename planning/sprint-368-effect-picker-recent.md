# Lovelace DAW — Sprint 368: Effect picker "Recently added"

Sprint 354 added ★ favorites to the effect picker. The follow-up note
flagged a "Recent" section as a complement — favorites are sticky
manually-chosen pins, but the workflow-driven cousin is "show me the
last few effects I reached for, no manual pin needed". This sprint
adds that.

## Behaviour

- The picker, when no filter is active, now layers three sections:
  1. ★ favorites (sprint 354)
  2. Recently-added kinds (newest first, capped at 8, deduped vs
     favorites)
  3. The rest of the catalog in curated order.
- Adding an effect (clicking a row, Enter-on-highlight, or replace)
  pushes that kind onto the recent list. The list is persisted to
  localStorage under `lovelace-daw:fx-recent:v1`.
- Filtered queries keep the catalog order strict — the recent
  surface only kicks in when the user is scanning, not when they're
  typing.

## Implementation

`daw/src/effects.ts`:
- `FX_RECENT_KEY` + `loadFxRecent()` + `pushFxRecent(current, kind)`.
  `pushFxRecent` dedups (moves the kind to the front when it
  reappears) and caps at 8.

`daw/src/components/EffectRack.tsx`:
- New `fxRecent` signal seeded from `loadFxRecent()`.
- `filteredCatalog()` builds the three-section layout when the
  query is empty.
- `addEffect()` calls `setFxRecent((cur) => pushFxRecent(cur,
  kind))` after pushing the change through `onChangeChain`.

No backend / schema changes. ~30 LOC.

## Not done / follow-ups

- No visible section header between favorites and recent — the
  sections blend into one list. Could grow tiny "favorites" /
  "recent" / "all" dividers if user testing shows the discoverability
  is poor.
- The recent list doesn't decay over time — an effect added once
  three months ago stays in the list until 8 newer ones push it
  out. Time-windowed recency could be a follow-up.
- "Recently-applied chain presets" doesn't have a parallel surface
  yet; would match the FX preset workflow.
