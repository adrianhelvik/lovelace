# Lovelace DAW — Sprint 354: Effect picker favorites

The Effect Rack's "Add effect" picker treated every effect equally —
the curated catalog order was the only ranking signal. In practice a
user reaches for 3-4 effects 80% of the time (a reverb, an EQ, a
compressor, a delay) and scrolls past the rest. This sprint adds a
favorite-star on each picker row that pins starred kinds to the top
of the picker when no filter is active.

## Behaviour

- Each row in the effect picker now has a `☆` button on its left edge
  (filled `★` when starred). Click toggles favorite state for that
  effect kind. Stop-propagation so the star click doesn't also
  commit the add.
- Favorites persist to localStorage under
  `lovelace-daw:fx-favorites:v1` — same key namespace pattern as
  instrument-preset favorites.
- With no filter active, favorites float to the top of the picker
  (keeping curated order among themselves, and among non-favorites).
  With a filter active, the catalog order is strict so the user can
  read positionally — favorites don't reshuffle the filter results.

## Implementation

`daw/src/effects.ts`:
- New `FX_FAVORITES_KEY` + `loadFxFavorites` / `saveFxFavorites` /
  `toggleFxFavorite` helpers. Same shape as
  `loadFavorites` / `toggleFavorite` for instrument presets in
  `presets.ts`.

`daw/src/components/EffectRack.tsx`:
- New `fxFavorites` signal seeded from `loadFxFavorites()`. The
  setter writes through `toggleFxFavorite` (which persists).
- `filteredCatalog()` extended: empty query → split catalog into
  `favs first, then the rest`. Filtered query → unchanged.
- Each row now grows a left-aligned star span with `stopPropagation`
  on click so favoriting doesn't also trigger the row's add.

No backend / schema changes. ~50 LOC.

## Not done / follow-ups

- Favorites are global, not per-project. A project-local favorite
  list (e.g. "this project uses these three reverbs") would need a
  schema field.
- The star button doesn't track keyboard focus — only mouse-click
  toggles. A keyboard shortcut (e.g. F when a row is highlighted)
  would round out keyboard-only workflow.
- The "Recent" follow-up (most-recently-added effects pinned to top
  even unstarred) is still open — could land alongside favorites
  as a separate localStorage list.
