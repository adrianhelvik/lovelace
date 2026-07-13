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
