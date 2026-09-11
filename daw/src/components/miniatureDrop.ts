export interface MiniatureRect { left: number; top: number; width: number; height: number }

export interface MiniatureDropTarget {
  trackId: number | undefined;
  startBars: number;
  row: number;
  blocked?: boolean;
}

export interface MiniatureSongLike {
  id: number;
  tracks: readonly { id: number; clips: readonly { start_bars: number; length_bars: number }[]; locked?: boolean; is_group?: boolean }[];
}

export function miniatureVisibleBars(song: MiniatureSongLike): number {
  return Math.max(8, ...song.tracks.flatMap((track) => track.clips.map((clip) => clip.start_bars + clip.length_bars)));
}

/** Resolve a native/pointer handoff against the same stable miniature DOM contract used by PhraseCanvas. */
export function songDropAtPoint(songElement: Element, song: MiniatureSongLike, clientX: number, clientY: number): MiniatureDropTarget | undefined {
  const miniature = songElement.querySelector<HTMLElement>(`[data-song-miniature="${song.id}"]`);
  const tracks = song.tracks.filter((track) => !track.is_group);
  return miniature ? miniatureDropTarget(clientX, clientY, miniature.getBoundingClientRect(), tracks.map(({ id, locked }) => ({ id, locked })), miniatureVisibleBars(song)) : undefined;
}

/** Map a pointer into a song miniature. The final row always represents a new track. */
export function miniatureDropTarget(
  clientX: number,
  clientY: number,
  rect: MiniatureRect,
  tracks: readonly (number | { id: number; locked?: boolean })[],
  visibleBars: number,
): MiniatureDropTarget | undefined {
  if (rect.width <= 0 || rect.height <= 0 || clientX < rect.left || clientX > rect.left + rect.width
    || clientY < rect.top || clientY > rect.top + rect.height) return undefined;
  const shownTracks = tracks.slice(0, 4).map((track) => typeof track === "number" ? { id: track, locked: false } : track);
  const slots = shownTracks.length + 1;
  const row = Math.min(slots - 1, Math.floor((clientY - rect.top) / (rect.height / slots)));
  const rawBars = Math.max(0, Math.min(visibleBars, (clientX - rect.left) / rect.width * visibleBars));
  return {
    trackId: row < shownTracks.length ? shownTracks[row].id : undefined,
    startBars: Math.round(rawBars * 4) / 4,
    row,
    ...(row < shownTracks.length && shownTracks[row].locked ? { blocked: true } : {}),
  };
}
