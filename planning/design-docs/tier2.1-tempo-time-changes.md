# Tier 2.1 — Mid-song tempo + time changes

Status: implemented (DAW sprint 510). Severity: **critical**. Part of the
`lossless-shared-model` arc (Tier 2.1).

## Problem

`Session` held a single initial `bpm: f64` and `time_signature: (u8, u8)`. The
importer (`lace_import.rs`) read only the FIRST `ctx tempo` / `ctx time` it saw
before the first section ref and DROPPED every mid-song change. The emitter
emitted one `ctx tempo = BPM` inside a single `section main`.

So `examples/sketches/05_switchback.lace` — whose entire concept is a 72→144 BPM
flip halfway through ("the flip IS the song") — collapsed to a flat 72 BPM on
import, and a UI round trip could never restore the flip. This is the deferred
Phase-0 gap: the mid-song `ctx tempo = 144` lives *inside* the `song { … }`
block, interleaved with the bare section refs, not at top level — so Phase 0's
top-level preserved-region passthrough never saw it.

## Runtime ground truth (verified, not assumed)

`src/vm/dispatch.rs`:

- `MakeSection` reads `ctx tempo` / `ctx time` off the context stack and stores
  them on `SectionValue { tempo: Option<Value>, time_sig: Option<(u8,u8)> }`. So
  a `section foo { ctx tempo = 144  … }` carries its own tempo.
- `play_song` walks sections tracking an absolute `current_sample` cursor (NOT a
  beat cursor) precisely so "per-section tempo changes don't corrupt
  cross-section scheduling offsets" (its own comment).
- `play_section` applies `section.tempo` (and `time_sig`), schedules the
  section's tracks at the sample cursor, advances the cursor by the section's
  real sample extent, then restores the previous tempo.

Spike (a 2-section program, seg0 @72 + seg1 @144, one bar each) rendered to
~5.1 s = 3.33 s (1 bar @72) + 1.67 s (1 bar @144), NOT ~6.67 s. **Per-section
`ctx tempo` is honoured and cross-section timing is correct.** That fixes the
emitter strategy: a tempo segment is a *section* with its own `ctx tempo` in its
body. No runtime change needed.

## Model

```rust
pub struct Session {
    pub bpm: f64,                       // tempo at bar 0
    pub time_signature: (u8, u8),       // time sig at bar 0
    #[serde(default)]
    pub tempo_changes: Vec<TempoChange>,// subsequent changes, by bar
    …
}

pub struct TempoChange {
    pub bar: f64,                       // 0-based bar where this takes effect
    pub bpm: f64,                       // BPM from this bar on
    #[serde(default)]
    pub time_signature: Option<(u8, u8)>, // time-sig change here, if any
}
```

- `bar` is 0-based, matching `Clip.start_bars` and `Marker.bar`.
- The *initial* `bpm` / `time_signature` remain the bar-0 values; `tempo_changes`
  holds only the later changes. A `ctx tempo = X` with no accompanying `ctx time`
  leaves `time_signature: None` (the bar-0 time sig stays in force); a lone
  `ctx time` change emits a `TempoChange` carrying the *current* bpm so the
  segment's tempo line is still well-formed.
- `#[serde(default)]` ⇒ older `.lvld` files (no field) load with an empty vec.
- Changes are kept sorted by `bar`, deduped so at most one change per bar
  (a later one at the same bar wins — matches "last writer at this bar").

## Importer

`lace_import.rs` already computes `current_bars` as it lays out sections in song
order (Pass 3). The change:

1. The song-order flattener gains a new entry variant
   `SongOrderEntry::TempoChange { bpm, time_sig }` so a `ctx` interleaved with the
   section refs in `song.body.sections` (switchback's shape) survives into the
   ordered walk instead of being `break`-ed away.
2. The leading-ctx scan still seeds bar-0 `bpm` / `time_signature` (first
   occurrence per key, exactly as before — that part was correct).
3. During the Pass-3 walk, when we reach a `TempoChange` entry we record it at the
   *current* `current_bars` (the bar the next section will start on). Successive
   sections then run at that tempo.
4. A change whose bpm+time-sig equals the currently-in-force values is skipped
   (no-op), so a redundant `ctx tempo = BPM` re-statement doesn't manufacture a
   spurious entry.

`structure { … }`-form songs (neon_heartbeat) can also interleave ctx; the
`flatten_song_expr` path forwards `Item::Ctx`/`Expr` ctx the same way. (In
practice neon_heartbeat has no mid-song change, so its `tempo_changes` is empty
and its round trip is unchanged.)

## Emitter

`session.rs::emit`. When `tempo_changes` is empty, behaviour is **byte-for-byte
unchanged**: one `ctx tempo = BPM`, one `section main`, `structure { main }`.

When non-empty, the song timeline `[0, max_bars)` is partitioned into contiguous
*tempo segments* at the change bars (0, c1.bar, c2.bar, …, max_bars). For each
segment we emit:

```
section seg_<k> {
  ctx tempo = <bpm of this segment>
  ctx time  = <num>/<denom of this segment>
  <track lines, each sliced to this segment's bar range>
}
```

and the song body lists the segments in order (bare refs, the shape both the
sketches and the runtime accept).

The per-track section line for a segment references the same generated
pattern/lane tracks as today, but the *play span* is the segment's own bar
length, and the lane's pattern is sliced to the segment window. To keep the
note-placement math correct under a variable tempo we exploit the runtime's
sample-domain cursor: a track's notes are positioned **relative to the segment
start in beats**, and the segment runs at its own tempo, so a note at absolute
bar B in segment `[s, e)` is emitted at `(B - s)` bars into the segment. Bar
boundaries do not move (a change only alters seconds-per-bar, never which beat a
bar starts on), so the slice is a clean partition of each track's events by
absolute bar.

Implementation: the existing whole-song lane/`NoteEvent` machinery is reused, but
events are bucketed into segments by absolute beat before building patterns, and
each segment emits its own `pattern`/`track`/`section`. Reuse-path (Tier 1.1)
tracks fall back to the legacy lane path **only when** the session has tempo
changes (a pattern instance that straddles a tempo boundary can't be a single
shared-pattern reference); with no tempo changes the reuse path is untouched.

## Round-trip evidence (switchback)

- Import captures `bpm == 72`, `tempo_changes == [TempoChange { bar: 8, bpm: 144,
  … }]` (the flip lands at bar 8 — four ballad sections of 2 bars each).
- Emit produces two `ctx tempo` lines (`= BPM` for the ballad segment, `= 144`
  for the DnB segment) across two segment-sections.
- Reparse + render stays non-silent; the rendered song's total seconds reflect
  the 144 BPM second half (the DnB half is compressed vs a flat-72 render).

## What the frontend (TS) needs (out of scope here, enumerated)

- A read of `session.tempo_changes` to draw tempo markers / a tempo lane on the
  ruler (each at `bar`, showing `bpm` and optional time-sig).
- Edit gestures: add a change at a bar, drag to move `bar`, edit `bpm`, edit/clear
  `time_signature`; delete a change. Keep the vec sorted by `bar`; forbid a change
  at bar 0 (that's the static `bpm`/`time_signature`).
- The arrangement's bar→pixel and bar→seconds mapping must become piecewise
  (segments at different tempos have different seconds-per-bar) for an accurate
  playhead and waveform overlay. Today the UI assumes one tempo.
- Interaction with Tier 2.2 (per-section transforms): once sections become a
  first-class stored entity, a `TempoChange` is naturally a property of a section
  boundary. For now `tempo_changes` is a flat sidecar timeline on `Session`,
  deliberately independent of how sections are stored, so 2.2 can later subsume
  it without a data migration (the bar positions are stable).
