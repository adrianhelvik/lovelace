# Lovelace DAW — Sprint 25: Keyboard shortcuts overlay

`?` (or the `?` button in the header) opens a modal listing all keyboard
shortcuts, grouped Transport / Project / Arrangement / Piano roll / Tracks.
`Esc` or `?` again closes it. Frontend-only.

## Implementation

- `daw/src/components/ShortcutsOverlay.tsx`: the modal with a static, grouped
  shortcut list.
- `daw/src/components/Header.tsx`: a `?` button (`onShowShortcuts` prop).
- `daw/src/App.tsx`: `showShortcuts` signal, the `?` keydown binding, renders
  the overlay.

## Note

If you add or change a shortcut elsewhere, update the `SECTIONS` list in
`ShortcutsOverlay.tsx` to match.
