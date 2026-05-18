export interface Note {
  pitch: number;
  start_beats: number;
  length_beats: number;
  velocity: number;
  /** When true, the note is skipped at emit/export time (still kept in the
   *  clip so it can be un-muted). Default false. */
  muted?: boolean;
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
  /** Fade-in length (beats) — note velocities ramp 0→1 over this span from the
   *  clip's start, per onset. 0 / absent disables. */
  fade_in_beats?: number;
  /** Fade-out length (beats) — note velocities ramp 1→0 over this span up to
   *  the clip's end, per onset. 0 / absent disables. */
  fade_out_beats?: number;
  /** Optional clip colour (CSS hex) overriding the track colour. Cosmetic. */
  color?: string;
  /** Free-form clip comment — production annotations ("this is the
   *  breakdown", "try -2 semis"). Distinct from `notes`, which is the MIDI
   *  payload. Cosmetic; ignored by emit and MIDI export. */
  comment?: string;
  /** When true, the clip can't be moved / resized from the arrangement —
   *  context-menu actions still work, so the user can always unlock. Pairs
   *  with the track-level lock; either being set freezes the clip. Cosmetic
   *  flag; playback is unaffected. */
  locked?: boolean;
}

export interface EffectSpec {
  /** A Lovelace effect name, e.g. "lpf", "reverb". */
  kind: string;
  /** Positional arguments for the effect call. */
  params: number[];
  /** When false, the effect is bypassed — kept in the rack, skipped in the
   *  emitted chain. Absent is treated as true. */
  enabled?: boolean;
  /** Per-parameter automation curves, keyed by the param's positional index.
   *  A curve with ≥2 points overrides the static `params[i]` at emit time
   *  (emitted as `kind(…, line { … }, …)`). */
  param_automation?: Record<number, AutoPoint[]>;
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
  /** Optional colour (CSS hex) overriding the positional auto-colour in the
   *  arrangement / mixer / piano roll. Cosmetic — not used by the emitter. */
  color?: string;
  /** When true, the track renders as a slim "mini-view" in the arrangement
   *  (just name + mute/solo). Cosmetic — playback is unaffected. */
  collapsed?: boolean;
  /** Per-track row height in px when expanded (drag the header's bottom edge
   *  to set). When unset, falls back to the default; `collapsed` overrides
   *  this entirely. Cosmetic — playback is unaffected. */
  height?: number;
  /** When true, the track's clips can't be moved / resized / created from the
   *  arrangement lane; context-menu actions (mute, delete, unlock) still work,
   *  so you can always recover. Playback is unaffected. */
  locked?: boolean;
  /** When true, this is a *group* (folder) track — a container with no
   *  instrument or clips of its own. Its mute / solo / volume fold into its
   *  member tracks at emit time. For a group track, `collapsed` means "member
   *  tracks hidden" rather than the mini-view. */
  is_group?: boolean;
  /** The id of the group (folder) track this track belongs to, if any. Group
   *  tracks themselves are never nested (`group_id` is unset for a group). */
  group_id?: number;
  /** Parameter automation curves, keyed by parameter name (`"volume"`,
   *  `"pan"`). When a curve has ≥2 points it overrides the static value at emit
   *  time (emitted as `|> volume(line { … })`). */
  automation?: Record<string, AutoPoint[]>;
  /** Which automation curve (param name) is shown overlaid on this track's
   *  lane in the arrangement, if any. Cosmetic UI state. */
  automation_view?: string;
  /** Per-track timing offset (beats; negative = earlier, positive = later).
   *  Applied at emit time as a shift on every clip's note start, with the
   *  resulting absolute start clamped at 0. Default 0. */
  delay_beats?: number;
  /** When true, the track is exempt from solo — it stays audible even when
   *  other tracks are soloed (the "click-track" override). Mute still works. */
  solo_defeat?: boolean;
  /** When true, the whole FX chain is bypassed at emit time (kept in the rack
   *  so it can be flipped back on). Useful for A/B-ing dry vs processed. */
  fx_bypass?: boolean;
  /** Free-form notes for the track (a few sentences max, in practice).
   *  Cosmetic — the emitter and MIDI export ignore it. */
  notes?: string;
  /** Short display icon — an emoji or 1-2 characters shown next to the
   *  track name in the arrangement / mixer. Cosmetic; emit / MIDI export
   *  ignore it. */
  icon?: string;
  /** When true, this track's clips open in the piano roll's *drum view* by
   *  default: rows are labeled with GM drum-kit names, the kit rows are
   *  visually centred, and step mode auto-enables. Cosmetic — playback /
   *  emit / MIDI export unaffected. */
  drum_view?: boolean;
}

/** One breakpoint of a parameter-automation curve. `beat` is the absolute
 *  timeline position (in beats, 0-based); `value` is the parameter value
 *  there. Points are linearly interpolated. */
export interface AutoPoint {
  beat: number;
  value: number;
}

/** A named position on the arrangement timeline (a "locator"). Cosmetic /
 *  navigational — not used by the emitter. `bar` is 0-based. */
export interface Marker {
  id: number;
  bar: number;
  name: string;
  /** Optional flag colour (CSS hex) overriding the shared default. Cosmetic. */
  color?: string;
}

export interface Session {
  bpm: number;
  time_signature: [number, number];
  tracks: Track[];
  /** Master output gain applied on top of each track's volume. 1.0 = unity. */
  master_volume?: number;
  /** Master stereo balance applied on top of each track's pan.
   *  -1 = full L, 0 = centre, +1 = full R. Folded additively into every
   *  track's `|> pan(…)` transform; the runtime clamps the sum to [-1, 1]. */
  master_pan?: number;
  /** Global swing/shuffle (0 = straight … 1 = max) — delays off-beat 8ths. */
  swing?: number;
  /** Named timeline positions (locators). */
  markers?: Marker[];
  /** Free-form project title. Falls back to the file name in the header. */
  title?: string;
  /** Author / artist (free-form). */
  author?: string;
  /** Free-form session notes (multi-line). */
  notes?: string;
  /** Linear gain for the metronome track during playback (0..1.5; default
   *  0.5). Persisted so projects with delicate mixes can mute / loud the click. */
  metronome_volume?: number;
  /** Master FX rack — applied to the final summed mix, post per-track FX
   *  and pan/volume. Emitted as `master { mix -> fx1 -> fx2 -> ... }`. The
   *  audio engine (Lovelace β.0 / PL-000009) runs the chain post-mix on
   *  both stereo channels, so a limiter / EQ here actually shapes the
   *  bounce. */
  master_effects?: EffectSpec[];
  /** Persisted playback loop region. Sprint 15 kept this as transport-only
   *  state; sprint 319 saves it into the project file so a re-opened
   *  project restores its loop. Absent means no loop on load. The emitter
   *  ignores it — it's a playback / UX cue, not part of the song. */
  loop_region?: LoopRegion;
  /** Which master FX param curve is shown in the master-automation panel.
   *  Format mirrors `Track.automation_view`: `"fx:<i>:<j>"` keys into
   *  `master_effects[i].param_automation[j]`. The data itself already lives
   *  on the EffectSpec — this is just the UI cue. Absent = panel closed. */
  master_automation_view?: string;
  /** When true, the master FX chain is bypassed at emit time (kept in the
   *  rack so it can be flipped back on). Mirrors `Track.fx_bypass`; useful
   *  for A/B-ing the bus with and without the master limiter / EQ. */
  master_fx_bypass?: boolean;
  /** When true, the master output is muted — emit folds 0 into every
   *  track's volume scale so the bounce is silent. The static
   *  `master_volume` is preserved (toggle is non-destructive). Mirrors
   *  `Track.muted` at the output stage. */
  master_muted?: boolean;
  /** Master-level parameter automation curves, keyed by param name (today
   *  only `"volume"`). When a curve has ≥2 points it overrides the static
   *  `master_volume`; the emitter appends an extra `|> volume(line {…})`
   *  to every track's transforms. */
  master_automation?: Record<string, AutoPoint[]>;
}

export interface LoopRegion {
  start_beats: number;
  end_beats: number;
  enabled: boolean;
}

export type PlayState = "stopped" | "paused" | "playing";

export interface TransportStateEvent {
  state: PlayState;
  position_samples: number;
  total_samples: number;
  sample_rate: number;
  channels: number;
}

/** The notes a clip effectively contributes, positioned **relative to the
 *  clip's start** (in beats), with per-clip `transpose` baked into pitch,
 *  `gain` into velocity, looping expanded, and notes clamped to the clip's
 *  span. Mirrors the Rust `clip_note_events` so the UI and the emitter agree.
 *  (`muted` is the caller's concern — it's not applied here.) */
export function effectiveClipNotes(clip: Clip, beatsPerBar: number): Note[] {
  const EPS = 1e-9;
  const spanBeats = clip.length_bars * beatsPerBar;
  const xpose = clip.transpose ?? 0;
  const gain = clip.gain ?? 1;
  const fadeIn = Math.max(0, clip.fade_in_beats ?? 0);
  const fadeOut = Math.max(0, clip.fade_out_beats ?? 0);
  // Velocity multiplier for a note onset at `start` beats (within the whole
  // slot — fades span looped tiles). Mirrors the Rust `clip_note_events`.
  const fadeAt = (start: number): number => {
    let f = 1;
    if (fadeIn > EPS && start < fadeIn) f *= Math.max(0, Math.min(1, start / fadeIn));
    if (fadeOut > EPS) {
      const toEnd = spanBeats - start;
      if (toEnd < fadeOut) f *= Math.max(0, Math.min(1, toEnd / fadeOut));
    }
    return f;
  };
  const bake = (n: Note, offset: number): Note | null => {
    if (n.muted) return null;
    const start = offset + Math.max(0, n.start_beats);
    if (start >= spanBeats - EPS) return null;
    const end = Math.min(start + n.length_beats, spanBeats);
    if (end <= start + EPS) return null;
    return {
      pitch: Math.max(0, Math.min(127, n.pitch + xpose)),
      start_beats: start,
      length_beats: end - start,
      velocity: Math.max(0, Math.min(1, n.velocity * gain * fadeAt(start))),
    };
  };
  if (!clip.loop) {
    return clip.notes.map((n) => bake(n, 0)).filter((n): n is Note => n !== null);
  }
  const contentEnd = clip.notes.reduce(
    (m, n) => (n.muted ? m : Math.max(m, Math.max(0, n.start_beats) + Math.max(0, n.length_beats))),
    0,
  );
  if (contentEnd <= EPS) return [];
  const unit = Math.max(beatsPerBar, Math.ceil(contentEnd / beatsPerBar) * beatsPerBar);
  const out: Note[] = [];
  for (let off = 0; off < spanBeats - EPS; off += unit) {
    for (const n of clip.notes) {
      const b = bake(n, off);
      if (b) out.push(b);
    }
  }
  return out;
}

export function sessionLengthBeats(session: Session): number {
  const beatsPerBar = session.time_signature[0];
  const bars = session.tracks
    .flatMap((t) => t.clips)
    .reduce((m, c) => Math.max(m, Math.ceil(c.start_bars + c.length_bars)), 0);
  return Math.max(bars, 1) * beatsPerBar;
}
