# Lovelace DAW — Sprint 576: whole-take clip length + dual-lane stereo waveform

Two small round-trip / display fixes for audio clips, closing follow-ups
left open by sprints 563 and 564.

## Item 1 — whole-take clip length on import

Since sprint 563 the importer recovers an audio clip's `length_bars`
from its `trim(file, START, END)` window. But a clip with NO trim window
(a whole take) had no length token in the `.lace` and no window to read,
so it defaulted to 1 bar — the clip imported the wrong size until you
dragged it.

Fix: when a `sample` expression references `file("path")` with no `trim`
window, the importer now reads the WAV header for the take's duration and
converts it to bars at the session tempo:
`length_bars = duration_secs / seconds_per_bar`. A trimmed clip is
unchanged (the window still wins).

- `daw/src-tauri/src/lace_import.rs`:
  - `Importer.base_dir` (new field) carries the `.lace` file's directory,
    set in `import_lace_file`. Relative `file("…")` paths resolve against
    it; absolute paths are used as-is. `None` for in-memory imports.
  - `file_path_arg(expr)` scans a sample-source string for the `file("…")`
    literal (tolerating outer wrappers, honouring the `file(` call head).
  - `wav_duration_secs(path)` reads the WAV via
    `SampleData::load_wav` and returns `length_samples / sample_rate`;
    `None` on any read/format error.
  - `Importer::sample_file_path` resolves the path; the audio-clip loop
    uses it for the no-trim branch, falling back to 1 bar when the file is
    missing/unreadable.

## Item 2 — dual-lane stereo waveform

`read_wav_peaks` (sprint 564) returned a single combined max-across-
channels envelope. It now returns per-channel lanes so stereo clips draw
two mirrored lanes (L top, R bottom); mono is unchanged (one lane).

- `daw/src-tauri/src/lib.rs`:
  - `read_wav_peaks` now returns `WavPeaks { left: Vec<f32>, right:
    Option<Vec<f32>> }`. `left` is channel 0 (the sole channel for mono);
    `right` is `Some(channel 1)` only for a stereo (2+) source. Shared
    `channel_peaks` helper computes one channel's bucketed envelope.
- `daw/src/types.ts`: `WavPeaks { left; right }` mirroring the Rust shape.
- `daw/src/project.ts`: `readWavPeaks` returns `WavPeaks | null`.
- `daw/src/App.tsx`: the per-track and per-clip peak caches store
  `WavPeaks`; accessors return `WavPeaks | undefined`.
- `daw/src/waveform.ts` (new): pure `sliceLane` / `sliceWindow` — slice a
  lane (or both lanes) to a trimmed clip's retained `[start, end]`
  fraction. Both lanes slice with the SAME index range so a stereo clip
  stays L/R-aligned under the sprint-563 trim window. (The slice math
  moved out of `Clip.tsx` so it's unit-testable.)
- `daw/src/components/Clip.tsx`: `samplePeaks` is now `WavPeaks`. Mono →
  one lane mirrored about the centre (viewBox height 2). Stereo → viewBox
  height 4: L mirrored about y=1 (brighter), R mirrored about y=3 (dimmer),
  matching the copper design language's translucent-white waveform fill.
- `daw/src/components/TrackLane.tsx`, `Arrangement.tsx`: prop types
  threaded `number[]` → `WavPeaks`.

## Tests

- Rust (`lace_import.rs`): `whole_take_clip_length_reads_wav_duration`
  (writes a real 4 s temp WAV, imports it as a 2-bar clip at 120/4/4),
  `whole_take_clip_missing_file_falls_back_to_one_bar`,
  `file_path_arg_extracts_the_path`. Trimmed-clip test unchanged.
- Rust (`lib.rs`): `read_wav_peaks_separates_stereo_channels` (L loud /
  R silent shows separated lanes); the mono test now asserts `right` is
  `None`.
- vitest (`waveform.test.ts`): `sliceLane` window math + edge cases;
  `sliceWindow` slices both lanes identically and keeps mono `right` null.

`cargo test -p lovelace-daw --lib` green; `pnpm test` → 11 files, 192
tests green; `tsc --noEmit` clean.

## Not done / follow-ups

- Live per-lane waveform *during* an edge drag (still stretches on commit,
  same as sprint 563).
- >2-channel sources fold to L=ch0 / R=ch1 (no surround display).
- Segmented emit for audio clips (unrelated open item) remains.
