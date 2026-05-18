# Lovelace DAW — Sprint 323: Quick-pick icons for the track header

Track icons (the optional emoji that sits next to the track number in the
header) were set via `window.prompt` only — a two-step process for a
single emoji. Bitwig has a 24-icon channel-icon picker; FL Studio has a
big icon library; Ableton uses colours-only. We mirror Bitwig's
quick-pick approach with a curated row in the existing track context
menu, plus a prompt fallback for off-list characters.

## Behaviour

- Track context menu shows a new **Icon** button strip with 12
  music-production icons: `🎹 🎸 🪕 🎻 🎺 🎷 🥁 🎵 🎤 🔊 🎶 🎛`. Plus
  an **Aa** button at the end that opens the existing prompt for custom
  text (any 1–2 characters; emoji or letters).
- Clicking an icon that **isn't** the current one sets it. Clicking the
  icon that **is** currently set clears it (toggle, no extra "Clear"
  entry needed).
- The row's right-aligned hint shows the current icon so the menu still
  reports state when the strip is wide enough to scroll past the active
  one.
- Multi-track selection hides the row (icons are single-track only —
  applying the same icon to N tracks is the wrong default; if a producer
  really wants that, the prompt is still reachable via single-track).

## Why a quick-pick strip

The prompt was tedious for the 90% case ("just put a drum emoji on this
track"). Icon selection is one of those operations where a 12-cell
swatch grid is *strictly* better than a text input — same keystrokes,
no copy-paste of emoji, immediate visual feedback. The Aa fallback
keeps the long tail (custom letters like "Bs", "Ld", uncommon emoji)
working unchanged.

## Implementation

`daw/src/components/TrackHeader.tsx`:

- New `ICON_QUICK_PICKS` const at module top with the 12 curated emoji.
- Replaced the old `menuItem("Icon… (change)", … window.prompt)` with a
  `menuButtons("Icon", […pick rows, Aa custom])` row.
- Each pick row's `onSelect` toggles the icon: if it's already set to
  that emoji, clear it (call `onChangeIcon(undefined)`); else set it.
- `menuButtons` added to the `contextMenu` imports list.

No backend, schema, or types changes — `Track.icon` already exists. The
context-menu primitives already handle the button-strip layout (sprint
129's transpose row uses the same primitive).

## Not done / follow-ups

- No "favourites" / "last used" tracking. Easy add later if the curated
  set proves wrong.
- The Aa button still routes through `window.prompt`. A small inline
  text field would be nicer but the prompt is universal and works the
  first time without keyboard-focus plumbing.
- No multi-track variant. Could be added with a "Set icon for N tracks"
  prompt, but the multi-select use case feels rare — icons are usually
  meaningful per-track.
- Icon order in the strip is genre-loose (keys → strings → brass →
  drum-and-vocal → utility). Empirically reflects how many sessions tend
  to be laid out; no data on whether reordering would help.
