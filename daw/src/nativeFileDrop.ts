import type { ProjectDocument } from "./types";
import type { FileImportDestination } from "./fileImport";
import { snapToGrid } from "./snap";
import { songRegionDropAtPoint } from "./components/songRegionGeometry";
import { AUDIO_FORMATS, isAudioPath } from "./audioFiles";

export { isAudioPath };

interface ArrangementDropGeometry {
  element: HTMLElement;
  scrollLeft: number;
  pixelsPerBeat: number;
  beatsPerBar: number;
  snapBars: number;
  headerWidth: number;
}

/** Turns a point in the page into a point on the ideas canvas. With `clamp`,
 *  a point outside the canvas is moved to its nearest edge first. Returns null
 *  when no canvas is showing. */
export type CanvasPointResolver = (clientX: number, clientY: number, options?: { clamp?: boolean }) => { x: number; y: number } | null;

export interface NativeFileDropTargetInput {
  hit: HTMLElement | null;
  clientX: number;
  clientY: number;
  project: ProjectDocument;
  activeSongId: number | null;
  arrangement?: ArrangementDropGeometry;
  resolveCanvasPoint?: CanvasPointResolver;
}

/** Where a drop lands, or why the place under the pointer refuses it. */
export type NativeFileDropTarget =
  | { kind: "destination"; destination: FileImportDestination }
  | { kind: "refused"; reason: string }
  | { kind: "nowhere" };

export const isMidiPath = (path: string) => /\.midi?$/i.test(path);

/** The drop point of a `tauri://drag-drop` event in CSS pixels from the top
 *  left of the page. Tauri types the position as physical pixels. On Windows
 *  it is, so it is divided by the pixel ratio. On macOS and Linux the webview
 *  already reports CSS pixels, and dividing would halve the point on a Retina
 *  screen. */
export function dropPointInPage(position: { x: number; y: number }, screen: { windows: boolean; devicePixelRatio: number }): { x: number; y: number } {
  const ratio = screen.windows ? screen.devicePixelRatio || 1 : 1;
  return { x: position.x / ratio, y: position.y / ratio };
}

function arrangementBar(input: NativeFileDropTargetInput): number {
  const arrangement = input.arrangement;
  if (!arrangement) return 0;
  const rect = arrangement.element.getBoundingClientRect();
  const raw = Math.max(0, (input.clientX - rect.left + arrangement.scrollLeft - arrangement.headerWidth)
    / arrangement.pixelsPerBeat / arrangement.beatsPerBar);
  return Math.max(0, snapToGrid(raw, arrangement.snapBars));
}

const found = (destination: FileImportDestination): NativeFileDropTarget => ({ kind: "destination", destination });

/** Resolve one OS file drop. The place under the pointer wins: a song on the
 *  canvas, a track lane, a point on the canvas, or empty arrangement space.
 *  When none of these is under the pointer, the drop goes to the canvas at the
 *  nearest point to the pointer, and without a canvas to the active song at
 *  bar 0. A locked track or a group track refuses the drop. */
export function nativeFileDropTarget(input: NativeFileDropTargetInput): NativeFileDropTarget {
  const active = input.activeSongId == null ? undefined : input.project.songs.find(({ id }) => id === input.activeSongId);
  const onCanvas = (position: { x: number; y: number }) => found({ kind: "canvas", position, bpm: active?.bpm ?? 120 });

  // A region placement also carries data-track-id. Resolve the enclosing song
  // first so identical track IDs in two songs cannot redirect a file import.
  const region = input.hit?.closest<HTMLElement>("[data-song-drop]");
  const song = region && input.project.songs.find(({ id }) => id === Number(region.dataset.songDrop));
  if (region && song) {
    const content = region.querySelector<HTMLElement>("[data-song-miniature]");
    const point = content && songRegionDropAtPoint(content.getBoundingClientRect(), song, input.clientX, input.clientY);
    return found({ kind: "song", songId: song.id, offsetBars: point?.startBars ?? 0, ...(point ? { y: point.y } : {}) });
  }
  const lane = input.hit?.closest<HTMLElement>("[data-track-lane], [data-track-id]");
  const trackId = lane ? Number(lane.dataset.trackLane ?? lane.dataset.trackId) : null;
  const track = trackId == null ? undefined : active?.tracks.find(({ id }) => id === trackId);
  if (track && active) {
    if (track.locked) return { kind: "refused", reason: `The track "${track.name}" is locked. Unlock it to drop files on it.` };
    if (track.is_group) return { kind: "refused", reason: `"${track.name}" is a group track. Drop the file on a track inside it.` };
    return found({ kind: "lane", songId: active.id, trackId: track.id, offsetBars: arrangementBar(input) });
  }
  const canvasPoint = input.resolveCanvasPoint?.(input.clientX, input.clientY);
  if (canvasPoint) return onCanvas(canvasPoint);
  if (input.hit?.closest("[data-arrangement-empty]") && active) {
    return found({ kind: "song", songId: active.id, offsetBars: arrangementBar(input) });
  }
  const nearestCanvasPoint = input.resolveCanvasPoint?.(input.clientX, input.clientY, { clamp: true });
  if (nearestCanvasPoint) return onCanvas(nearestCanvasPoint);
  if (active) return found({ kind: "song", songId: active.id, offsetBars: 0 });
  return { kind: "nowhere" };
}

/** What a drop does: the files to import, where, and a warning to show first. */
export interface NativeFileDropPlan {
  files: string[];
  destination: FileImportDestination | null;
  warning: string | null;
}

const fileName = (path: string) => path.slice(Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1) || path;

function quotedList(names: string[]): string {
  const quoted = names.map((name) => `"${name}"`);
  return quoted.length < 2 ? quoted.join("") : `${quoted.slice(0, -1).join(", ")} and ${quoted[quoted.length - 1]}`;
}

/** Decide what a drop of `paths` on `target` does. MIDI and audio files
 *  are imported. Any other file is named in the warning. */
export function planNativeFileDrop(paths: readonly string[], target: NativeFileDropTarget): NativeFileDropPlan {
  const files = paths.filter((path) => isMidiPath(path) || isAudioPath(path));
  const skipped = paths.filter((path) => !files.includes(path)).map(fileName);
  const skippedWarning = skipped.length > 0 ? `Cannot import ${quotedList(skipped)}. Only MIDI and audio files (${AUDIO_FORMATS}) can be dropped.` : null;
  if (files.length === 0) return { files: [], destination: null, warning: skippedWarning };
  const refusal = target.kind === "refused" ? target.reason
    : target.kind === "nowhere" ? "To import MIDI or audio files, drop them on the canvas, a song or a track."
    : null;
  if (refusal !== null) return { files: [], destination: null, warning: [skippedWarning, refusal].filter(Boolean).join(" ") };
  return { files, destination: target.kind === "destination" ? target.destination : null, warning: skippedWarning };
}

/** Avoid stacking a batch of imported cards at exactly the same canvas point. */
export function staggerCanvasDestination(destination: FileImportDestination, index: number): FileImportDestination {
  return destination.kind === "canvas" && index > 0
    ? { ...destination, position: { x: destination.position.x + index * 228, y: destination.position.y + index * 32 } }
    : destination;
}
