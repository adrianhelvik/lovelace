# Lovelace DAW — Sprint 563: Audio-clip edge-drag trim

Sprints 536–541 gave the DAW true audio clips: a clip carrying an
`audio` expression (`file("…")` wrapped in the trim/fade/normalize/…
chain) that plays once, linearly, at its recorded pitch. You could add
one, see its waveform, and edit it from the context menu — but dragging
its edges in the arrangement resized it like a MIDI clip: the right edge
just changed `length_bars`, the left edge shifted (nonexistent) notes.
Neither touched the *source* window, so the drag didn't actually trim the
audio, and nothing round-tripped. This sprint makes edge-drag a real,
non-destructive trim — the Ableton/Bitwig audio-clip gesture.

## Behaviour

A clip that carries `clip.audio` (a true audio clip) trims its source
material non-destructively when you drag either edge; a note/MIDI clip
keeps the old resize semantics.

- **Right edge** holds the clip start (and the source offset) and moves
  the source `trim(…, START, END)` window's **END**. The clip plays more
  or less material from the same offset. `length_bars` follows the
  retained duration.
- **Left edge** keeps the audio **anchored in time**: the clip start and
  the window's **START** advance in lockstep, so the material after the
  new start plays at the same instant it did before. The right edge
  holds.
- **Clamping**: the retained span never drops below `MIN_CLIP_BARS`
  (0.0625 bar). The offset never goes below the source start (bar 0 of
  the take), the clip start never goes below arrangement bar 0, and —
  when the source WAV's duration is known — the right edge can't run past
  the end of the take.
- **Cursors / affordance**: the existing `ew-resize` edge handles and the
  "drag to trim / extend from the left" tooltip already covered this; no
  change needed. Grid snapping is inherited from the Clip component's
  existing edge-drag snap (Alt bypasses it), same as MIDI clips.
- **Waveform**: a trimmed clip's thumbnail now shows only the *retained*
  slice of the source envelope, stretched to fill the clip — so what you
  see is what plays. Re-renders on commit (pointer-up).

## Model & round-trip

The trim window lives inside the `audio` expression as
`trim(file("…"), START, END)` (seconds), which already round-trips
verbatim through emit/import as the `sample <id> = <expr>` decl. The clip
*length*, however, was not emitted (audio clips carry no length token),
so on import it defaulted to 1 bar and the trim was lost visually.

Fix: on import, when the source expression has a `trim` window, derive
`length_bars` from it — `(END − START) / seconds_per_bar` at the session
tempo (audio plays one source-second per real-second). A whole-take clip
with no `trim` keeps the 1-bar default (the WAV's true duration still
isn't known without loading it). So an edge-trim now round-trips: START
via the window, clip start via `at beat(start)`, and length via the
window's span.

## Implementation

Frontend:

- `daw/src/audioTrim.ts` (new): pure `trimAudioRight` / `trimAudioLeft`
  geometry — given the source expression, current position, tempo, and
  (optional) source duration, they clamp and return the new
  `{audio, startBars, lengthBars}`. Pure so the clamp math is unit-tested
  without a running DAW. They rewrite the window via `warp.ts`'s
  `parseSampleEdit` / `setSampleTrim`, preserving the other wrappers.
- `daw/src/App.tsx`:
  - `handleResizeClip` / `handleResizeClipLeft` branch to
    `trimAudioClipRight` / `trimAudioClipLeft` for a `clip.audio` clip
    (single clip — audio sources differ, so no multi-select fan-out).
  - A per-clip source-duration cache (`clipDurations`) fetched alongside
    the waveform peaks in `maybeFetchClipPeaks`, used for source-bounds
    clamping and to compute the displayed window.
  - `clipSampleWindow` / `clipWindowFor` derive the retained fraction
    `[start, end]` of the source for the waveform slice.
- `daw/src/components/Clip.tsx`: new `sampleWindow` prop slices
  `samplePeaks` to the retained window before drawing. Wired through
  `TrackLane.tsx` and `Arrangement.tsx` as `clipWindow`.

Backend:

- `daw/src-tauri/src/lace_import.rs`: `trim_window_secs(expr)` parses the
  `trim(…, START, END)` window (tolerating outer wrappers and a `trim`
  substring inside a path); the audio-clip import loop uses it to set
  `length_bars`.

## Tests

- `daw/src/audioTrim.test.ts` (new): right-edge holds start / moves END;
  right-edge clamps to remaining source; left-edge anchors audio (start +
  window START advance together, right edge held); left-extend floors the
  offset at the source start; both edges clamp to the minimum span;
  wrappers preserved; non-sample returns null.
- `daw/src-tauri/src/lace_import.rs`: `trim_window_secs_parses_edge_trimmed_sources`
  and `edge_trim_length_round_trips_via_the_window` (a 6 s window imports
  as a 3-bar clip at 120 BPM / 4/4).

`pnpm test` → 6 files, 99 tests green. `cargo test --lib lace_import` →
46 tests green. `tsc --noEmit` clean.

## Not done / follow-ups

- **Whole-take length on import** still defaults to 1 bar (no `trim`
  window to read, and the WAV isn't loaded server-side). The frontend
  could resize an untrimmed audio clip to its real duration once the
  peaks/duration fetch lands — a small follow-up.
- **Live waveform during drag**: the slice updates on commit; mid-drag
  the same peaks stretch with the clip width. A live window during the
  drag would need the Clip component to compute the provisional trim.
- **Stereo / segmented emit** (the other listed enhancements) remain
  untouched.
