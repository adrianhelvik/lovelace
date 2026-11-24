import type { Session } from "./types";

type MaybePromise<T> = T | Promise<T>;

export interface SongNavigationDependencies {
  activeSongId: () => number | null;
  session: () => Session | null;
  selectSong: (songId: number) => boolean;
  canLeave: () => boolean;
  stopPreview: () => MaybePromise<void>;
  stopTransport: () => Promise<void>;
  invalidateRender: () => void;
  clearScopedUi: () => void;
  restoreLoop: (session: Session) => void | Promise<void>;
  /** Called once no request is left. Whoever was told to wait while the song
   *  changed goes on: an undo while the song plays swaps the undone song in
   *  from here, because the transport sent nothing during the step. */
  transitionEnded?: () => void;
}

export interface SongNavigationController {
  /** Select a song and fully synchronize transport before resolving. */
  openSong: (songId: number) => Promise<boolean>;
  /** Run undo/redo, including fallback when it removes the active song.
   *  Playback and open views go on unless the step changes the active song. */
  historyStep: (step: () => void) => Promise<boolean>;
  /** True from an accepted request until the newest queued request settles. */
  isTransitioning: () => boolean;
}

/** Serialize changes of song scope so a stale loop restore can never win. */
export function createSongNavigation(deps: SongNavigationDependencies): SongNavigationController {
  let latestOpen = 0;
  let pending = 0;
  let transitioning = false;
  let queue: Promise<void> = Promise.resolve();

  function enqueue(work: () => Promise<boolean>): Promise<boolean> {
    if (!deps.canLeave()) return Promise.resolve(false);
    pending++;
    transitioning = true;
    const task = queue.then(async () => {
      if (!deps.canLeave()) return false;
      return work();
    });
    queue = task.then(() => undefined, () => undefined);
    return task.finally(() => {
      pending--;
      transitioning = pending > 0;
      if (!transitioning) deps.transitionEnded?.();
    });
  }

  async function prepare(valid: () => boolean): Promise<boolean> {
    await deps.stopPreview();
    if (!valid()) return false;
    await deps.stopTransport();
    if (!valid()) return false;
    deps.invalidateRender();
    return true;
  }

  async function restoreCurrent(valid: () => boolean): Promise<boolean> {
    const current = deps.session();
    if (!current || !valid()) return false;
    await deps.restoreLoop(current);
    return valid();
  }

  return {
    openSong(songId) {
      if (!transitioning && songId === deps.activeSongId()) return Promise.resolve(true);
      const request = ++latestOpen;
      const valid = () => request === latestOpen;
      return enqueue(async () => {
        if (!await prepare(valid)) return false;
        if (!deps.selectSong(songId)) return false;
        deps.clearScopedUi();
        return restoreCurrent(valid);
      });
    },
    historyStep(step) {
      const valid = () => true;
      return enqueue(async () => {
        await deps.stopPreview();
        const previousSongId = deps.activeSongId();
        step();
        if (deps.activeSongId() !== previousSongId) {
          // The song that was playing is no longer the open one.
          await deps.stopTransport();
          deps.clearScopedUi();
        }
        deps.invalidateRender();
        return restoreCurrent(valid);
      });
    },
    isTransitioning: () => transitioning,
  };
}
