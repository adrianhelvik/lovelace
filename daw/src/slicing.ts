//! Cutting an audio clip into pieces: at its hits, or on a grid.
//!
//! Each piece is a clip of its own that plays the same file through a trim
//! window, in the place where that audio played before. So the track sounds
//! the same until a piece is moved. A short fade at each cut keeps it from
//! clicking.

import type { Hit } from "./clipTempo";
import { printKit, type Pad } from "./kit";
import type { Clip, Note } from "./types";
import { buildSampleEdit, clipTimeMap, followBeatAt, parseSampleEdit, type FollowEdit, type SampleEdit } from "./warp";
import { omit } from "./omit";

/** The fade at each cut, in seconds. A cut sits where a hit starts to rise,
 *  so the fade in is short enough to keep the attack. */
export const SLICE_FADE_IN = 0.001;
export const SLICE_FADE_OUT = 0.004;
/** A piece lasts at least this long, in seconds. */
const MIN_PIECE = 0.03;
/** A hit that rises slower than this is a swell, not a place to cut. */
const CLEAR_RISE = 0.025;

/** The sensitivities "Slice at hits" offers. A higher one cuts at weaker
 *  hits too. */
export const SLICE_SENSITIVITIES = [
  { label: "Low", value: 0.3 },
  { label: "Medium", value: 0.6 },
  { label: "High", value: 0.9 },
] as const;

/** Where the audio of a clip plays: its window in the file, and the beat of
 *  the clip at a second of the file. */
export interface ClipAudioPlace {
  /** Seconds of the file where the clip starts and ends. */
  start: number;
  end: number;
  /** The beat of the clip, from 0 at its start, at `fileSeconds`. */
  beatAt(fileSeconds: number): number;
  /** The second of the file that plays on `beat` of the clip. */
  secondsAt(beat: number): number;
  edit: SampleEdit;
}

/** Where the audio of `audio` plays, for a take of `takeSeconds` in a song
 *  at `songBpm`. Null for a clip that plays backwards or that cannot be read. */
export function clipAudioPlace(audio: string, takeSeconds: number, songBpm: number): ClipAudioPlace | null {
  const edit = parseSampleEdit(audio);
  const map = clipTimeMap(audio, takeSeconds, songBpm);
  if (!edit || !map || edit.reverse || /->\s*reverse\b/.test(audio)) return null;
  const toBeats = songBpm / 60;
  const start = map.toFile(0);
  const end = map.toFile(map.length);
  if (!(end > start)) return null;
  return {
    start,
    end,
    beatAt: (s) => map.toClip(s) * toBeats,
    secondsAt: (beat) => map.toFile(beat / toBeats),
    edit,
  };
}

/** The seconds of the file where "Slice at hits" cuts at `sensitivity`:
 *  every clear hit at least as strong as `1 - sensitivity`, inside the
 *  clip, at least a piece away from its edges and from the last cut. */
export function hitCuts(hits: readonly Hit[], sensitivity: number, place: Pick<ClipAudioPlace, "start" | "end">): number[] {
  const floor = 1 - sensitivity;
  const cuts: number[] = [];
  for (const hit of [...hits].sort((a, b) => a.seconds - b.seconds)) {
    if (hit.rise_seconds > CLEAR_RISE || hit.strength < floor) continue;
    if (hit.seconds < place.start + MIN_PIECE || hit.seconds > place.end - MIN_PIECE) continue;
    const lastCut = cuts[cuts.length - 1];
    if (lastCut !== undefined && hit.seconds - lastCut < MIN_PIECE) continue;
    cuts.push(hit.seconds);
  }
  return cuts;
}

/** The seconds of the file on every `stepBeats` beats of the clip, inside it. */
export function gridCuts(place: ClipAudioPlace, stepBeats: number): number[] {
  const lastBeat = place.beatAt(place.end);
  const cuts: number[] = [];
  for (let k = 1; k * stepBeats < lastBeat - 1e-6; k++) {
    const s = place.secondsAt(k * stepBeats);
    if (s > place.start + MIN_PIECE && s < place.end - MIN_PIECE) cuts.push(s);
  }
  return cuts;
}

const round = (x: number) => Math.round(x * 1e6) / 1e6;

/** The markers of `f` for a piece that runs from `from` to `to` seconds of
 *  the audio given to `warp`: those inside, counted from the piece's start,
 *  with one at each end so the piece keeps the same time map. */
function pieceFollow(f: FollowEdit, from: number, to: number, mode: FollowEdit["mode"]): FollowEdit {
  const kept = f.mode ?? mode;
  if (kept && !f.mode) f = { ...f, mode: kept };
  if (f.markers.length === 0) return f;
  const base = followBeatAt(f, from);
  const inside = f.markers.filter((m) => m.at > from + 1e-4 && m.at < to - 1e-4).map((m) => ({ at: round(m.at - from), beat: round(m.beat - base) }));
  return { ...f, markers: [{ at: 0, beat: 0 }, ...inside, { at: round(to - from), beat: round(followBeatAt(f, to) - base) }] };
}

/** The stretch mode the engine chooses for a whole file: hits mode when it
 *  has at least four clear hits (`choose_mode` in `src/audio/follow.rs`). */
export function modeForHits(hits: readonly Hit[]): "hits" | "smooth" {
  return hits.filter((h) => h.rise_seconds <= CLEAR_RISE && h.strength >= 0.1).length >= 4 ? "hits" : "smooth";
}

/** `clip` cut at `cuts`, seconds of its file, into clips that play the same
 *  audio in the same places. The clips have no ids yet. A piece of a clip
 *  that follows the tempo is short, and the engine would choose its stretch
 *  mode from the piece alone. So each piece is written with `mode`, the mode
 *  of the whole clip. */
export function sliceAudioClip(clip: Clip, cuts: readonly number[], place: ClipAudioPlace, beatsPerBar: number, mode?: "hits" | "smooth"): Omit<Clip, "id">[] {
  const ends = [...cuts.filter((c) => c > place.start && c < place.end).sort((a, b) => a - b), place.end];
  const offset = Math.max(0, place.edit.trimStart ?? 0);
  const pieces: Omit<Clip, "id">[] = [];
  let from = place.start;
  for (const [i, to] of ends.entries()) {
    const first = i === 0;
    const last = i + 1 === ends.length;
    const e: SampleEdit = {
      ...place.edit,
      trimStart: round(from),
      trimEnd: round(to),
      fadeIn: first ? Math.max(place.edit.fadeIn, SLICE_FADE_IN) : SLICE_FADE_IN,
      fadeOut: last ? Math.max(place.edit.fadeOut, SLICE_FADE_OUT) : SLICE_FADE_OUT,
      follow: place.edit.follow ? pieceFollow(place.edit.follow, from - offset, to - offset, mode) : place.edit.follow,
    };
    const startBeat = place.beatAt(from);
    const lengthBeats = place.beatAt(to) - startBeat;
    const rest = omit(clip, "pattern_id", "loop_unit_beats");
    pieces.push({
      ...rest,
      notes: [],
      start_bars: clip.start_bars + startBeat / beatsPerBar,
      length_bars: lengthBeats / beatsPerBar,
      audio: buildSampleEdit(e),
      name: `${clip.name ?? "Slice"} ${i + 1}`,
    });
    from = to;
  }
  return pieces;
}

/** The level of a slice pad. A note on a pad plays its sound at 0.3 of its
 *  velocity, placed in the centre at √½ on each side, where an audio clip
 *  plays at unity. 20·log10(1 / (0.3 · √½)) is 13.47 dB, so a slice on its
 *  pad at velocity 1 plays as loud as in the clip. A song text test renders
 *  both (`a_kit_of_the_slices_of_a_loop_plays_like_the_loop`). */
export const SLICE_PAD_LEVEL_DB = 13.47;

/** The envelope of a slice pad: no attack and full level, so the hit keeps
 *  its attack, and a short release when the note ends. Without it, a pad
 *  plays its file through the voice's default envelope, which softens the
 *  first 10 ms and drops to 0.7. */
export const SLICE_PAD_ENVELOPE = "adsr(0, 0, 1, 0.005)";

/** The first pad of a kit of slices, C2. */
export const FIRST_SLICE_PITCH = 36;

/** The highest pitch a pad can sit on. */
const LAST_PAD_PITCH = 127;

/** A kit track's sound and notes for `pieces`, the slices of a clip that
 *  starts at `startBars`: one pad per slice, called "Slice 1" and on, from
 *  C2 up, and one note per slice where it played. A slice of a clip that
 *  follows the tempo is stretched to the song's tempo now, since a pad plays
 *  its sound at its own speed. */
export function slicesToKit(pieces: readonly Omit<Clip, "id">[], startBars: number, songBpm: number, beatsPerBar: number) {
  const usable = pieces.slice(0, LAST_PAD_PITCH - FIRST_SLICE_PITCH + 1);
  const pads: Pad[] = [];
  const notes: Note[] = [];
  usable.forEach((piece, i) => {
    const pitch = FIRST_SLICE_PITCH + i;
    const edit = parseSampleEdit(piece.audio ?? "");
    if (!edit) return;
    if (edit.follow) {
      const takeSeconds = (edit.trimEnd ?? 0) - (edit.trimStart ?? 0);
      const songSeconds = (piece.length_bars * beatsPerBar * 60) / songBpm;
      edit.factor = takeSeconds > 0 ? songSeconds / takeSeconds : 1;
      edit.follow = null;
    }
    pads.push({ pitch, name: `Slice ${i + 1}`, sound: `${buildSampleEdit(edit)} -> ${SLICE_PAD_ENVELOPE}`, levelDb: SLICE_PAD_LEVEL_DB, pan: 0, note: 60 });
    notes.push({
      pitch,
      start_beats: round((piece.start_bars - startBars) * beatsPerBar),
      length_beats: round(piece.length_bars * beatsPerBar),
      velocity: 1,
    });
  });
  return { instrument: printKit({ pads }), notes };
}
