# Lovelace DAW — Sprint 317: Drum view in the piano roll

Adds a per-track *drum view* that retargets the piano roll for beat-making —
the closest first step toward FL Studio / Ableton drum-rack parity without
inventing a separate editor or a separate track type.

## Behaviour

- Each track carries a persisted `drum_view: bool` flag (defaults to false,
  forward-compatible with older `.lvld` files via `#[serde(default)]`).
- The piano roll header has a new "Drum" chip-button next to the existing
  "Step" button. Clicking it flips `track.drum_view` (an undo-able edit
  via `history.beginTransaction`).
- When the flag is on:
  - The piano keys render GM percussion labels on the kit pitches
    (Kick=C2, Snare=D2, Clap=D♯2, ClHat=F♯2, PdHat=G♯2, LoTom=A2,
    OpHat=A♯2, MidTom=B2, Crash=C♯3, HiTom=D3, Ride=D♯3). The kit rows
    get an accent tint; non-kit rows stay labelled with their note names
    but tinted dim.
  - The grid dims every non-kit row (a strong overlay) so the kit lanes
    "pop". The scale tinting steps aside while drum view is on.
  - "Step" mode auto-enables on the toggle's rising edge (drum-grid UX —
    click a cell to add a fixed-length note, click a note to remove it).
    The user can still turn step off without drum view chasing them.
  - The grid auto-scrolls to centre on the kick / snare row (MIDI 38).
- The flag is a pure UI hint — the emitter, the MIDI export, and Lovelace's
  audible output are unchanged. A note at MIDI pitch 36 plays the same
  whether or not drum view is on; only what the user sees changes.

## Why view-only, not a new track type

A drum track in Ableton / FL is a different *editor* and *instrument layout*,
not a different stream of notes. Keeping the underlying model uniform (MIDI
pitches in `Note { pitch, start_beats, length_beats, velocity }`) means:

- `.lace` emit stays one path. A track with `drum_view: true` becomes the
  same `synth s_n = … plays { … }` as any other track. Sound designers can
  open the `.lace`, write more rules, save back to the DAW with no schema
  surprise.
- Track-type *promotion* is a one-click switch (or a single field flip in
  the project file). No data migration.
- Existing features compose: a drum track still has volume / pan automation
  / fades / fx-rack / transpose / mute-solo / lock. Nothing has to be
  re-implemented for the "drum track type".

The kit mapping is a *rendering* convention, not a constraint on the notes:
nothing stops a user from placing notes outside the kit lanes (they show as
dimmed but live note blocks on the named-note rows).

## Implementation

- `daw/src-tauri/src/session.rs`: `Track.drum_view: bool` (`#[serde(default)]`).
  The emitter is unchanged — verified by `drum_view_does_not_affect_emit`
  (toggling the flag must not change a byte of the emitted `.lace`).
- `daw/src-tauri/src/project.rs`: `track_drum_view_round_trips_and_defaults_false`
  covers both (a) the setter persists and reloads, and (b) a project file
  predating the field deserializes with `drum_view: false`.
- `daw/src-tauri/src/{midi,lace_import,project}.rs` and `session.rs`'s test
  factories: every `Track {…}` literal pinned with `drum_view: false`. (Two
  Python sweeps via `python3 -c "import re; …"` were enough — every site
  already passed `icon: None,`.)
- `daw/src/types.ts`: `Track.drum_view?: boolean`.
- `daw/src/components/PianoKeys.tsx`: optional `labelOverride?: Record<number,
  string>` prop. When a pitch has an override, the row renders the override
  text instead of the note name and tints accent (highlighted variant lifts
  the tint).
- `daw/src/components/PianoRoll.tsx`:
  - `DRUM_LANES` and `DRUM_FOCUS_PITCH` constants (the GM kit mapping +
    the row to centre on).
  - New props: `drumView?: boolean`, `onChangeDrumView?: (next) => void`.
  - The "Drum" header chip-button (`<Show when={onChangeDrumView}>`).
  - Two `createEffect`s tracking `props.drumView`: one auto-enables step
    mode on the rising edge, the other auto-scrolls to `DRUM_FOCUS_PITCH`.
  - `onMount` now centres on the kit instead of the note centroid when
    drum view starts on.
  - Grid striping logic gained `isDrumLane` / `isDrumNonLane` classes so
    the kit pops and everything else recedes.
- `daw/src/App.tsx`: threads `drumView` from `track.drum_view` and a
  transactional `onChangeDrumView` setter into the `PianoRoll` element.
  Uses `history.beginTransaction()` so the flip is a discrete undo step.

## Not done / follow-ups

- **No track-header surface.** The flag is only flippable from the piano
  roll. A context-menu entry on the track header ("Mark as drum track")
  would aid discovery; it's a small follow-up sprint.
- **No customisable kit mapping.** The GM kit is hard-coded. A real drum
  rack lets you assign any pitch to any lane, name lanes freely, and
  re-order rows. The current implementation is a labelling layer over the
  full chromatic grid — it doesn't constrain interaction.
- **No drum-rack sample multi-out.** Each drum lane plays through the
  track's single instrument expression. Per-lane samples (the
  Ableton-style sample player) would need a new instrument shape — not in
  this sprint.
- **No "promote to drum view on sample-instrument tracks" UX.** Sprints
  309-316 added sample-instrument tracks; auto-suggesting drum view for
  these would be a smart polish but is its own follow-up.

## Visual verification gap

The Tauri-less Vite dev server can't open the piano roll — the DAW's
`__TAURI_INTERNALS__` calls fail in a raw browser, which trips a downstream
TDZ error that bricks the `Show when={editingClipInfo()}` mount. The bug
predates this sprint (verified on the clean baseline). Visual verification
of the drum view's actual rendering is gated on running the Tauri desktop
app (which I can't reach from this session). The code is in the bundle
(`curl http://localhost:5189/src/components/PianoRoll.tsx | grep
DRUM_LANES` confirms), TypeScript is clean, the Rust round-trip /
emit-stability tests pass — but the rendered DOM hasn't been eyeballed.
