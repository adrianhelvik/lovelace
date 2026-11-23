//! The tempo of an audio clip: what the detector found in its file, and the
//! choice to make a dropped file follow the song's tempo.

import { invoke } from "@tauri-apps/api/core";
import { clipTimeMap, followBeatAt, type FollowEdit } from "./warp";

/** A hit in an audio file, as the engine's detector reports it
 *  (`src/audio/beats.rs`). */
export interface Hit {
  seconds: number;
  /** 0 to 1. The strongest hit of the file is 1. */
  strength: number;
  rise_seconds: number;
  /** 0 to 1. How much the bass rises at the hit. */
  bass: number;
}

export interface DetectedTempo {
  bpm: number;
  /** 0 to 1. */
  confidence: number;
  bar_seconds: number;
  first_downbeat_seconds: number;
}

export interface BeatAnalysis {
  duration_seconds: number;
  hits: Hit[];
  tempo: DetectedTempo | null;
}

/** The hits and the tempo of the audio file at `path`. The backend runs the
 *  detector off the main thread and keeps the result for the file until it
 *  changes. Null when the file cannot be read. */
export async function analyzeBeats(path: string): Promise<BeatAnalysis | null> {
  try {
    return await invoke<BeatAnalysis>("analyze_beats", { path });
  } catch {
    return null;
  }
}

/** A tempo below this confidence is a guess. */
const SURE = 0.5;

/** A file shorter than this many bars is a one-shot. */
const LOOP_BARS = 1.75;

/** How a dropped file plays: following the song's tempo when the detector is
 *  sure of its tempo and the file lasts about two bars or more, as recorded
 *  otherwise. A one-shot is never stretched. A loop that starts after silence
 *  starts its clip on the first downbeat. */
export function followForDrop(analysis: BeatAnalysis, beatsPerBar: number): FollowEdit | null {
  const tempo = analysis.tempo;
  if (!tempo || tempo.confidence < SURE) return null;
  const bars = (analysis.duration_seconds - tempo.first_downbeat_seconds) * (tempo.bpm / 60) / Math.max(1, beatsPerBar);
  if (bars < LOOP_BARS) return null;
  const tempoText = Math.round(tempo.bpm * 100) / 100;
  // A downbeat within 2 ms of the start is the start.
  const downbeat = Math.round(tempo.first_downbeat_seconds * 1000) / 1000;
  return { tempo: tempoText, markers: downbeat > 0.002 ? [{ at: downbeat, beat: 0 }] : [] };
}

/** How many beats a following clip lasts, from beat 0 to the end of
 *  `seconds` of audio. */
export function followLengthBeats(follow: FollowEdit, seconds: number): number {
  return Math.max(0, followBeatAt(follow, seconds));
}

/** The clip tempo times `factor`, for the usual half or double tempo
 *  mistake. Each marker stays on its audio, so its beat scales too. */
export function scaleFollowTempo(follow: FollowEdit, factor: number): FollowEdit {
  return { ...follow, tempo: follow.tempo * factor, markers: follow.markers.map((m) => ({ ...m, beat: m.beat * factor })) };
}

/** How many bars a clip with `audio` lasts when its take lasts
 *  `takeSeconds`, in a song at `songBpm` with `beatsPerBar` beats a bar. Null
 *  when the time of the clip cannot be read from its audio. */
export function clipLengthBars(audio: string, takeSeconds: number, songBpm: number, beatsPerBar: number): number | null {
  const map = clipTimeMap(audio, takeSeconds, songBpm);
  if (!map) return null;
  return (map.length * songBpm) / 60 / Math.max(1, beatsPerBar);
}
