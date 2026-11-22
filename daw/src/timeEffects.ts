/**
 * What the delay and the reverb do over time, from their settings:
 * - `delay`: each echo of a sound, from `Delay` in `src/stdlib/fx.rs`,
 * - `reverb`: how long the tail rings, from `Reverb` in the same file.
 *
 * A delay stores its time in seconds and the `.lace` call gets the same
 * number, so a delay keeps its time when the tempo changes. The note
 * lengths here are read at the song's tempo.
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

/** The note lengths the delay offers, shortest first. */
export const NOTE_LENGTHS: readonly NoteLength[] = [
  { label: "1/16", beats: 0.25 },
  { label: "1/8 triplet", beats: 1 / 3 },
  { label: "1/16 dotted", beats: 0.375 },
  { label: "1/8", beats: 0.5 },
  { label: "1/4 triplet", beats: 2 / 3 },
  { label: "1/8 dotted", beats: 0.75 },
  { label: "1/4", beats: 1 },
  { label: "1/2 triplet", beats: 4 / 3 },
  { label: "1/4 dotted", beats: 1.5 },
  { label: "1/2", beats: 2 },
];

/** The note lengths the delay row shows as buttons. */
export const QUICK_NOTE_LENGTHS: readonly string[] = ["1/16", "1/8", "1/8 dotted", "1/4", "1/4 dotted", "1/2"];

/** The note length a delay time matches at `bpm`, within 2 %, or null. */
export function noteLengthOf(seconds: number, bpm: number): NoteLength | null {
  if (!(bpm > 0) || !(seconds > 0)) return null;
  const beats = (seconds * bpm) / 60;
  return NOTE_LENGTHS.find((length) => Math.abs(beats / length.beats - 1) < 0.02) ?? null;
}

/** The delay time in seconds of a note length at `bpm`. */
export function secondsOf(length: NoteLength, bpm: number): number {
  return (length.beats * 60) / bpm;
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
