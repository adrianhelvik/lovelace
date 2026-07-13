# Lovelace DAW — Sprint 564: Stereo audio clips

Sprints 536–541 (and 563's edge-trim) gave the DAW true audio clips: an
imported WAV wrapped in a trim/fade/normalize chain, scheduled as a
linear one-shot (`sample x = …; x at beat(n)`) that plays once, start to
end, at its recorded pitch. WAV loading already preserved stereo — the
loader keeps interleaved L/R and its `channels` field — and warp
(time-stretch / pitch-shift) already processes each channel
independently. But the *playback* path threw the stereo away: the
one-shot renderer summed both channels to mono via
`SampleData::get_sample_mono` and then re-centred that mono value equally
across L and R. A hard-panned or true-stereo take collapsed to the
centre of the image, and the DAW waveform thumbnail drew a
channel-**mean** envelope to match.

This sprint carries a clip's own stereo image all the way to the stereo
bus, unchanged, while leaving mono clips bit-for-bit identical.

## Behaviour

- A stereo WAV clip keeps its L/R content through playback. Hard-panned
  material stays panned; a stereo field stays wide. No summing, no
  re-centring.
- A mono WAV clip is unchanged: it lands equally on L and R (centred),
  exactly as before.
- On a mono *output* device, a stereo clip sums `0.5·(L + R)` — the same
  value `get_sample_mono` produced, so nothing regresses there either.
- The arrangement waveform thumbnail now draws a **combined peak
  envelope** (the loudest of any channel per frame) instead of the
  channel mean, so it reflects the true peak the listener hears rather
  than understating a hard-panned or out-of-phase moment.

## Design notes

The engine's mix path is already stereo-aware: per-track buffers apply an
equal-power (constant-power) pan law (`constant_power_pan_gains`, a
cos/sin taper) and sum into `track_mix_left_buffer` /
`track_mix_right_buffer`, with a parallel master/bus FX chain cloned per
channel so stateful processors don't leak L state into R. The one-shot
clip path, however, is *not* a track — it sums straight into the master
track mix. It was the only stereo-carrying source still forced through a
mono bottleneck.

The fix mirrors the rest of the engine's "already-stereo material passes
through; panning is the track/bus stage's job" convention. We render the
clip's recorded channels directly to L/R and do **not** apply any pan law
to them — an equal-power pan is for placing a *mono* source in the field,
not for re-imaging already-stereo content, where it would only narrow the
image. (JOS, *Spatial Audio* / DAFX ch. on panning: constant-power
panning is defined for a single mono source distributed across two
outputs.)

## Implementation

Runtime (`src/`):

- `src/stdlib/sampler.rs`: new `Sampler::render_stereo(sample_rate, left,
  right)`. Reads channel 0 → left and channel 1 → right per frame, with
  the play head advancing exactly once per frame so L/R stay
  phase-locked. For a mono sample `SampleData::get_sample` clamps the
  out-of-range channel index back to channel 0, so both sides receive the
  same value — bit-for-bit the old mono output. Resampling / rate /
  gain / looping / end-of-buffer logic is identical to `process`.
- `src/audio/mod.rs`: the linear one-shot render loop now calls
  `render_stereo` into two scratch buffers (`oneshot_buffer` = L,
  `oneshot_buffer_right` = R, new field). For stereo output it sums L into
  `track_mix_left_buffer` and R into `track_mix_right_buffer`; for mono
  output it sums `0.5·(L + R)`. (Replaces the old `process` +
  duplicate-to-both path.)

DAW (`daw/src-tauri/`):

- `read_wav_peaks`: per-bucket envelope now takes the max of `|sample|`
  across channels (combined peak) rather than the channel mean. Mono is
  unaffected (single channel → `|s|`). No TS change — the thumbnail draws
  whatever peaks the command returns.

## Tests

- `sampler.rs`:
  - `render_stereo_keeps_hard_panned_channels_separate` — L=+0.7, R=0
    stays separated (left carries, right silent).
  - `render_stereo_duplicates_mono_to_both_channels` — mono lands equally
    on L and R.
  - `render_stereo_matches_mono_process_for_mono_source` — proves the L
    channel is bit-for-bit equal to the legacy mono `process` output,
    including under resampling (source sr ≠ ctx sr).
- `audio/mod.rs` (end-to-end through `AudioEngine::process`):
  - `stereo_oneshot_clip_keeps_lr_separation_through_output` — a
    hard-panned stereo clip reaches interleaved output with left audible,
    right silent.
  - `mono_oneshot_clip_centers_equally_through_output` — a mono clip is
    centred (L == R) at the output.
- The existing `read_wav_peaks_tracks_the_envelope` (mono) still passes
  under the max-envelope change.

`cargo test --lib` (418 passed), the tauri crate's `read_wav_peaks` test,
`pnpm test` (93 passed), and `tsc --noEmit` in `daw/` all green.

## Not in scope

- Per-track stereo *clips* (clips routed onto a track with its own pan):
  audio clips remain top-level one-shots summed into the master mix, as
  before. Wiring clips through tracks (so track pan/volume automation
  applies) is a larger arrangement-model change left for a later sprint.
- Dual-lane (split L/R) waveform display — the combined peak envelope is
  the sensible default; a per-channel lane view is optional future work.
</content>
</invoke>
