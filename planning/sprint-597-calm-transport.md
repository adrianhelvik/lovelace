# Sprint 597 — Calm the transport

## The pain

The transport treated every capability as a continuously visible control. At 1280 px it became a horizontal document: master volume and pan landed beyond the viewport at roughly x=1350 and x=1520, while play state, timing, loop editing, automation, navigation, groove, and output controls all competed at one level.

That is costly in a DAW because the transport is global working memory. A composer should be able to glance at it and answer “where am I, will it loop, what tempo is this, is capture armed, and is sound leaving the master?” without scanning configuration widgets or scrolling sideways.

## Decision

Give the persistent bar to the controls and state used during the listen–judge–change loop:

`Play / Pause / Record → Loop → Metronome → Markers → position → BPM / signature → master state`

Move adjustment actions—not capabilities—behind two stable, named popovers:

- **Options:** loop construction, tempo nudging/tap, metronome level, swing, follow-playhead, and automation write.
- **Master:** output volume, pan, and mute. The mixer remains the persistent surface for continuous balancing.

Active exceptional states remain legible without opening a panel. Automation write marks Options in red and pulses while recording movement; disabled follow adds an attention dot; master automation is spelled out as `auto`; master mute turns the compact master control red. At widths below 1024 px, the bar intentionally wraps instead of allowing controls to collide.

This applies progressive disclosure to reduce choice competition while respecting Tesler’s law: every former action still has a GUI route. It also preserves recognizable text labels instead of replacing the problem with an icon puzzle.

## Changes

- Removed horizontal scrolling from the normal desktop transport.
- Kept play, pause, record, loop, metronome, markers, position, BPM, signature, output meter, master summary, and transport state directly visible.
- Grouped eight loop-region operations and timing/playback configuration in a labeled Options panel.
- Grouped master volume, pan, and mute in a labeled Master panel with live values in its trigger.
- Preserved direct click-to-edit, wheel, and context-menu tempo gestures.
- Added outside-click and Escape dismissal plus `aria-expanded`, pressed-state, named-slider, and heading semantics.
- Extracted the secondary control groups from `TransportBar.tsx`; the global component dropped from roughly 950 to 693 lines and no longer owns their interaction state or musical transformations.
- Added an intentional two-row fallback below the supported 1024 px desktop width.

## Evidence

- `pnpm test` — 24 files / 344 tests passed. The new interaction scenarios drive the actual secondary panels and prove loop creation/resizing, metronome level, follow, automation write, master volume, master pan reset, mute, and Escape dismissal remain reachable.
- `pnpm build` — production frontend build passed; the existing Tauri dynamic-import and >500 kB bundle warnings remain.
- Live 1280×800 browser geometry — transport `clientWidth` and `scrollWidth` are both 1280; no visible transport button extends beyond the viewport. Primary controls occupy x=12–550, position/tempo x=575–818, and the compact master control x=1067–1192.
- Live 1024×768 browser geometry — `clientWidth` and `scrollWidth` are both 1024 and no direct button is out of view.
- Options panel geometry at 1280×800 — x=460–800, y=102–422, with no viewport clipping.
- Master panel geometry at 1024×768 — x=648–936, y=104–272, with no viewport clipping.

## Honest remainder

- The project header still exposes all project and view operations at equal priority.
- Markers are a direct global control even in projects without markers; their creation and navigation model should be reviewed with the future contextual inspector.
- Record-input configuration remains a right-click route. A novice recording benchmark must determine whether device/count-in setup needs a visible preflight surface.
- The 1024 px evidence covers the idle transport. Recording adds input activity, metering, and monitoring controls; that dynamic state needs a dedicated live-recording layout check.
- The broader high-frequency issue is now inside track rows: tiny repeated controls and selection-local actions remain the strongest measured friction.
