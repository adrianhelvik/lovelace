# DAW UX overhaul

**Goal: every control shows its state, every gesture does what it looks like it does, and no action fails silently or with a raw error string.** Bitwig Studio is the benchmark (see `PRODUCT.md`).

The findings come from five code surveys (arrangement, piano roll, canvas and sounds, transport and mixer, design system) and the user's own screenshots. **Most findings are inferred from reading code.** Each one is reproduced or covered by a failing test before it is fixed.

## How each fix is done

1. Write the test for the behaviour we want. It fails.
2. Fix the cause, not the symptom.
3. Run `pnpm --dir daw test`, `pnpm --dir daw typecheck` and `cargo test`.
4. For visual changes, check the running app (`fed run dev`).

`App.tsx` (9k lines) is touched by almost every phase. **Phases therefore run one after another, not in parallel.**

## Phase 0: done

| What the user saw | Cause | Fix |
|---|---|---|
| "Parser error: expected '}', found ->" after adding Overdrive | The parser skipped comments only at 9 hand-picked points. The effect rack writes `/* lovelace:sound-effects */` before `->`. | Comments are dropped once, when `Parser::new` receives the tokens. Tests in `src/parser/mod.rs` and `daw/src-tauri/src/lib.rs`. |
| `fed run dev` failed on install | `fed.yaml` ran `npm ci`, but the repo has only a pnpm lockfile | `pnpm --dir daw install --frozen-lockfile` |

## Phase 1: bugs that lose work or break playback

The user can hit each of these in normal use.

| # | Bug | Where |
|---|---|---|
| 1.1 | Playing an empty phrase from its card, or from its block in a song, shows a raw Rust error. Playing it with Space or ▶ gives no feedback at all. | `App.tsx` `auditionCanvasPlacement`, `auditionCanvasPhrase`, `preview.ts:100` |
| 1.2 | Every preview failure shows the raw backend string, and identical errors stack (6 toasts for one cause). | `preview.ts:100`, `toasts.ts` |
| 1.3 | Esc, pressed to close a popover or overlay, also stops and rewinds playback. | `App.tsx` Esc ladder, the popovers |
| 1.4 | Changing tempo or time signature while playing stops and rewinds. | `App.tsx:4588` |
| 1.5 | Mixer fader, pan and mute moves are silent during playback unless a loop is on. | `App.tsx:1388` |
| 1.6 | Save failures are silent. Export errors are 9px text, truncated. | `App.tsx:2979`, `Header.tsx:66` |
| 1.7 | Note selection survives a clip switch and undo, so Backspace can delete notes you never selected. | `PianoRoll.tsx` selection |
| 1.8 | Dragging a note in time snaps its pitch to the scale or the range limits. | `PianoRoll.tsx:1489` |
| 1.9 | Alt-click on a clip creates an exact duplicate on top of it. | `App.tsx:6940` |
| 1.10 | Clip resize previews one length and commits another (0.0625 bars vs 0.25 bars). Audio clips stretch, then snap back. | `Clip.tsx:114`, `App.tsx:7065` |
| 1.11 | Dragging a clip to another track uses a fixed 100px row height, so it lands on the wrong track. | `App.tsx:6897` |
| 1.12 | Cmd+D does nothing in the piano roll. | `App.tsx:2171` |
| 1.13 | "Go to bar" (G) lands one beat late. | `App.tsx:2562` |
| 1.14 | Pasted, duplicated or nudged notes can land past the clip end, where they are dropped. | `PianoRoll.tsx:1952,1964` |
| 1.15 | Undo merges by time (400 ms), so two quick notes undo together. | `history.ts:11`, `PianoRoll.tsx` |
| 1.16 | Renaming a saved pattern to an existing name overwrites the other one. | `App.tsx:9154` |
| 1.17 | Creating a clip and pasting both ignore the track lock. | `App.tsx:6777` |
| 1.18 | Adding an instrument creates "Custom sound" on the first slider move, even if the dialog is cancelled. Presets lose their names. | `App.tsx:6101-6110`, `:8161` |

## Phase 2: one toggle style for the whole app

**This is the clip loop button the user asked about, applied to all 59 toggles.** The app has 10 different "on" looks. Three of them show nothing, because `.icon-button` is unlayered CSS and beats every Tailwind utility.

- One `.toggle` class in `styles.css` `@layer components`. When off: dim text. When on: accent tint, accent text and a 1px inset ring. The ring makes the state visible without relying on colour.
- Red only for record and arm. Mute swaps its icon.
- `aria-pressed` on every toggle. 20 toggles have none.
- Fix the inverted ghost-notes toggle and the `aria-pressed` that is always false (`App.tsx:8222`).
- Clip loop: also show the loop length ("Loop · 1 bar") and draw the repeats faintly, so turning loop on is visible even when the notes fill the clip.

## Phase 3: words and units

- **"b" means bars in the clip and ruler, and beats in the piano roll.** Spell out "bars" and "beats" wherever the space allows.
- dB with a unit everywhere a volume is shown. One `linearToDb`.
- One word for the user's musical idea: **Phrase**. Today the app also says Melody, Idea, Region, Occurrence, Placement and "linked instance".
- Track names: title case, numbered by position, named after the sound ("Piano 1") instead of `track 7` or a copy of the phrase name.
- Shortcut hints that are wrong: "Sounds · B" (B adds a marker) and "Mixer · M" (M mutes the selection). Both are Shift-B and Shift-M. Fix the shortcuts overlay.
- Number inputs follow the system locale ("0,3"), while other readouts use "0.40". Pick one format.

**Decided in Phase 3:**

- **Words.** Phrase is the musical idea. The box on a timeline is a clip. Clips that share one phrase show "Shared notes". "Make variation" gives a clip its own notes. A pattern saved to the library is a "saved phrase". "Loop region" stays, because it is a time range, not a phrase.
- **Numbers always use a point**, whatever the system locale. They mirror the Lovelace source, where `0.3` is the only valid spelling. `units.ts` formats every unit. `DecimalInput` replaces `type="number"`, which WebKit shows in the system locale.
- **Units.** Bars and beats are spelled out. The clip grid says "1/4 bar", the note grid "1/16 note". Volume is always dB through `formatGainDb`. A space goes before dB, Hz, ms and st, none before %.
- **Track names.** `newTrackName` in `trackNames.ts` names a new track after its sound, in title case, with the lowest free number for that sound: "Saw 1", "Drums 1". Existing tracks keep their names.

## Phase 4: piano roll interaction

The interaction model stays (see Decisions). Bugs 1.7, 1.8, 1.12, 1.14 and 1.15 are in Phase 1.

- Hidden modes change what a click does (step mode, chord stamp, scale snap, musical typing), and nothing on screen shows them. Show each as a chip in the editor header with a one-click off.
- The floating dock ("1 selected", six unlabeled icons): text labels, toggles that keep existing values, no surprise drawer, and "All 12" made explicit.
- Cmd-scroll over a note opens the drawer instead of zooming.
- Range C2 to C7 is too narrow for sub-bass. Widen it to C0 to C8.
- Faint grid lines at the snap value.
- Audition includes the clip's transpose.

## Phase 5: canvas completeness

- Phrase cards, songs and instruments cannot be deleted or renamed. Add right-click menus and the Delete key.
- Cards have no selected state, and a click opens the editor. Click selects, double-click or Enter opens.
- Delete code that is wired up but never called: `PhraseUsagePanel` triggers, `StartWorkspace.tsx`, `TrackAudibilityButtons.tsx`, the hidden piano-roll buttons. Or wire it in where it adds value.
- Play buttons on cards toggle to Stop while playing.
- New cards from "Browse sounds" land inside a song and are hidden by it.

## Phase 6: transport, mixer, menus

- The macOS menu bar (File, Edit, View, Window, Help) is Tauri's default, so none of it reaches the app. Its Edit menu may take ⌘Z, ⌘C and ⌘V before the app sees them. Build a real menu.
- Mixer faders: keyboard and screen reader support (`role="slider"`).
- Master meter: L/R, dB readout, a clip light that stays on until clicked.
- Automation write armed: a visible "AUTO" chip, not a 6px dot.
- Effect sliders: log scale for Hz, number fields (reuse `ParameterControl`).
- Replace the 12 native `confirm()` dialogs with the app's own dialog.

## Phase 7: visual polish

- `--color-text-muted` is 3.0:1 contrast and used 314 times, often on 8 to 10px text. Raise it to about 4.5:1, and make 10px the smallest size for text that carries information.
- Tokens for text on accent (`#18130a`, 26 copies), danger, hover and selected. Replace hard-coded colours, starting with `PianoRoll`, `PhraseCanvas`, `Clip` and `SongRegion`.
- One meaning per icon. `loop` has five meanings today, `sound` four.
- Collapsed tracks clip mute and solo out of view.
- Hover-only remove and favourite buttons in the browser: show them on focus too, and add them to a right-click menu.

## Decisions

1. **The piano roll keeps its interaction model.** The target is FL Studio quality with modern choices, and the user is mostly happy with it. Click creates a note, and drag moves it. Phase 4 is limited to bugs, hidden modes and the dock. No new gesture model.
2. **Alt-drag ignores snap, Cmd-drag copies.** FL Studio and Bitwig both use Alt for "no snap", so copy moves to Cmd.
3. **Mixer changes reach the engine live during playback (1.5).** Gain, pan and mute go to the audio engine without a re-render.
4. **The word is Phrase.** The user prefers Melody but left the choice open. Phrase wins because a card can hold drums, chords or audio, and "Melody" reads wrong for those.

## Follow-ups found while fixing Phase 1

- Keyboard edits in the piano roll (⌘D, arrow nudge) still merge into one undo step within 400 ms. Pointer gestures are one step each.
- Quantize (Q) can round a note onto the clip end, where it is dropped.
- ⌘Z in the middle of a note drag clears the selection, but the drag keeps acting on its original notes.
- Left-edge trim of an audio clip can preview past the source start, then snap back. The right edge is fixed.
- Changing swing while playing still stops playback. Tempo and time signature keep playing.
- Undo of a tempo change while playing does not re-time the playhead.
- Keyboard nudge of clips between tracks uses track order, not the order of lanes on screen.
- After a time-signature change, the beat inside the bar is kept as a number, so beat 4 in 4/4 becomes beat 1 of the next bar in 3/4.
- Dragging a preset out of the library names the sound by its expression, not by the preset's name.
- Saving a new pattern under an existing name still overwrites it. Only rename refuses.

## Follow-ups found in Phase 3

- The mixer strip and master readouts now show "−12.3 dB". Their width was not checked in the running app.
- "Set track delay…" reads its typed value with `Number()`, so "2,5" is refused. Other number fields accept a comma.

## Status

Phases 0 to 7 and the follow-ups above are done. The live mixer (item 1.5) has its own design in `planning/live-mixer.md`.

Known gaps, each small and deliberate or not yet worth the cost:

- **Fader curves step once per 5.8 ms block when a `.lace` file is rendered directly.** DAW playback ramps smoothly.
- **Master pan is added to every track's pan.** The language has no stereo balance stage after the mix.
- **Live MIDI and musical typing sound with the clip transpose**, so what you hear matches what step input records.
- **Notes outside C0 to C8 from an imported file draw on the edge row.**
- **A duplicated phrase is named "X variation".**
- **Clips inside a song on the canvas have no right-click menu.**
- **App-level wiring has no test harness.** Logic is pulled into tested modules, but the glue in `App.tsx` is checked only by typecheck and by hand.
