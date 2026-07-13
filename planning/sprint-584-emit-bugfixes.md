# Sprint 584 — two emit bugs found while composing the default song (583)

Both bugs share a shape: the DAW **model** happily stores a state, but the
`.lace` **emitter** can't express it, so `Session::emit` returns `Err` and the
ENTIRE render/save fails. A model you can build but can't play is a data-loss
trap. Both fixes push the failure out of the emit boundary: quantize / alias at
the edge so emit is total over legal models.

---

## Bug A — fallible emit on legal note durations

### Root cause (confirmed)
`beats_to_dur` (session.rs) maps a beat length to a Lovelace duration literal by
requiring `4/beats` to be a clean integer (note form `:N`) **or** `beats/4` to
have an integer numerator over a denominator in a fixed set
`{2,3,4,6,8,12,16,24,32,48,64,96,128,256}`. Any other finite positive length —
0.45 beats from free-drag, humanize, or a MIDI recording — matches neither and
returns `EmitError::UnsupportedDuration`. Because every emit-path caller
(`lane_pattern_body`, `flat_pattern_body`, the reuse-path gap patterns) uses
`?`/`.ok()?`, one off-grid note fails the whole program. Off-grid note *starts*
hit the same path through the leading-rest gap.

### Fix chosen + why
Keep the strict `beats_to_dur` (importers/round-trip tests rely on it rejecting
the non-representable, and the fast path gives us byte-identical output). Add a
total wrapper `beats_to_dur_quantized(beats) -> String` used **only** on the
emit path:

1. Try strict first → already-representable values (incl. triplets/dotted)
   emit **byte-identically**. This is the regression guarantee.
2. Otherwise pick the **closest** representable duration by testing the integer
   note form `round(4/beats)` and one candidate per ratio denominator, keeping
   the global nearest. Round trip lands within one quantization step (≤ 1/128
   beat).
3. Degenerate lengths (0, negative, NaN, ±inf) clamp to the smallest
   representable duration `4/256 = 1/64` beat.

Quantizing in a wrapper (not inside `beats_to_dur`) keeps strictness available
to callers that *want* to know a value is off-grid, and keeps the emit change
surgical: swap `beats_to_dur(x)?` → `beats_to_dur_quantized(x)` at the six emit
sites.

### Tests
`quantized_matches_strict_for_representable_durations` (byte-identical
regression), `quantized_off_grid_duration_emits_nearest` (0.45 → nearest),
`quantized_never_fails_on_extreme_or_degenerate_values` (no panic on
0/neg/NaN/inf/1e-9/1e18), `quantized_round_trip_within_one_step` (sweep),
`off_grid_note_and_start_emit_without_error` (off-grid start + length emits AND
renders through the real runtime).

---

## Bug B — buses/duck dangle on polyphonic tracks

### Root cause (confirmed)
`Session::synthesize_bus` emits `inputs: [t_{id}]` for each referenced track id.
But a polyphonic (chord / overlapping) track is decomposed into per-voice lanes
and emits `track t_{id}_0 { … } track t_{id}_1 { … }` with **no** bare
`t_{id}`. So a bus (and any `duck` whose trigger/target is that bus) references
an identifier that was never declared → the render fails. This blocks the
canonical sidechain: duck a chord pad from the kick.

### Fix chosen + why
Option (a): **share the lane plan so the bus lists every lane ident**. A bus's
`inputs: [a, b, c]` already *sums* multiple track idents, so listing all voice
lanes is the natural, correct expression — `inputs: [t_1_0, t_1_1, t_1_2]`.
Option (b) (a summed `t_<id>` alias track) has no clean single-track syntax to
sum lanes, so (a) wins.

Rather than thread a map through the many bus call sites (incl.
`emit_preserved_region` for edited imported buses), `synthesize_bus` asks the
same question `emit` asks, via two extracted/added `Session` methods:
- `track_reuse_plan` — the Tier 1.1 reuse-path decision, **extracted** from the
  `emit` closure (no duplication; `emit` now delegates to it);
- `bus_input_idents(track_id, bpb)` — returns `[t_<id>]` for a mono / reuse /
  audio / group track (byte-identical to today) and `[t_<id>_0 … _{k-1}]` for a
  polyphonic legacy track, mirroring `track_note_events → allocate_voice_lanes`.

`synthesize_bus` `flat_map`s each input id through `bus_input_idents`. Mono
output is unchanged; poly buses (and any duck referencing them) now resolve.

### Tests
`bus_over_polyphonic_track_lists_all_lanes_and_renders` (3-note chord →
`inputs: [t_1_0, t_1_1, t_1_2]`, no bare `t_1`, parses + renders),
`duck_over_polyphonic_pad_renders` (duck { kick_bus → pad_bus } over a 3-note
chord pad parses with all idents resolved + renders non-silent),
`monophonic_bus_emit_unchanged` (regression: mono still `[t_1]`, no lanes),
`polyphonic_bus_survives_import` (import preserves the bus with all lane inputs
+ FX).

### Default-song swap — NOT done (deliberately)
Bug B makes a real `duck { trigger: kick_bus, target: pad_bus }` over the
polyphonic supersaw pad *emit and render* correctly — but the importer does
**not** merge the pad's voice lanes back into one track, so a poly-track bus
does not survive save → load → **save** (the re-emit dangles; see below). The
default song must round-trip cleanly (sprint 583 pins a re-import test), so
depending on a poly-track bus there would ship a fragile default. The
volume-automation pump stays until the importer lane-merge lands. This is the
"not clean → note it" branch of the task.

### SENSE — what still feels off in the emitter after these fixes
- **Importer lane-merge gap (surfaced by Bug B).** Emit is now correct, but the
  *importer* reconstructs each voice lane `t_<id>_<k>` as its own track (fresh
  numeric id) instead of merging them into one polyphonic track id `<id>`.
  Because emit regenerates idents from numeric ids (`t_1`, `t_2`, …) and the
  verbatim bus still references the old lane names, a **re-emit** of an imported
  poly-track bus dangles. The clean fix lives in `lace_import` (detect the
  `t_<n>_<k>` + `+`-summed-section shape, rebuild one poly track). This is what
  blocks the default-song duck swap. Strong follow-up candidate.
- **Two emit paths, two lane-ident helpers.** `lane_ident` (single-section) and
  `lane_ident_suffix` (segmented) encode the same mono-vs-poly rule twice.
  Bug B's lane-count knowledge lives in `emit`; a bus that needs it has to
  reconstruct it. The real fix is a single shared "lane plan" the whole emitter
  reads — candidate, not done here.
- **O(n) breakpoint pumps.** Automation/volume breakpoints emit one segment per
  point; long automation lanes blow up the `.lace`. Candidate.
- **Verbose loop-clip emit.** Looped clips expand every repetition inline
  instead of emitting a loop construct. Candidate.
- Duration quantization is now silent — a humanized 0.45 note becomes 0.453.
  Inaudible, but there's no UI signal that emit snapped. Probably fine; noting
  it.

---

## Sprint 584c — importer merges voice lanes (poly buses round-trip)

### The lane-merge CONTRACT relied on
The emitter's single-section legacy path (`session::lane_ident`) decomposes a
polyphonic track with numeric id `B` and `k` voice lanes into sibling tracks
`t_B_0, t_B_1, … t_B_{k-1}` — **same base id, contiguous lane suffix from 0** —
where:
1. every lane `plays` a lane pattern `p_B_i` over the **same** synth (one synth
   emitted per track; `synth_ident_for(t)` is shared across lanes);
2. all lanes are summed together (`t_B_0 + t_B_1 + …`) in the **same**
   section(s), so each lane owns one aligned clip per section the track appears
   in;
3. two *genuinely separate* tracks always get **distinct** base ids (`t_1`,
   `t_2`) — the emitter never reuses a base across tracks.

`lace_import::parse_voice_lane_name` reads the naming half; `merge_voice_lanes`
merges a group only when the whole contract holds: ≥2 lanes, contiguous suffixes
`0..n-1`, identical `instrument` + `source_synth` across lanes, and the
identical set of clip `(start_bar, length_bar)` slots. Anything else is left
untouched — so a hand-authored track that merely collides on the name shape, or
two same-instrument tracks (distinct base ids), never fuse.

### What it does
- Folds lanes `1..n` into lane 0 (union of notes per slot), drops the merged
  clips' `pattern_id` (a merged poly clip is no longer a shared-pattern instance
  → forces the emitter's legacy lane-split path, which re-derives the lanes),
  renames the survivor to bare `t_B`.
- Renumbers the surviving tracks to a gapless `1..N` so re-emit regenerates the
  canonical `t_1, t_2, …` idents in track order (what the lane-listing bus's
  verbatim source expects); remaps `group_id`, per-section `track_overrides`,
  and the lane→merged-id alias through the renumber.
- `build_buses` resolves a bus input that names a lane (`t_1_0`) through the
  alias to the single merged track id, deduping repeated lanes.

Idempotence argument: `allocate_voice_lanes` sorts events by `(start, length)`;
the union concatenation `lane0 ++ lane1 ++ …` re-sorts to the same order (ties
break lane0-first, matching the original assignment), so emit→import→emit
reproduces the same lanes.

### Tests (all green)
- `session::poly_bus_round_trips_idempotent` — chord-pad bus emit→import→emit
  **byte-identical**, exactly one merged `t_1` track (no `t_1_*` lanes left).
- `session::duck_over_chord_round_trips_idempotent` — full `duck { kick_bus →
  pad_bus }` over a 3-note chord pad; asserts the round-trip **fixed point**
  (`emit2 == emit3`) because a hand-built mono kick takes the lane path on the
  very first emit and the reuse path once imported (a pre-existing reuse-vs-lane
  asymmetry, unrelated to the merge); pad lanes + duck resolve.
- `lace_import::separate_same_instrument_tracks_do_not_merge` — two `s_1`-sharing
  tracks (`t_1`, `t_2`) stay two tracks.
- `polyphonic_bus_survives_import` — stale "re-emit dangles" NOTE replaced; the
  gap is closed.
- Full corpus round-trip harness + `cargo test` (both crates), `pnpm test`,
  `tsc --noEmit` all green.

---

## Sprint 584d — Copper Sunrise pumps on a real duck

### What changed
Swapped the ~112-breakpoint fake volume-automation pad pump for a REAL
`duck { trigger: kick_bus, target: pad_bus }` (kick bus → pad bus, −8 dB, 4 ms
attack, 190 ms release — the classic house pump at 124 BPM). Added `kick_bus`
(inputs `[t_1]`) and `pad_bus` (inputs `[t_3]`, poly → lists all 3 lanes on
emit). Removed the `pad_pump`/`pad_automation` breakpoints; set `pad.volume =
0.5` (the old pump's baseline) so dropping the automation doesn't double the pad
level. Kept the offbeat bass.

### Engine bug found + fixed (the real blocker)
Wiring the duck up rendered as a *silent no-op* — the pad wasn't ducked at all.
Root cause (bisected with the CLI `--analyze-json` and a `DUCK_DEBUG` probe): a
**named synth whose body is a bare drum generator** — `synth s_1 { out =
kick(0.9) }`, which is exactly what the DAW emits for every drum track —
evaluates the closure to a `Value::DrumSynth`, but `setup_synth_voices` handled
only `Signal`/`Sample` results and **dropped the DrumSynth on the floor**: no
voice pool, no InjectableNode, no bus wiring. The kick still made sound (direct
VoiceManager path) but was never wired into `kick_bus`, so the duck's trigger
read pure silence. Inline `kick(0.9) plays …` worked (it hits the DrumSynth
branch in `setup_track` directly), which is why the minimal repros passed until
one used a named synth over a poly pad — i.e. every DAW-emitted drum-triggered
pump was broken.

Fix (`src/vm/dispatch.rs`): `setup_synth_voices` now returns the resolved
`DrumSynthParams` when the closure yields a `DrumSynth`; `setup_track` routes
that track through the same InjectableNode + bus-wiring + VoiceManager path as
an inline drum (and adopts the drum's waveform/adsr/pitch-env for scheduling).
Regression test `tests/audio_integration.rs::
named_synth_drum_bus_triggers_sidechain_duck` renders with/without the duck and
asserts the pad is attenuated.

### Verification
- `project::default_song_duck_pumps_the_pad_audibly`: renders Copper Sunrise
  with vs without the duck; kick-window energy is lower WITH the duck (kick is
  identical in both, so the delta is the pad ducking). Green.
- Default song emits, renders peak 0.60 (−4.4 dBFS, 0% clipping), re-imports
  cleanly (the three sprint-583 pinned tests still pass — none asserted the fake
  pump, so none needed changing).
- Re-rendered `daw/tmp/default_song.wav` (31.4 s, peak −4.4 dBFS).
- `cargo test` (both crates), `pnpm test`, `tsc --noEmit` all green.
