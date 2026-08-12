# Sprint 598 — Make track actions reachable

## The pain

Every expanded track repeated four 16×16 px hover-only buttons for move, duplicate, and remove beside 14–20 px collapse, browse, mute, and solo controls. The most dangerous action sat one tiny pointer movement from ordinary organization. A user who found the safer right-click menu met a second failure: the real 60-action track menu rendered 1,342 px tall in an 800 px viewport with no scroll path to its final actions.

The documented Alt-click Solo gesture was also dropped by the Arrangement wrapper, so it behaved like ordinary solo from track headers even though the same gesture worked in the mixer.

## Decision

Keep recurrent musical state directly manipulable and consolidate administrative actions:

- Mute and Solo remain direct 28×28 px stateful controls.
- Collapse, instrument browse, FX, and a stable named **track actions** button use 24 px targets.
- Volume and pan keep their direct horizontal gestures with 20 px-high hit boxes.
- Move, duplicate, group, configuration, and remove live in the same menu reachable by either the visible `⋯` button or right-click.
- Track transpose moves from two 16×12 px steppers to a labeled menu button strip; a non-zero value remains visible beside the track name.

The consolidation is deliberately an interim information architecture, not a claim that a 60-action flat menu is ideal. The next contextual-inspector slice should absorb selection-local, high-frequency actions and leave this menu for occasional commands.

## Changes

- Replaced four hover-only action glyphs with one persistent `⋯` target backed by the existing complete track action model.
- Increased the hit areas of the remaining direct track controls without widening the 200 px header.
- Hid detail rows automatically when a manually resized track becomes too short to contain them; the named row and M/S controls remain.
- Added selection-aware track-transpose presets to the action menu and made transpose fan out to a selected track set in one history transaction.
- Made every context menu viewport-clamped and vertically scrollable.
- Added first-item focus and Arrow Up/Down, Home, End, and Escape keyboard behavior to context menus.
- Increased global context-menu action, quick-adjustment, and swatch targets.
- Restored Alt-click exclusive solo through the Arrangement boundary.
- Extracted the track M/S responsibility into `TrackAudibilityButtons.tsx` and removed obsolete hover-group styling.
- Updated shortcut help to describe the visible track-actions route.

## Evidence

- `pnpm test` — 26 files / 346 tests passed. New scenarios prove long-menu scrolling/keyboard focus and propagation of the Alt modifier by the extracted solo control.
- `pnpm build` — production frontend build passed; existing Tauri dynamic-import and >500 kB bundle warnings remain.
- Live 1280×800 row geometry — collapse, actions, and instrument buttons are 24×24 px; M/S are 28×28 px; volume/pan drag targets are 129×20 px; all fit inside the existing 200×100 px header.
- Live long-menu geometry — the 1,342 px track menu is clamped to y=4–796 with `overflow-y: auto`, all 60 actions remain present, and opening focuses “Browse instruments…”. Pressing End focuses and scrolls to “Remove track”.
- Live two-track behavior — Alt-click Solo on track one sets only track one; Alt-click Solo on track two clears the first and exclusively solos the second.

## Honest remainder

- The track menu is reachable but still has too many peer choices. A contextual inspector/action strip should lift the common actions for the current selection and allow the menu to become shorter.
- Name and instrument editing still use compact inline text targets. Their edit/read states need a keyboard and focus audit.
- M/S meet the 24 px minimum-target principle but not a roomy touch target; Lovelace is still optimized for precise desktop input.
- Group headers and mixer strips have their own compact controls and need the same measurement, rather than assuming this fix covers them.
- Continuous volume/pan controls remain duplicated between arrangement and mixer. The inspector design should decide which surface owns precision versus glanceable state.
