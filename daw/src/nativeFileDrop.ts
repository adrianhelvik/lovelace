import type { ProjectDocument } from "./types";
import type { FileImportDestination } from "./fileImport";
import { snapToGrid } from "./snap";
import { songDropAtPoint } from "./components/miniatureDrop";

interface ArrangementDropGeometry {
  element: HTMLElement;
  scrollLeft: number;
  pixelsPerBeat: number;
  beatsPerBar: number;
  snapBars: number;
  headerWidth: number;
}

export interface NativeFileDropTargetInput {
  hit: HTMLElement | null;
  clientX: number;
  clientY: number;
  project: ProjectDocument;
  activeSongId: number | null;
  arrangement?: ArrangementDropGeometry;
  resolveCanvasPoint?: (clientX: number, clientY: number) => { x: number; y: number } | null;
}

function arrangementBar(input: NativeFileDropTargetInput): number {
  const arrangement = input.arrangement;
  if (!arrangement) return 0;
  const rect = arrangement.element.getBoundingClientRect();
  const raw = Math.max(0, (input.clientX - rect.left + arrangement.scrollLeft - arrangement.headerWidth)
    / arrangement.pixelsPerBeat / arrangement.beatsPerBar);
  return Math.max(0, snapToGrid(raw, arrangement.snapBars));
}

/** Resolve one OS file drop to an explicit scope; null means unsupported/blocked. */
export function nativeFileDropDestination(input: NativeFileDropTargetInput): FileImportDestination | null {
  const lane = input.hit?.closest<HTMLElement>("[data-track-lane], [data-track-id]");
  if (lane && input.activeSongId != null) {
    const trackId = Number(lane.dataset.trackLane ?? lane.dataset.trackId);
    const track = input.project.songs.find(({ id }) => id === input.activeSongId)?.tracks.find(({ id }) => id === trackId);
    if (!track || track.locked || track.is_group) return null;
    return { kind: "lane", songId: input.activeSongId, trackId, offsetBars: arrangementBar(input) };
  }
  const songCard = input.hit?.closest<HTMLElement>("[data-song-drop]");
  const song = songCard && input.project.songs.find(({ id }) => id === Number(songCard.dataset.songDrop));
  if (songCard && song) {
    const target = songDropAtPoint(songCard, song, input.clientX, input.clientY);
    if (target?.blocked) return null;
    return target?.trackId != null
      ? { kind: "lane", songId: song.id, trackId: target.trackId, offsetBars: target.startBars }
      : { kind: "song", songId: song.id, offsetBars: target?.startBars ?? 0 };
  }
  const canvasPosition = input.resolveCanvasPoint?.(input.clientX, input.clientY);
  if (canvasPosition) {
    const active = input.activeSongId == null ? undefined : input.project.songs.find(({ id }) => id === input.activeSongId);
    return { kind: "canvas", position: canvasPosition, bpm: active?.bpm ?? 120 };
  }
  if (input.hit?.closest("[data-arrangement-empty]") && input.activeSongId != null) {
    return { kind: "song", songId: input.activeSongId, offsetBars: arrangementBar(input) };
  }
  return null;
}

/** Avoid stacking a batch of imported cards at exactly the same canvas point. */
export function staggerCanvasDestination(destination: FileImportDestination, index: number): FileImportDestination {
  return destination.kind === "canvas" && index > 0
    ? { ...destination, position: { x: destination.position.x + index * 228, y: destination.position.y + index * 32 } }
    : destination;
}
