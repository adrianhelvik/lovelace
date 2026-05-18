# Lovelace DAW — Sprint 351: Effect picker search box

The Effect Rack's "Add effect" picker showed the full curated catalog
of 28 effects every time. Adding a known effect (e.g. "reverb") meant
scrolling past unrelated entries. This sprint adds a search input in
the picker header that filters by `kind` / `label` / `description`
substrings (case-insensitive), with Enter committing the first match
— so the keyboard-only workflow becomes: open picker → type "rev" →
Enter → reverb added.

Sprint 351 was originally targeted at master volume automation, but
that work surfaced PL-000019 (`|> volume(curve)` is a silent runtime
no-op). Filed the bug; pivoted to this bounded picker sprint while the
runtime fix waits.

## Behaviour

- Right side of the picker header now contains a `Filter…` text input
  that auto-focuses when the picker opens.
- Typing narrows the list to entries whose kind, label, or
  description contains the (lowercased) query as a substring.
- The curated catalog order is preserved among matches.
- Pressing Enter commits the *first* match — same handler as clicking
  the row. Quick keyboard adds (`r`-`e`-`v`-`Enter` → reverb).
- When the query matches nothing, a "No effects match "X"." fallback
  fills the list area instead of an empty body.
- Opening / closing the picker resets the query (a `createEffect`
  tied to `picking()`), so a fresh open always starts from the full
  catalog rather than an old leftover.

## Implementation

`daw/src/components/EffectRack.tsx`:
- New `pickerQuery` signal + `filteredCatalog()` derived getter.
  Substring matches against `kind` / `label` / `description`.
- `createEffect(picking())` resets the query on every picker
  open/close transition.
- Picker header reflowed to put the input on the right (`ml-auto`);
  the existing "Add an effect" / "Replace slot N with…" label stays
  on the left.
- `<For each={EFFECT_CATALOG}>` swapped for `<For
  each={filteredCatalog()} fallback={…}>`.
- Enter on the input fires `addEffect(filteredCatalog()[0].kind)`
  when there's at least one match.

No backend / schema changes. ~30 LOC.

## Not done / follow-ups

- The first match doesn't get a visual "(Enter to pick)" cue — it
  just gets picked when you press Enter. Could highlight the first
  row.
- The search doesn't fuzzy-match (`rvb` would miss "reverb"). For
  28 items strict substring is fine; if the catalog grows past ~50,
  fuzzy ranking might pay off.
- Arrow keys (↑/↓) on the input could navigate the filtered list;
  current behaviour is Enter-only.
