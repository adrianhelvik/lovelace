export interface Note {
  pitch: number;
  start_beats: number;
  length_beats: number;
  velocity: number;
}

export interface Clip {
  id: number;
  start_bars: number;
  length_bars: number;
  notes: Note[];
  /** Optional display name shown on the clip. */
  name?: string;
  /** When true, the clip's notes are skipped on playback (its span is a rest). */
  muted?: boolean;
  /** Non-destructive pitch offset (semitones) baked into the clip's notes at
   *  emit/export time. Composes with the track's `transpose`. Default 0. */
  transpose?: number;
  /** When true, the clip's note content (rounded up to a whole bar) tiles to
   *  fill `length_bars` instead of leaving a silent tail. Default false. */
  loop?: boolean;
  /** Per-clip gain (0..1) — multiplies note velocities at emit. Default 1.0. */
  gain?: number;
  /** Optional clip colour (CSS hex) overriding the track colour. Cosmetic. */
  color?: string;
}

export interface EffectSpec {
  /** A Lovelace effect name, e.g. "lpf", "reverb". */
  kind: string;
  /** Positional arguments for the effect call. */
  params: number[];
  /** When false, the effect is bypassed — kept in the rack, skipped in the
   *  emitted chain. Absent is treated as true. */
  enabled?: boolean;
}

export interface Track {
  id: number;
  name: string;
  instrument: string;
  clips: Clip[];
  muted?: boolean;
  solo?: boolean;
  /** Linear gain factor. 1.0 = unity. */
  volume?: number;
  /** Stereo pan. -1 = full left, 0 = centre, +1 = full right. */
  pan?: number;
  /** Transpose all the track's notes by this many semitones. */
  transpose?: number;
  /** Post-instrument effect chain, applied in order. */
  effects?: EffectSpec[];
}

export interface Session {
  bpm: number;
  time_signature: [number, number];
  tracks: Track[];
  /** Master output gain applied on top of each track's volume. 1.0 = unity. */
  master_volume?: number;
  /** Global swing/shuffle (0 = straight … 1 = max) — delays off-beat 8ths. */
  swing?: number;
}

export type PlayState = "stopped" | "paused" | "playing";

export interface TransportStateEvent {
  state: PlayState;
  position_samples: number;
  total_samples: number;
  sample_rate: number;
  channels: number;
}

export function sessionLengthBeats(session: Session): number {
  const beatsPerBar = session.time_signature[0];
  const bars = session.tracks
    .flatMap((t) => t.clips)
    .reduce((m, c) => Math.max(m, Math.ceil(c.start_bars + c.length_bars)), 0);
  return Math.max(bars, 1) * beatsPerBar;
}
