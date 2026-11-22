import type { Clip, SongDocument } from "../types";

export const SONG_REGION_WIDTH = 800;
export const SONG_REGION_HEADER_HEIGHT = 40;
export const SONG_REGION_RULER_HEIGHT = 24;
export const SONG_REGION_CLIP_HEIGHT = 42;
export const SONG_REGION_PX_PER_BAR = 48;
export const SONG_REGION_TRACK_SPACING = 64;
const CONTENT_PADDING = 18;

export type PlacedClip = Clip & { canvas_y?: number };
export interface SongRegionRect { left: number; top: number; width: number; height: number }
export interface SongRegionDropTarget { startBars: number; y: number }

export function songRegionClipY(clip: PlacedClip, trackIndex: number): number {
  return Math.max(0, Number.isFinite(clip.canvas_y) ? clip.canvas_y! : trackIndex * SONG_REGION_TRACK_SPACING);
}

export function songRegionVisibleBars(song: SongDocument): number {
  return Math.max(16, ...song.tracks.flatMap(track => track.clips.map(clip => Math.max(0, clip.start_bars + clip.length_bars))));
}

export function songRegionSize(song: SongDocument): { width: number; height: number } {
  const placements = song.tracks.filter(track => !track.is_group).flatMap((track, index) => track.clips.map(clip => songRegionClipY(clip as PlacedClip, index)));
  return {
    width: Math.max(SONG_REGION_WIDTH, songRegionVisibleBars(song) * SONG_REGION_PX_PER_BAR + CONTENT_PADDING * 2),
    height: SONG_REGION_HEADER_HEIGHT + SONG_REGION_RULER_HEIGHT + Math.max(240, ...placements.map(y => y + SONG_REGION_CLIP_HEIGHT + CONTENT_PADDING)),
  };
}

/** The song card draws one line per bar, so a drop lands on a bar.
 *  Holding Shift places it where the pointer is. */
export function songCardSnapBars(free: boolean): number {
  return free ? 0 : 1;
}

/** Rect is the content surface immediately below the region's ruler. */
export function songRegionDropAtPoint(rect: SongRegionRect, song: SongDocument, clientX: number, clientY: number, snapBars = songCardSnapBars(false)): SongRegionDropTarget | undefined {
  if (rect.width <= 0 || rect.height <= 0 || clientX < rect.left || clientX > rect.left + rect.width || clientY < rect.top || clientY > rect.top + rect.height) return undefined;
  const size = songRegionSize(song);
  const scaleX = rect.width / size.width;
  const contentHeight = size.height - SONG_REGION_HEADER_HEIGHT - SONG_REGION_RULER_HEIGHT;
  const scaleY = rect.height / contentHeight;
  const rawBars = Math.max(0, ((clientX - rect.left) / scaleX - CONTENT_PADDING) / SONG_REGION_PX_PER_BAR);
  const step = snapBars > 0 ? snapBars : 0;
  return { startBars: step ? Math.max(0, Math.round(rawBars / step) * step) : rawBars, y: Math.max(0, (clientY - rect.top) / scaleY) };
}

export const SONG_REGION_CONTENT_PADDING = CONTENT_PADDING;
