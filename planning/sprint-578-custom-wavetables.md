# Lovelace DAW — Sprint 578: Custom wavetables from a WAV file

Sprints 554–556 and 570 built the wavetable-morph oscillator: a band-limited
frame bank (`WavetableMorph` in `src/stdlib/osc.rs`) that morphs **sine →
triangle → saw → square** as `morph` runs 0 → 1, driven by `wavetable(freq,
morph)`, an LFO (`wavetable_mod`), the amp envelope (`morph_env`), or velocity
(`morph_vel`). The engine already had a `from_frames` path for a *caller-supplied*
bank — but nothing in the language or the DAW ever fed it one. Every wavetable
was the built-in four-frame bank.

This sprint opens that door: **your own wavetable, from a WAV file.**
`wavetable_file("table.wav", freq, morph)` reads a WAV as a stack of single-cycle
frames and morphs through *them* instead of the built-in bank — the defining move
of Serum, Vital, and the PPG Wave.

## Why WAV → single-cycle frames is the right shape

A wavetable, in the modern soft-synth idiom, **is** a WAV: N consecutive
single-cycle waveforms laid end to end, each a fixed power-of-two length, the
morph position sweeping through them.

- **Serum** (Steve Duda) established the de-facto interchange format: a WAV whose
  length is a multiple of **2048 samples**, read as 2048-sample single-cycle
  frames. Vital, Bitwig's Grid, and most exporters follow it. 2048 is the length
  we already use for the built-in bank (`MORPH_TABLE_SIZE`), so custom frames drop
  straight in with no resampling of the frame *count*.
- **DAFX** (Zölzer, *Digital Audio Effects*, wavetable/additive chapter) and
  **JOS** (*PASP*, "Wavetable Synthesis") both frame the wavetable as a bank of
  single-cycle tables indexed by a position parameter, the output linearly
  cross-faded between the two neighbouring tables — exactly what `WavetableMorph`
  already does. A file-loaded bank is the same read, over frames the user authored
  rather than frames we synthesised.
- **Pirkle** (*Designing Software Synthesizer Plug-Ins in C++*) describes the same
  two-axis (phase × frame) read for Serum/Massive-style morphing oscillators.

Crucially, **a frame is time-domain** here. `WavetableMorph::from_frames` consumes
raw single-cycle sample tables (it resamples each to `MORPH_TABLE_SIZE` and
peak-normalises), so no DFT is needed to load a file: whatever band-limiting the
WAV was authored with is preserved as-is. The built-in bank is band-limited *by
construction* (a 48-harmonic additive series); a custom file is band-limited to
whatever the author baked in. Per-octave **mip-mapping** (a distinct band-limited
table per playback octave, the textbook cure for wavetable aliasing at high notes)
remains the known future refinement — the same cap the module has carried since
sprint 554, now simply inherited by custom banks too.

## Implementation

### Engine — `src/audio/sample.rs`

WAV loading already lives here (`SampleData::load_wav`, all the PCM/float
depths). Frame extraction is layered on top:

- `WAVETABLE_FRAME_SIZE = 2048` — the Serum-standard frame length.
- `split_wavetable_frames(mono)` — split a mono buffer into consecutive
  2048-sample frames. **Exact multiples** yield exactly N frames; a **trailing
  partial frame** (length not a multiple of 2048) is truncated and dropped, the
  way an importer treats a stray tail; a file shorter than one frame is rejected
  with a clear error.
- `load_wavetable_frames(path)` — `load_wav` + mono-sum (via `get_sample_mono`,
  averaging stereo) + split.
- `load_wavetable_frames_cached(path)` — a process-global `Mutex<HashMap<String,
  Arc<Vec<Vec<f32>>>>>` keyed by resolved path. Building many synth voices clones
  the `WavetableMorph` processor (frames and all) rather than re-running the
  native, so a WAV is normally read + split once per synth definition anyway; the
  cache additionally coalesces the *same* file across multiple synths or a graph
  rebuild, so a wavetable is never re-read or re-split once seen. Mirrors the
  `Arc`-reuse intent of the sampler.

### Language — `src/vm/dispatch.rs`, `src/hir/{resolve,lower}.rs`

- `wavetable_file(path, freq[, morph])` native, next to `wavetable_mod`. Path
  resolution is identical to `file()` (absolute as-is, else joined onto
  `vm.base_path`). It loads via `load_wavetable_frames_cached`, builds
  `WavetableMorph::from_frames`, and adds the node. Missing/short/invalid files
  surface a descriptive `RuntimeError`.
- `"wavetable_file"` added to the oscillator builtin list in `resolve.rs` and the
  std-import oscillator match in `lower.rs`, following the sprint-554 pattern.
- **Deferred (documented):** env/velocity-driven morph over a *custom* bank (a
  `wavetable_file_env` / `wavetable_file_vel`) is a mechanical delta — build with
  `.with_env_depth()` / `.with_vel_depth()` exactly as `morph_env` / `morph_vel`
  do. Left out to keep this sprint's surface to a single native; the four built-in
  morph drivers already exercise that plumbing.

### DAW — `daw/src/synthShape.ts`, `components/SynthShape.tsx`, `presets.ts`

- `MORPH_OSC` and `MORPH_BASE_ARG` gain `wavetable_file` (morph is the **3rd**
  arg, since the path comes first). `Morph` gains `isFile` and `path`;
  `extractMorph` reads the file variant (morph at positional index 2, path token
  at index 0), and `withMorph` writes/append the 3rd arg.
- `withWavetableFile(expr, path)` — swap the instrument's leading oscillator to
  `wavetable_file(path, freq, morph)`, preserving the source frequency token and
  the current morph, quoting + escaping the path into a Lovelace string literal.
- `SynthShape.tsx`: a **"Load wavetable…"** button in the waveform picker opens
  the OS file dialog (reusing `pickSampleFile` from the audio-clip flow) and
  rewrites the instrument to `wavetable_file`; a **"Replace wavetable…"** button
  appears once it *is* a file. The morph display renders and drags as before; its
  caption shows the file's **basename** instead of the sine/tri/saw/square label.
- `presets.ts` classifies `wavetable_file` as the *wavetable* synthesis type.
- **Preview (documented approximation):** the browser note-preview can't read the
  file's frames, so it falls back to the built-in additive bank at the same morph
  position (`morphHarmonics`) — a nearest-*bank* approximation. The Rust engine
  plays the real frames; the see→grab→hear loop for the *morph position* still
  holds, the exact custom timbre is heard on full playback.

## Tests

- **`src/audio/sample.rs`** (Rust): exact-multiple split (2 frames, byte-checked);
  partial-tail truncation (2 frames + 500 samples → 2 frames); sub-frame
  rejection; **single-bin DFT of a sine frame** (all energy in harmonic 1, 2nd/3rd
  < 1% of the fundamental); load-from-WAV round-trip; **missing-file** error; and
  the cache returning the *same* `Arc` on a repeat load (`Arc::ptr_eq`).
- **`src/stdlib/osc.rs`** (Rust): `from_frames` over a two-frame custom bank
  (pure sine, band-limited saw) — **morph 0** measures near-pure (low upper-
  harmonic energy), **morph 1** measures 5×+ brighter — the custom-wavetable
  analogue of the existing endpoint test, driving the same path `wavetable_file`
  uses.
- **`daw/src/synthShape.test.ts`** (Vitest): `extractMorph` reads the file
  variant's morph + path (and the omitted-morph default); `withMorph` writes/
  appends the 3rd arg; `withWavetableFile` swaps a basic osc (preserving freq +
  chain), carries the morph when replacing an existing file, and escapes
  backslashes/quotes round-tripping through `extractMorph`.

`cargo test --lib` green, `pnpm test` (vitest `synthShape` + `presets` green),
`tsc --noEmit` clean.

### Verification with the audio debug tools

A two-frame test WAV (frame 0 = pure sine, frame 1 = a 32-harmonic band-limited
saw) proves the file round-trips through the whole pipeline:

- `debug_harmonics 'wavetable_file("wt_test.wav", 440hz, 0)' --waveform sine` →
  **1 harmonic above −40 dB** — morph 0 reads frame 0, a pure sine (2nd partial
  at −139 dB).
- `debug_harmonics 'wavetable_file("wt_test.wav", 440hz, 1)' --waveform saw` →
  **15 harmonics** tracking the ideal 1/n saw decay within ~1 dB — morph 1 reads
  frame 1.

The morph sweeps between the file's own frames; the spectrum at each endpoint is
the frame the user authored, not the built-in bank.
