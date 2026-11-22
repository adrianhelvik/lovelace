/**
 * What the delay and the reverb do over time, from their settings:
 * - `delay`: each echo of a sound, from `Delay` in `src/stdlib/fx.rs`,
 * - `reverb`: how long the tail rings, from `Reverb` in the same file.
 *
 * A delay has a free time in seconds, its first setting. A delay that
 * follows the tempo has a note length in beats, its fourth setting, and the
 * `.lace` call writes it as `0.75beats`. The engine reads that at the song's
 * tempo, so the echoes stay on the beat when the tempo changes.
 */

const clamp = (x: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, x));

/** One echo: when it plays after the sound, and how loud, in dB against
 *  the sound. */
export interface Echo {
  seconds: number;
  db: number;
}

/** The sample rate the pictures assume. */
const SAMPLE_RATE = 48000;

/** The echoes of a delay that are louder than `floorDb`, at most `limit`.
 *  `params` start with the time in seconds, as {@link delaySeconds} gives it.
 *  The first echo plays at the wet level, and each next one is quieter by the
 *  feedback. The delay counts its time in whole samples. */
export function delayEchoes(params: readonly number[], floorDb = -60, limit = 16): Echo[] {
  const samples = Math.min(Math.max(Math.floor(Math.max(params[0] ?? 0.3, 0) * SAMPLE_RATE), 1), 2 * SAMPLE_RATE - 1);
  const seconds = samples / SAMPLE_RATE;
  const feedback = clamp(params[1] ?? 0.4, 0, 0.99);
  const mix = clamp(params[2] ?? 0.5, 0, 1);
  const echoes: Echo[] = [];
  for (let n = 0; n < limit; n++) {
    const db = 20 * Math.log10(Math.max(mix * feedback ** n, 1e-12));
    if (db < floorDb) break;
    echoes.push({ seconds: seconds * (n + 1), db });
  }
  return echoes;
}

/** A note length a delay time can match, as a share of one beat. */
export interface NoteLength {
  label: string;
  beats: number;
}

/** The note lengths the delay offers, shortest first: 1/32 to 1/1, each
 *  plain, dotted and as a triplet. */
export const NOTE_LENGTHS: readonly NoteLength[] = [1, 2, 4, 8, 16, 32]
  .flatMap((n) => [
    { label: `1/${n} triplet`, beats: (4 / n) * (2 / 3) },
    { label: `1/${n}`, beats: 4 / n },
    { label: `1/${n} dotted`, beats: (4 / n) * 1.5 },
  ])
  .sort((a, b) => a.beats - b.beats);

/** The note lengths the delay row shows as buttons. */
export const QUICK_NOTE_LENGTHS: readonly string[] = ["1/16", "1/8", "1/8 dotted", "1/4", "1/4 dotted", "1/2"];

/** The longest time the engine's delay holds, in seconds. */
export const DELAY_MAX_SECONDS = 2;

/** The note length a delay time matches at `bpm`, within 2 %, or null. */
export function noteLengthOf(seconds: number, bpm: number): NoteLength | null {
  if (!(bpm > 0) || !(seconds > 0)) return null;
  return noteLengthOfBeats((seconds * bpm) / 60, 0.02);
}

/** The note length of `beats`, within `tolerance` as a share, or null. A
 *  song text writes a triplet to a millionth of a beat, so the default is
 *  tight but not exact. */
export function noteLengthOfBeats(beats: number, tolerance = 1e-4): NoteLength | null {
  if (!(beats > 0)) return null;
  return NOTE_LENGTHS.find((length) => Math.abs(beats / length.beats - 1) < tolerance) ?? null;
}

/** The delay time in seconds of a note length at `bpm`. */
export function secondsOf(length: NoteLength, bpm: number): number {
  return (length.beats * 60) / bpm;
}

/** The index of a delay's note length setting. */
export const DELAY_NOTE_LENGTH = 3;

/** The note length in beats of a delay that follows the tempo, or null for
 *  a delay with a free time. */
export function delayBeats(params: readonly number[]): number | null {
  const beats = params[DELAY_NOTE_LENGTH] ?? 0;
  return beats > 0 ? beats : null;
}

/** The time in seconds a delay waits at `bpm`, before the engine's limit.
 *  A delay that follows the tempo reads its note length at `bpm`. Without a
 *  tempo it falls back to its free time. */
export function delaySeconds(params: readonly number[], bpm: number): number {
  const beats = delayBeats(params);
  return beats != null && bpm > 0 ? (beats * 60) / bpm : (params[0] ?? 0.3);
}

/** How long a reverb's tail rings, from its settings. `size` sets the time
 *  the low end takes to fall by 60 dB, from 0.3 s at 0.1 up to 8 s at 1.
 *  Damping shortens the top end's time, down to 15 % of it at full damping.
 *  The tail starts after the predelay, which grows with the size. */
export function reverbTail(params: readonly number[]): { lowSeconds: number; highSeconds: number; predelaySeconds: number } {
  const size = clamp(params[0] ?? 0.8, 0.1, 2);
  const damping = clamp(params[1] ?? 0.5, 0, 1);
  const position = clamp((size - 0.1) / 0.9, 0, 1);
  const lowSeconds = 0.3 * (8 / 0.3) ** position;
  return { lowSeconds, highSeconds: lowSeconds * (1 - 0.85 * damping), predelaySeconds: 0.004 + position * 0.024 };
}
