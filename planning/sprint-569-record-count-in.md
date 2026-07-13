# Lovelace DAW — Sprint 569: Record count-in

Sprint 567 let a singer arm a track and punch in: hit Record, playback
starts, sing, hit Record again, the take lands as an audio clip. But
capture began the instant you clicked — no run-up. A vocalist coming in
on beat 1 had no tempo reference and nothing to breathe against.

This sprint adds a **count-in**: 1 (default) or 2 bars of metronome before
capture begins. The clicks sound even when the transport metronome
("Metro") is off — that's the whole point of a count-in — and the take is
trimmed so it starts sample-accurately on the downbeat, exactly where the
clip is placed.

## Behaviour

- **Setting** lives on the Record button's right-click context menu:
  *Count-in: None / 1 bar / 2 bars* (a check marks the current choice).
  This sits with the other transport controls and mirrors the BPM button's
  right-click menu pattern. Default is 1 bar.
- **Pressing Record** (from a standstill) with count-in enabled:
  1. The input stream opens immediately (see "Honest timing" below).
  2. The metronome counts in for the chosen bars — a pitched blip per
     beat, accenting the first beat of each bar (G6/G5, echoing the engine
     metronome's C6/C5), at the session tempo and the session's metronome
     volume. Forced audible regardless of the Metro toggle.
  3. The Record button turns copper and shows a **countdown** in `−bar.beat`
     form — a 2-bar 4/4 count-in reads `−2.1 → −2.2 → … → −1.4`. This is
     visually distinct from the red live-capture state.
  4. At the boundary the copper flips to red, transport playback starts at
     the target beat (punch-in), and the elapsed `m:ss` timer runs.
- **Already playing?** A count-in only makes sense from a standstill, so if
  the transport is already rolling we skip it and ride the current
  position (unchanged sprint-567 punch-in).
- **Cancelling**: hitting Record *during* the count-in aborts it — the
  clicks stop and the in-flight capture is discarded without placing a
  clip.

## Honest timing

The task's two options were "trim the count-in off the captured audio" or
"delay capture start". Sprint 567's recorder timestamps the take's
*musical* start (`start_beat`, passed from the frontend) and places the
clip there; it does not correlate wall-clock capture-start with the
transport clock. So **delaying** capture start would just move the same
untracked gap around — there's no clock the delay is measured against.

We chose to **trim**. The input stream opens at the *start* of the
count-in, so it is already running (past its build/startup transient)
before the downbeat arrives. On stop, the backend drops exactly
`round(count_in_secs × sample_rate)` frames off the front of the buffer.
Because the count-in duration is derived identically on both sides —
`beats × 60 / bpm` — the trimmed buffer begins on the boundary to the
sample. The clip is still placed at `start_beat`, unchanged.

This inherits sprint 567's honesty boundary: we do **not** compensate for
round-trip I/O latency (the `latency_hint_ms` hook is still the place for
that). The count-in trim is orthogonal to it.

### Why open the stream early rather than at the boundary

Opening a cpal input stream has a startup transient (device warm-up, first
callbacks). Opening it at the top of the count-in means those first
seconds — which we discard anyway — absorb the transient, so the retained
audio is already flowing steadily by beat 1.

## Implementation

### Backend — `src-tauri/src/recording.rs`, `lib.rs`

- `Recorder::start(start_beat, count_in_secs)` stores `count_in_secs` on the
  in-flight `Active`.
- `count_in_trim_samples(count_in_secs, sample_rate, channels)` — pure,
  unit-tested: `round(secs × rate)` frames × channels, guarding zero/negative
  inputs.
- `stop` drops that many leading interleaved samples (clamped to the buffer
  length, in case capture stopped before the boundary) before writing the
  WAV and computing `duration_secs`. Everything downstream is unchanged.
- `start_recording` gains an optional `count_in_secs` command arg
  (`None` → 0.0, so old callers are unaffected).

### Frontend — `countIn.ts` (new), `App.tsx`, `TransportBar.tsx`

- `countIn.ts` holds the pure math (`countInBeats`, `countInSeconds`,
  `countInLabel`) — the seconds formula is deliberately identical to the
  backend trim — plus `scheduleCountInClicks`, which synthesises the clicks
  with the Web Audio API (a self-contained AudioContext, so it's audible
  independently of the render pipeline and the Metro toggle).
- `App.tsx`: `countInBars` / `countingIn` / `countInText` signals;
  `handleToggleRecord` now branches into `beginCountIn` (schedule clicks →
  tick the countdown → on completion `beginCapture`) or straight to
  `beginCapture`; a `teardownCountIn` cleanup closes the AudioContext and
  clears the timers (and runs on unmount / cancel).
- `TransportBar.tsx`: the count-in context menu on the Record button, the
  copper `−bar.beat` countdown, and the `transport-button-countin` state.
- `styles.css`: `transport-button-countin` — a copper wash with a faster
  pulse, distinct from the red `transport-button-recording`.

## Tests

- **`recording.rs`** (Rust): `count_in_trim_is_sample_accurate` (2 s @ 48k
  stereo, 0.5 s @ 44.1k mono, and a rounding case) and
  `count_in_trim_zero_cases` (off / negative / degenerate format trim
  nothing, no panic).
- **`countIn.test.ts`** (Vitest): `countInBeats` (bars × bpb, clamps),
  `countInSeconds` (4/4 & 3/4 at several tempos, and an exact-equality check
  that it matches `beats × 60 / bpm` so it can't drift from the backend
  trim), and `countInLabel` (the full `−2.1 … −1.4` countdown sequence, the
  1-bar case, and the null-at-completion / no-count-in cases).

`cargo test` (195 pass), `pnpm test` (111 pass), and `tsc --noEmit`
(clean) all green.

### Manual verification (needs a real mic — can't run headless)

1. `pnpm tauri dev` in `daw/`; arm an audio track (header menu).
2. Right-click the Record button → confirm the *Count-in* menu with the
   current choice checked. Leave it at 1 bar.
3. With Metro **off** and the transport stopped, hit Record. Confirm:
   - you hear one bar of clicks (accented downbeat), even though Metro is
     off;
   - the button is copper and counts `−1.1 → −1.4`;
   - at the downbeat it turns red, playback starts, the `m:ss` timer runs.
4. Sing, then hit Record again. Confirm the clip lands on the armed track
   and its audio starts on the downbeat (no count-in bleed at the front —
   the trim removed it). Play it back against the grid.
5. Set count-in to 2 bars and repeat; confirm two bars of clicks and the
   `−2.1 … −1.4` countdown.
6. Hit Record during the count-in → confirm it cancels cleanly (clicks
   stop, no clip placed).
7. While already playing, hit Record → confirm no count-in (immediate
   punch-in, unchanged from sprint 567).
</content>
