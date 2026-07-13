# Lovelace DAW — Sprint 568: Audio clips survive the tempo map

Sprints 536–541 gave the DAW true audio clips (`sample x = …; x at beat(n)`),
and sprints 563–566 grew them up — edge-trim, stereo, the owning track's channel
strip, and the FX rack — all serialised onto the placement. But every one of
those sprints carried the same asterisk: **only the flat, single-tempo emit path
placed audio clips.** The moment a session had a tempo map — a mid-song `ctx
tempo` change, or a per-section transform override — the emitter switched to the
*segmented* path (`emit_segmented`), and that path never emitted the clips. A
vocal take on a session with two tempi silently vanished from the exported
`.lace`: no `sample` decl, no `at beat`, no sound.

There was a second, quieter bug hiding behind the first. Even where a clip *was*
placed, `at beat(n)` is scheduled at a single tempo: the runtime's
`prepare_scheduled_oneshots(song.tempo)` converted every one-shot's beat to
samples at the song's **base** tempo, ignoring the tempo map entirely. A clip at
bar 2 in a song that slows from 120 to 60 BPM at bar 1 landed at the wrong
wall-clock time — 4.0 s (beat 8 at 120 BPM) instead of the 6.0 s the tempo map
dictates.

This sprint closes both: the segmented path now places clips (with the full
strip + FX chain, at the correct musical position), and the runtime maps each
one-shot beat through the section tempo map so it lands at the right sample —
which also makes hand-authored `x at beat(n)` correct under a tempo change.

## Behaviour

- A session with a tempo map (or per-section overrides) emits its audio clips —
  `sample clip_N = <expr>` decls plus `(clip_N |> fx… |> volume(..) |> pan(..))
  at beat(B)` placements — exactly as the flat path does. Clips are no longer
  dropped on this path.
- Each clip is placed at its **song-absolute musical beat** `start_bars *
  beats_per_bar`. The runtime maps that beat through the per-section tempo map,
  so a clip after a tempo change onsets at the wall-clock time the map dictates.
- The strip rides on the placement identically to the flat path: FX rack inserts
  first, then a non-unity volume, then a non-centre pan. A bare clip (unity
  volume, centre pan, no rack) emits the bare `clip_N at beat(B)`.
- Import reconstructs a segmented-emit clip's position, trim, volume, pan, and FX
  rack unchanged — the same `match_sample_placement` path both emitters feed. The
  round trip is idempotent.
- Hand-authored `x at beat(n)` in a multi-tempo song is now correct too: the beat
  is a song-absolute musical beat, mapped through the tempo map at play time. A
  song with no tempo map is unaffected (the timeline is linear at the song
  tempo, reproducing the pre-568 behaviour bit-for-bit).

## Design notes

### The runtime maps the beat, not the emitter

Two corrections were possible: adjust the emitted `at beat` value so wall-clock
placement comes out right at the single song tempo, or teach the runtime to
consult the tempo map. We took the runtime fix, for three reasons:

1. **It makes hand-authored code correct.** `x at beat(16)` in a song that
   changes tempo mid-flight should mean "musical beat 16", and now does. An
   emit-side fudge would leave the language itself wrong and only paper over the
   DAW's own exports.
2. **The tempo map is available at the right moment.** The `Schedule` opcode
   (where `at beat` is recorded) runs before the song plays, so it has no tempo
   map — but `play_song` calls `prepare_scheduled_oneshots` *after* walking the
   sections, when the full section timeline is known. That is exactly where the
   mapping belongs.
3. **Emit and import stay trivial.** The emitted beat is `start_bars *
   beats_per_bar` — the same formula the flat path uses — and import reads it
   back as `beats / beats_per_bar`, unchanged. No inverse-tempo-map arithmetic on
   either side, no second code path to drift.

`play_song` now accumulates a `Vec<SectionTiming>` as it walks the sections: each
records the section's start beat (musical, at the song's constant meter), its
tempo-agnostic start sample, and the tempo in force. Beat-length per section is
`dur_samples / samples_per_beat(section_tempo)`, so the beat cursor advances
correctly across a tempo change. `prepare_scheduled_oneshots_mapped(&timeline,
fallback_tempo)` places each one-shot's beat in the last section whose
`start_beat ≤ beat`, converting the in-section beats at that section's tempo. The
old `prepare_scheduled_oneshots(tempo)` is now `mapped(&[], tempo)` — an empty
timeline reproduces the single-tempo behaviour exactly, so existing songs and
tests are untouched.

Because a section whose body is *only* one-shot placements would otherwise
trigger play_section's "no note tracks → fall back to 4 bars" duration path
(corrupting the start position of every later segment), the segmented emitter
keeps a silent `:bars` spacer track in any segment with no note lines — even when
it carries placements — so the segment's length, and thus the whole timeline,
stays true.

### Emit: one shared placement builder for both paths

The flat path's clip-emission loop (dedup `sample` decls, build the `|> fx… |>
volume |> pan` strip chain, format the placement) was lifted into
`Session::build_audio_clip_placements`, which returns the deduped decls and a
`(start_bars, placement_expr)` per clip. Both `emit` (flat) and `emit_segmented`
call it; each formats `expr at beat(start_bars * beats_per_bar)`. The segmented
path emits the `sample` decls after its synths and routes each placement into the
segment section whose bar range contains the clip's start. The flat path's output
is byte-identical to before the refactor (`start_bars * beats_per_bar` is the
same `start_beats` it computed inline). The strip is resolved from the
track-level fader / FX rack (the `ClipStrip` model is track-level) — a per-section
volume/pan override is not folded onto a clip; that would be a further
enhancement.

### Import: nothing to change

The importer already matches `<sample> at beat(n)` inside any section body and
records `start_bars = beats / beats_per_bar` (song-absolute). That path was
dormant on segmented files only because the emitter never wrote the placements;
now that it does, import reconstructs the clips with no change — and because the
emitted beat is the true musical beat, `beats / beats_per_bar` is the correct bar.

## Tests

Emit + round trip + idempotence (`daw/src-tauri/src/session.rs`):
`segmented_emit_places_audio_clips_round_trips_and_is_idempotent` — a pure-audio
clip at bar 2 on a session with a 120→60 tempo change at bar 1 emits via the
segmented path with `ctx tempo = 60`, the `sample clip_0` decl, `at beat(8)`, and
the `|> volume(0.5)` strip; it parses and renders; import restores the clip's
position (bar 2), strip (volume 0.5), and the tempo change; re-emit keeps the
placement and strip.

End-to-end sample offset (`daw/src-tauri/src/session.rs`):
`clip_after_tempo_change_starts_at_correct_sample_offset` — the same clip, rendered
through the real runtime, onsets at 6.0 s (the tempo-map wall-clock: 1 bar @120 +
1 bar @60) within 50 ms, proving the runtime maps the beat through the tempo map
rather than the pre-568 song-base-tempo 4.0 s.

`cargo test` (workspace + `lovelace-daw`, 193 tests), `pnpm test` (101), and
`tsc --noEmit` in `daw/` all pass.
