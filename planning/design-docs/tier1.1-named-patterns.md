# Tier 1.1 — Named, reusable patterns (implementation design)

> Status: implemented in DAW sprint 506. Builds directly on Phase 0
> (`phase0-preserved-regions.md`). Frontend "edit-once-update-all" UI is **out
> of scope** here; the backend model fully supports it and the closing section
> enumerates what the frontend needs.

## Problem

The importer FLATTENS every pattern into a per-clip note list
(`lace_import.rs` pass 3). A motif reused N times (the same `track` referenced
in N sections, or the same `pattern` played by several tracks) becomes N
*independent* copies of the notes. The structural reuse the language exists to
express is destroyed on import, and "edit once, update all instances" is
impossible. See `lossless-shared-model.md` lines 20–22, 80–87.

Symmetrically, the emitter regenerates a throwaway per-lane pattern for *every*
track and never shares a `pattern` decl across clips.

## The shape of reuse in `.lace`

A `.lace` `pattern NAME = { … }` is a named, reusable note container. A `track`
binds a synth to **one** pattern. A `section` references tracks. The same
musical content is reused when:

1. the same `track` (hence the same pattern) appears in several `section`s
   (`bass_track` in `northern_light` → verse×2 + chorus×3 = 5 clips), or
2. the same `pattern` is played by several different `track`s.

Either way the unit of reuse is the **pattern declaration**. So the Session
gets a first-class `Pattern` entity keyed 1:1 to a `.lace` `pattern` decl, and
every DAW clip that was built from that pattern references it by id.

## Model

### `Pattern` entity on `Session`

```rust
pub struct Pattern {
    pub id: u32,
    /// Original `.lace` `pattern <name>` identifier (Phase-0-style identifier
    /// preservation). `None` for UI-authored patterns → emitter falls back to
    /// `pat_<id>`.
    pub source_name: Option<String>,
    /// The shared note content, positioned relative to the pattern start
    /// (beats). Polyphony is expressed directly (overlapping/simultaneous
    /// notes) — Lovelace patterns are natively polyphonic.
    pub notes: Vec<Note>,
    /// Pattern length in beats (the content's musical length, snapped to the
    /// grid by the importer). Drives the emitted trailing rest and the clip's
    /// default span.
    pub length_beats: f64,
}
```

`Session.patterns: Vec<Pattern>` with `#[serde(default)]`.

### `pattern_id` on `Clip`

```rust
#[serde(default)]
pub pattern_id: Option<u32>,
```

- `Some(id)` → this clip is an *instance* of the shared pattern. Its notes are
  defined by `Session.patterns[id]`, not by its own `notes` field.
- `None` → a standalone clip whose `notes` field is authoritative (every
  existing `.lvld` project and UI-authored clip — full backward compat).

The clip keeps its `notes` field populated **as a denormalised cache** even when
`pattern_id` is set: the importer fills it with the same expanded notes so that
(a) older readers, the MIDI exporter, and the golden harness's semantic grade
keep working unchanged, and (b) the emitter and any not-yet-pattern-aware code
path has a correct fallback. The source of truth when `pattern_id` is set is the
`Pattern`; the cache must be kept in sync by whoever edits.

### How an edited clip relates to its pattern — the model

**Reference + detach-on-divergence, with per-clip transpose kept as an
overlay.** The simplest model that makes edit-once-update-all real:

- A clip with `pattern_id = Some(p)` shares `Session.patterns[p].notes`. Editing
  the *pattern* (the future frontend "edit pattern" action) updates the
  `Pattern.notes`, and every clip with that `pattern_id` re-derives its notes →
  edit-once-update-all.
- The existing per-clip overlays — `transpose`, `gain`, `fade_*`, `loop_clip`,
  `muted` — stay on the `Clip` and compose *on top of* the shared pattern at
  emit/playback time (exactly as they already compose on top of `Clip.notes`).
  So two instances of `bass_line` can sit a fifth apart via `Clip.transpose`
  while still sharing one editable pattern. These are non-destructive overlays,
  not edits to the shared notes.
- A destructive per-instance note edit (move/add/delete a note in *one* clip
  only) is a **detach**: the frontend clears `pattern_id` and the clip keeps its
  own `notes`. This is the standard DAW "make unique" gesture. The backend
  needs no special support beyond `pattern_id = None`.

This is the minimal model: shared notes + non-destructive per-clip overlays +
detach. No per-clip "note override map" (rejected: complects the clip with a
diff format and makes reuse semantics murky). No copy-on-write tracking
(rejected: the detach gesture is explicit and user-driven).

## The voice-lane decision (the hard part)

Today's emitter does *voice-lane splitting*: it flattens a whole track's clip
timeline into one event stream and greedily colours it into N monophonic lanes
(`allocate_voice_lanes`), emitting one `pattern`+`track` per lane summed with
`+` in a single `section main`. This is why a chord becomes several lanes.

**Decision: lane-splitting stays a per-track *emitter* concern for the
unshared/legacy path; the shared `Pattern` is emitted as a single, natively
polyphonic pattern body and is NOT lane-split.**

Rationale:

- Lovelace patterns are polyphonic at the source level — chords `[A B C]:d` and
  overlapping notes render as real polyphony without any lane decomposition.
  Lane-splitting was an *emitter implementation detail* the DAW chose because it
  flattens an arbitrary multi-clip track timeline (looped clips, overlapping
  clips at arbitrary bar offsets) into monophonic Lovelace sequences. It was
  never a Lovelace requirement.
- A shared `Pattern` is a single, self-contained musical cell positioned
  relative to its own start. We can emit it once as a polyphonic pattern body
  (`pattern bass_line = { … }`) — grouping notes that start together as chords
  and emitting an overlapping non-chord pair via a parallel group — and have a
  track play it directly. Splitting it into lanes would *destroy* the 1:1
  pattern identity we are trying to preserve (you cannot share "lane 0 of
  bass_line" across sections meaningfully).
- Therefore lane-splitting moves *off* the shared pattern and stays only on the
  legacy whole-track-timeline path (clips with no `pattern_id`), which is
  unchanged. New code emits shared patterns whole.

### Emitter strategy (two paths, chosen per track)

For each non-group track, classify it:

- **Pattern-reuse path** — the track's clips all carry a `pattern_id`, each clip
  occupies its own bar span, and no two clips overlap in time (the normal
  imported-sketch shape: one clip per section appearance). Emit each *distinct*
  referenced `Pattern` once as `pattern <name> = { <polyphonic body> }`; emit a
  `track` per (track, pattern) binding that plays it; place the clips into the
  song structure by their bar position. A pattern referenced by K clips emits
  **one** `pattern` decl and is played K times.
- **Legacy / complex path** — any track with overlapping clips, looped clips,
  per-clip transpose that can't be folded, or clips without `pattern_id`. Fall
  back to the existing whole-track flatten + lane-split + single `section main`
  emitter, byte-for-byte unchanged. This keeps every existing test green and
  handles the arbitrary-arrangement cases the shared-pattern path intentionally
  doesn't.

To keep this sprint bounded and the 133 existing tests green, the emitter keeps
**one `section main`** spanning the whole song even on the reuse path (true
per-section emission is Tier 2.2, "per-section storage"). The reuse guarantee we
deliver now is the one the task asks for and the one that unblocks the frontend:
**the shared `Pattern` is declared once and referenced N times**, with correct
polyphonic playback, rather than copied N times. Placing each reference at its
clip's bar offset inside the single section preserves note timing.

Concretely, on the reuse path a track with clips referencing patterns
`P` (at bar 0 and bar 8) and `Q` (at bar 4) emits:

```
pattern bass_line = { E2:4 >> C2:4 >> A1:4 >> B1:4 }   // ONCE
...
track t_6 { Sub plays (r:0bars >> bass_line >> r:4bars >> bass_line) ... }
```

i.e. the *same* `bass_line` ident appears multiple times in the track's play
expression, sequenced with rests to land each instance at its clip's bar — one
decl, N references. Polyphonic patterns (chords) need no lane split: the chord
notation carries the polyphony.

### Pattern-body representability (grammar constraint we hit)

`.lace` pattern bodies are *flat*: `>>` sequences elements, `[A B C]:d` is a
chord (simultaneous notes, same length), `+` layers, and there are **no
parentheses** inside a pattern body (verified empirically — `(r:2 >> E4:2)`
fails to parse). So genuine overlapping-but-not-chord polyphony in one decl
would need bare `+` with fragile precedence.

To stay bounded and correct, the reuse path qualifies a pattern only when its
note content is **flat-representable**: a sequence (with rests) of single notes
and *chords*, where a "chord" is a set of notes that start at the same beat and
share the same length. This covers every reused pattern in the sketches
(`bass_line`, `kick_ballad` are monophonic; `chords_verse`/`chords_chorus` are
pure chords). A pattern that needs true multi-lane layering (overlapping notes
of unequal length) is **not** flat-representable; the whole owning track then
falls back to the legacy whole-track lane-split emitter — correct playback, just
not shared. This is the conservative line: share where the grammar lets us
express one decl cleanly, fall back otherwise.

## Importer changes

1. Lazy materialisation (`pattern_id_for`): build a `Pattern` per `.lace`
   `pattern` decl **the first time it is referenced** (keyed by pattern name →
   id), expanding its RAW elements once. Carry `source_name`.
2. Pass 3: when a section reference resolves to (track, pattern), look up (or
   create) the shared `Pattern` id and set `clip.pattern_id`. Still fill
   `clip.notes` with the expanded notes (the cache) so semantic grading and MIDI
   export are unchanged. A pattern reused across 5 sections → 1 `Pattern` + 5
   clips that all carry the same `pattern_id`. The clip detaches
   (`pattern_id = None`) only when a per-reference transform changed the notes.
3. Patterns never referenced by any played track are not materialised (dead
   weight; the preserved-region machinery is for non-representable constructs,
   not unused patterns).
4. **Round-trip closure (`flatten_pattern_sequence`)**: the reuse emitter writes
   a track as `Synth plays gap_a >> p >> p >> gap_b >> p` (a `>>`-sequence of
   pattern refs). The importer now flattens that sequence: each note-bearing
   ref becomes its own clip (re-sharing the same `Pattern` id), each rest-only
   `gap_*` ref advances the cursor. This is what makes import → emit → re-import
   preserve both the notes AND the reuse, closing the verification spine. The
   plain single-pattern sketch form (`Synth plays p`) is the 1-segment case and
   imports exactly as before.

## Round-trip / harness

Extend the golden harness with a `harness_pattern_reuse_survives` test:

- Import `01_northern_light.lace`; assert `bass_line` maps to ONE `Pattern`, and
  the bass track's 5 clips all share that one `pattern_id`.
- Emit; assert the emitted `.lace` declares that pattern's body **once** and
  references it **multiple** times (declared-once + referenced-N-times).
- Keep `harness_note_content_is_semantically_stable` green (note multiset
  preserved) — reuse must not change the music.
- `05_switchback.lace` likewise reuses patterns across sections.

## Consequences

- Enables: the frontend can implement edit-once-update-all by editing a
  `Pattern` and re-deriving every referencing clip's notes; "make unique" is a
  `pattern_id = None` detach.
- Constrains: the reuse emitter path requires non-overlapping, non-looped clips;
  anything else stays on the legacy lane-split path (correct, just not shared).
  True per-section `.lace` emission is deferred to Tier 2.2.
- Backward compatible: `patterns` and `pattern_id` are `#[serde(default)]`;
  older `.lvld` projects load with no patterns and every clip standalone.
