# Canvas UX experiments — 2026-09-11

Checkpoint: main c9e0c78, clean and pushed before exploration.

Intent: make visible musical objects operative. Reduce navigation and target ambiguity while retaining the depth of the instrument, arrangement, expression, and routing editors. Preserve the established dark, icon-led identity; motion must explain state, not delay an action.

## Affordance audit

| Surface | Keep | Change / remove |
| --- | --- | --- |
| Transport | Immediate play/stop, tempo, recording | Visibility must not silently choose phrase vs song; expose the playback target |
| Song cards | Named arrangement miniatures, free positioning | Miniature must accept lane/time placement and direct audition |
| Phrase cards | Preview, direct edit, shared links | Retain drag grip; avoid multiplying persistent buttons |
| Empty canvas | Open space and pan/zoom | Offer contextual creation at the pointer instead of travel to the shelf |
| Instrument shelf | Global reusable sounds, direct drag | Existing sound assignment must be separate from editing the shared definition |
| Arrangement | Precise grid, trim, looping, local mixing | Let common placement happen without opening it; retain detailed editor |
| Piano roll | Note body editing, semantic zoom, inline expression | Selection should make nearby expressive actions available; audit hidden defaults |
| Sound controls | Deep synthesis and presets | Replace ambiguous lane sound action with explicit phrase/shared-sound scope |
| Mixer / buses | Dedicated detailed routing view | Keep out of the composition path; no removal of depth for visual tidiness |
| Source | Power and direct program access | Preserve guarded conversion; do not imply this UX pass solves language parity |
| Recovery / files | Existing recovery and full-project saves | Keep reliable interruption handling; no destructive experiment on user files |
| Zoom | Useful movement between overview and detail | Do not use zoom to hide essential controls or shrink targets beyond usability |

## Selected experiments

1. Turn song miniatures into small arrangement editors for phrase/instrument drops, with lane/time ghosts, plus direct song audition. Keep drag creation separate from opening and playback.
2. Add a compact pointer-anchored creation strip on deliberate empty-canvas interaction. It chooses an existing instrument or new song, preserves outside-click dismissal, and creates at that exact world position.
3. Make playback targeting explicit and stable across layout toggles; direct object play sets the target, and the transport displays it.
4. Introduce a scoped sound chooser for a phrase or lane: choose a shared sound, edit its definition, or make a private variation. A multi-sound lane must never respond by hiding the arrangement.
5. Implement the strongest bounded note-editor experiment after independent audit, recorded below.

## Verification and rejection criteria

Demo: create an idea where the pointer is, reuse it at a chosen time in a second song without opening that song, hear that song from its card, and change a phrase sound without guessing the scope. Every gesture must be cancellable and undoable where it changes music. Check type/build/tests and actual rendered empty/dense states; test owner-window pointer handling, Escape, outside clicks, and explicit target IDs.

Reject hover-triggered playback, magical cross-object edits, giant radial command menus, decorative animation, and mandatory modal tutorials. Keep experiments only if their action and target remain understandable at normal working zoom. User authorized exploratory iteration, regular commits, and agents; no branch changes or PRs.

Piano-roll choice: retain zoomed in-note expressions; make affected-note scope explicit and preserve a multi-selection when inspecting one of its members. Gesture drops retain their precise drop-specific scope. Rejected a replacement bottom dock because it would undo the strongest established interaction without evidence of benefit.

## Outcome

Implemented all five bounded experiments. The first creation palette failed visual review: identical waveform icons required tooltip hunting. Replaced it with compact named choices for every instrument. Retained icons for recognizable actions and names where identity matters.

The note gesture dock exposes All N / N selected before application and removes note-local controls when there are no notes. Shared sound controls show the definition name and usage count, with an explicit private-variation action. Song drops ignore group rows and reject locked lanes.

Integration review also corrected stale audition requests after song navigation, playback target updates before navigation success, and newly created phrase selection being cleared before its ID existed in the document.

Verified in the rendered app at a narrow 779px viewport: named pointer palette including the seventh instrument, creation opening Phrase 13 with phrase playback selected, empty-roll controls, shared sound reassignment, populated roll target count, and a phrase dropped into the first lane at a nonzero song position without opening the song first. Native audio was not auditioned through the browser because its Tauri bridge is unavailable there. The running native development app receives the frontend update.

Validation: 626 frontend tests across 69 files, TypeScript typecheck, production build, and diff whitespace checks pass. Existing bundle-size warning remains. No Rust changes in this experiment.

Next opportunities need separate evidence: overlapping card layout, larger-project navigation, and reducing the application bundle. Keep the stable musical-document architecture; do not conflate these UX experiments with language/storage parity work.

## Follow-up: sound before destination — 2026-09-12

Removed the assumption that auditioning an instrument needs an existing track.
The browser's null instrument destination is now New melody: click or use the
keyboard to preview a scratch voice; explicitly accept to create a global sound
and phrase and open it. Scratch preview uses its own session with no song
routing, mute/solo, or shared state. Existing target-track audition is retained;
effects and patterns still require their existing explicit destinations.

Browser verification: Soft Pad could be selected without a track, Create melody
opened Phrase 14, and no placement was required. Actual audio is unavailable in
the browser's non-Tauri environment. 637 frontend tests, typecheck and production
build pass, including scratch isolation and preview/accept/cancel boundaries.

## Whole-session continuity — 2026-09-12

Added a canvas finder for phrase/song names and assigned instrument names.
Arrow keys preview a readable framing; Enter focuses the card without opening
or playing it; Escape restores the view. A one-step back control and selected
idea focus preserve orientation. Search does not hide or rearrange the canvas.

Placement counts now open a project-wide usage list with song, lane and bar.
Selecting a use opens that exact arrangement placement. Temporarily revealing
a collapsed/filtered lane is navigation state, not a musical document edit.
The usage panel explicitly separates shared notes from shared sound, and offers
an independent melody copy. Variations deep-copy expression content, retain the
shared instrument, and find available space around existing phrase/song cards.

Verified in a fresh rendered app: searched Phrase 3, inspected its two uses,
jumped to Copper Sunrise/Sub/bar 5, returned, and created/opened its independent
variation. First browser session had a stale Vite module graph from parallel
file creation; fresh loading verified the actual integrated build. 648 frontend
tests pass, including 100-idea navigation without edits/playback, nested variation
independence, repeated nonoverlapping placement, cross-song callbacks, and
collapsed-folder navigation without saved-state changes. Typecheck/build pass.
Browser cannot audition native audio; no audio-engine behavior changed here.

## Spring-loaded melody placement

Holding a dragged phrase over a song for 550 ms opens that song while retaining
its pointer gesture. A thin progress indicator communicates the hold; crossing
a song briefly does not open it. The source becomes hit-transparent during the
drag, and a compact title follows the cursor. Leaving, cancelling, or releasing
clears pending activation. Native drag fallback tracks movement across the
owning document, including after leaving the canvas.

The arrangement previews the snapped bar, lane, and phrase duration before the
drop. Locked lanes show a blocked preview. All unused arrangement space accepts
new-track placement, rather than only one invisible row below existing tracks.
No phrase is placed by hover itself.

Verification: 651 frontend tests, typecheck, and production build pass. Added
stationary dwell, leave-before-threshold, cancellation, native fallback, and
continued drag/drop tests. Visually inspected the expanded song layout in the
browser. Physical held dragging in the native app was not verified this pass.

## Explicit placement and sweep erasing

Empty-lane clicks no longer stamp a selected melody or create empty clips. The
idle placement ghost is removed with that implicit mode; actual asset drops and
explicit creation commands remain available.

Right-button dragging across arrangement placements erases them visually during
the sweep and commits their removal once on release. Stationary right-clicks
retain contextual menus. Segment hit testing catches clips crossed between
pointer events. Track/clip locks are respected, automation editing is excluded,
and Escape, lost focus, pointer cancellation, or unmount restores the staged
placements. Source phrases remain in the project. The existing removal action
handles editor/selection cleanup and supplies one undo boundary for the sweep.

## Coherence implementation plan — 2026-09-12

Pain: shared project ideas and legacy track-owned editing coexist, leaving
navigation, action scope, and creation destinations inconsistent.

Acceptance workflow: find an idea at overview scale; see its song/instrument
relationships; enter a song with a coherent return path; drag an idea into an
intentional placement; distinguish shared-note and shared-sound editing; hear
the named target; cancel an operation without edits; return to the same view.

Pass A, orientation (audit 1,2,3,7,12): focus a song rather than impose a half-height
split, retain an intentional adjustable browse split and spring-loaded dragging;
readable semantic overview; visible playback target; predictable dismissal and
view restoration. Navigation/layout state must not mutate musical documents.

Pass B, scope (audit 4,5,6,10,11): reveal selected idea relationships without
persistent connection clutter; expose shared melody and sound as separate
scopes; present lanes as mixing containers; keep selected actions readable and
reachable across zoom levels. Preserve linked editing, independent variations,
shared instruments and locked-placement protection.

Pass C, creation and choices (audit 8,9): unify contextual canvas creation,
make file drops destination-aware, replace ambiguous Cancel branches with named
choices and real cancellation. Keep musical file data/project state unchanged
until an explicit accepting action or actual drop.

Sol agents own bounded component work. App integration has a single owner.
After each pass: inspect diffs and interaction tests, run typecheck/build, render
the actual interface, then record a refinement or acceptance decision. If props
or handlers multiply without clear ownership, extract the decision/controller
before adding another behavior. No new dependencies or storage migration unless
required by a demonstrated model boundary. Commit verified stages on main.

Replanning notes during implementation:
- Native WAV/MIDI drops still route to the selected Session even on the canvas.
  Treat hit-tested canvas/song/lane destinations explicitly and capture them
  before awaiting file parsing. Importing canvas ideas must add shared assets
  without introducing placements into an unrelated active song. Prefer a pure
  project import helper with ID remapping and tests over more inline App logic.
- Sound drops on placements currently assign to the shared phrase. The scope
  work must offer a placement-only variation path and preserve other songs.
- The same phrase can be reached from canvas and song. Preserve its origin for
  returning, and distinguish browse-during-drag from ordinary song entry.

Implementation outcomes:
- Orientation: ordinary song entry now focuses the song; Browse ideas explicitly
  opens an adjustable split. Canvas overview uses a readable screen-space idea
  navigator, with named instruments retained in the compact shelf. Hidden canvas
  interaction is disabled, view changes are retained, and foreign projects have
  an explicit view-reset contract. Playback targeting no longer follows selection.
- Scope: selected ideas reveal indexed song/sound relationships, and selected
  actions retain screen-sized targets. Placement badges report project-wide shared
  note usage. Sound assignment offers this placement versus all linked placements;
  lanes expose the sounds of their phrases and distinguish fallback sound.
- Creation: contextual creation exposes melody and song destinations. MIDI/WAV
  drops resolve canvas, song, or lane before asynchronous parsing; pure import
  helpers remap IDs and preserve other songs. Invalid/locked targets reject drops.
- Choices: routine native prompts are replaced with validated in-app entry.
  Export/resize/shared-edit alternatives have named choices and genuine Cancel.
  Modal keyboard handling protects the underlying workspace.

Refinement decisions:
- Rejected unreadable miniature labels and anonymous instrument glyphs at low
  zoom; retained musical previews and added the named overview navigator.
- Replaced per-card reactive relationship styling with indexed data and a small
  overlay layer after the large-canvas performance check regressed. No timeout
  increase was used to hide the regression.
- Extracted split gesture lifetime, import destination resolution, and placement
  sound assignment into tested helpers rather than extending inline App handlers.
- Live inspection caught overview Open buttons that only selected their card;
  the actual Open action now works at overview scale too.

Verification includes the full frontend suite, TypeScript, production build,
component interaction regressions, and live narrow-window canvas/song/editor
inspection. Native audio playback, physical trackpad gestures, and OS file drag
cannot be exercised in the browser-only runtime; routing and gesture handlers
are covered by automated tests. No Rust/audio-engine changes or storage migration
were needed for this pass.

Final acceptance: 704 tests across 80 files pass. Fresh browser verification
confirmed overview Open, focused/split song navigation, editor then song Escape,
and precise-tempo entry cancellation leaving 120 BPM unchanged. A stale browser
instance still ran the old native prompt after attempted reloads; a fresh instance
confirmed the current implementation and the transport/context-menu/dialog
integration regression passes. Musical content was not changed during inspection.

## Sound access pass — 2026-09-12

Pain: piano-roll Sound opens a limited sculpt popover; lane sound opens assignment;
shared instrument edits open a preset library, while effects belong to lane mix.
The same intent has three unrelated entry points, with no complete sound path.

Plan: expose a named Sound entry plus Effects from the roll, and make a lane's
single sound open directly. Use one contextual editor for source and sound effects,
keep assignment as an explicit action, and label lane effects separately. Preserve
editor/view on return and show shared usage before changes. Legacy lane sounds must
remain editable rather than silently dropping edits without a phrase reference.

Sound effects live in the existing instrument expression; no storage migration.
Only safely understood numeric effect suffixes are editable; preserve opaque source
and nested expressions. Reuse the effect rack and instrument controls instead of
building a second parameter system. Sol owns this panel/expression boundary; App
integration uses a stable target identity and validates before mutation.

Acceptance: from song and piano roll open the actual named sound, add/change/remove
an effect, distinguish shared-sound edits from lane processing, cancel/escape back
without closing the underlying editor, and retain unsupported source verbatim.

Delivered sound workflow:
- Named instrument and sound-FX entries in the piano-roll toolbar; a single lane
  sound opens directly, while genuinely mixed sounds retain the explicit chooser.
- Contextual sound editor reuses existing synth/plugin controls and a collapsible
  preset browser. Shared melody count, reassignment, private variation, and a
  separate lane-FX handoff expose the scope before an edit.
- Instrument expression effects can be added, adjusted, reordered, removed, and
  dropped onto the roll. Conservative lexical parsing preserves nested/opaque
  source; supported numeric effects use existing language expressions and catalog.
- Legacy clips now write their lane fallback instrument rather than silently
  ignoring edits. Lane fallback remains accessible explicitly in track actions.
- Sound/lane panels consume dismissal, restore focus, and leave the piano roll
  intact. The lane rack returns to the originating sound section. Same-song
  sound undo preserves editor scope; changing songs still clears stale targets.

Refinements: rejected a source-text-first panel in favor of existing graphical
controls. Consolidated repeated expression scanners, tested quoted markers,
nested/line comments, malformed payloads, scientific notation, and source removal.
Live narrow-window inspection verified the named toolbar, add/undo, shared scope,
and sound-to-lane-to-sound-to-notes return path. The temporary effect was undone.
Native audio output remains outside browser verification; there is no new audio
engine or project schema in this pass.

Final verification: 725 frontend tests across 83 files pass, with TypeScript and
production build. Preset replacement preserves the preset's included effects
before the existing rack; with no rack it preserves the selected preset exactly.
The source workflow remains advanced and explicit rather than writing incomplete
expressions on each keystroke.

## Compose–shape–listen continuity plan — 2026-09-12

1. Layers: dock sound editing beside the workspace at desktop widths and below
   it on narrow windows. Keep notes/canvas interactive; scope keyboard handling
   to the focused surface. Escape in the dock closes its picker, then the dock.
2. Interaction quality: consistent sound-effect parameters with drag, keyboard,
   precise numeric entry and reset; keyboard-searchable effect picker; reuse
   current preset and synth controls. Do not add another parameter model.
3. Discoverability: concise local hints and named audition/context actions,
   sensible empty/search states, visible source→effects relationship. Avoid a
   tutorial overlay or more permanent toolbar chrome.
4. Listening: explicit audition button and focused Space; loop the relevant
   melody using the native scheduled preview. Refresh latest sound edits with
   debounce; cancel pending work on stop/scope changes. Use a labelled reference
   note when no playable melody exists. Never auto-start audio when opening.

Sol owns dock/control/picker interaction and a separate Sol agent owns a tested
native audition lifecycle controller. Root integrates stable context and layout.
Acceptance: edit notes while sound stays open, audition the named passage, tweak
an effect, stop without late playback resurrection, navigate away cleanly, and
verify narrow/wide layout plus keyboard entry and cancellation. Native audio
quality and hardware output must be reported separately from browser validation.

Implemented with three Sol workstreams: dock/control interactions, cancellable
audition lifecycle, and isolated musical/routing context. Preview context retains
ancestor groups and relevant buses without sibling material; labels distinguish
lane mix, isolated sound, and reference C4. Continuous edits keep the current
preview until the debounced replacement begins; stopping cancels pending work.

Review iterations corrected numeric-entry clamping, cancellation during preview
preparation, external section switching, a crushed 380px header, and dynamic
picker focus. Live browser checks verified the dock beside the piano roll and
below it at narrow width, external Sound FX navigation, immediate search focus,
and picker Escape dismissal. No musical content was changed during this check.
Final verification: 749 frontend tests across 86 files, TypeScript, and production
build. Native hardware audio remains unverified by ear; browser audition is
explicitly unavailable rather than simulated. Existing build chunk-size warnings
remain. The plan introduces no new storage format or audio engine.
