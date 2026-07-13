//! Count-in for recording (sprint 569). A singer wants a bar or two of
//! metronome before capture begins. The pure math here (bars → beats →
//! seconds, and the countdown label) is unit-tested; `scheduleCountInClicks`
//! synthesises the clicks with the Web Audio API so a count-in is audible even
//! when the transport metronome ("Metro") is off — that's the whole point of a
//! count-in.

/** Allowed count-in lengths, in bars. `0` = off. */
export type CountInBars = 0 | 1 | 2;

/** Total beats in a count-in of `bars` bars in the current time signature. */
export function countInBeats(bars: number, beatsPerBar: number): number {
  return Math.max(0, bars) * Math.max(0, beatsPerBar);
}

/** Wall-clock length of the count-in in seconds, at the session tempo. This is
 *  exactly what the backend trims off the front of the capture, so the two must
 *  agree — keep the arithmetic identical (beats × 60 / bpm). */
export function countInSeconds(
  bars: number,
  beatsPerBar: number,
  bpm: number,
): number {
  if (bpm <= 0) return 0;
  return (countInBeats(bars, beatsPerBar) * 60) / bpm;
}

/** Countdown label for the recording indicator during the count-in, in the
 *  familiar `bar.beat` form but *counting down* to the take. Given how many
 *  count-in beats have elapsed, returns the bar and beat still to go, e.g. a
 *  2-bar 4/4 count-in reads "2.1" → "2.2" → … → "1.4" → (then capture starts).
 *  Returns `null` once the count-in is complete. */
export function countInLabel(
  elapsedBeats: number,
  bars: number,
  beatsPerBar: number,
): string | null {
  const total = countInBeats(bars, beatsPerBar);
  if (beatsPerBar <= 0 || total <= 0) return null;
  const done = Math.floor(Math.max(0, elapsedBeats));
  if (done >= total) return null;
  const remaining = total - done; // beats still to play, 1..total
  const bar = Math.ceil(remaining / beatsPerBar); // counts down: 2, 1
  const beat = ((done % beatsPerBar) + beatsPerBar) % beatsPerBar; // 0-based
  return `${bar}.${beat + 1}`;
}

/** Schedule the count-in clicks on `ctx`, one per beat, accenting the first
 *  beat of each bar (higher pitch, matching the engine metronome's C6/C5). A
 *  short pitched blip with a fast decay — enough to count against, not a
 *  sample. `volume` is linear 0..~1.5 (the session metronome volume). Returns
 *  the number of clicks scheduled. Not unit-tested (needs an AudioContext); the
 *  timing math it relies on lives in the pure helpers above. */
export function scheduleCountInClicks(
  ctx: AudioContext,
  bars: number,
  beatsPerBar: number,
  bpm: number,
  volume: number,
): number {
  const beats = countInBeats(bars, beatsPerBar);
  if (beats <= 0 || bpm <= 0) return 0;
  const secPerBeat = 60 / bpm;
  const gain = Math.max(0, volume);
  for (let i = 0; i < beats; i++) {
    const t = ctx.currentTime + i * secPerBeat;
    const accent = i % beatsPerBar === 0;
    const osc = ctx.createOscillator();
    const env = ctx.createGain();
    osc.frequency.value = accent ? 1567.98 : 783.99; // ~G6 accent / G5 click
    // Fast percussive envelope: near-instant attack, ~60ms decay.
    env.gain.setValueAtTime(0, t);
    env.gain.linearRampToValueAtTime(gain, t + 0.001);
    env.gain.exponentialRampToValueAtTime(0.0001, t + 0.06);
    osc.connect(env).connect(ctx.destination);
    osc.start(t);
    osc.stop(t + 0.07);
  }
  return beats;
}
