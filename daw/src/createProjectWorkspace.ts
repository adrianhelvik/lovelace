import { createMemo, createSignal } from "solid-js";
import { createDocumentHistory, type SessionHistory } from "./history";
import { commitSongSession, migrateSessionToProject, normalizeProjectDocument, projectSongSession } from "./projectDocument";
import type { ProjectDocument, Session } from "./types";

/** Project-only edits leave the projected musical fields and their references intact. */
function sameSession(before: Session | null, after: Session | null): boolean {
  if (before === after) return true;
  if (!before || !after) return false;
  const keys = Object.keys(before) as (keyof Session)[];
  return keys.length === Object.keys(after).length
    && keys.every((key) => Object.prototype.hasOwnProperty.call(after, key) && Object.is(before[key], after[key]));
}

/** Own one project history. Session is an editing view, never stored authority. */
export function createProjectWorkspace() {
  const documents = createDocumentHistory<ProjectDocument>(null, keepTrackView);
  const [selectedSong, setSelectedSong] = createSignal<number | null>(null);
  const project = createMemo(() => documents.session());
  const activeSongId = createMemo(() => {
    const current = project();
    return current?.songs.some((song) => song.id === selectedSong()) ? selectedSong()! : current?.songs[0]?.id ?? null;
  });
  const session = createMemo(() => {
    const current = project();
    const id = activeSongId();
    return current && id != null ? projectSongSession(current, id) ?? null : null;
  }, undefined, { equals: sameSession });
  function editProject(edit: (current: ProjectDocument) => ProjectDocument, discrete = true) {
    if (discrete) documents.beginTransaction();
    documents.setSession((current) => {
      if (!current) return current;
      const before = normalizeProjectDocument(current);
      return normalizeProjectDocument(edit(before), before);
    });
  }
  function resetProject(next: ProjectDocument, songId?: number) {
    const normalized = normalizeProjectDocument(next);
    setSelectedSong(songId ?? normalized.songs[0]?.id ?? null);
    documents.resetSession(normalized);
  }
  function restoreProject(next: ProjectDocument, songId?: number) {
    const normalized = normalizeProjectDocument(next);
    setSelectedSong(songId ?? normalized.songs[0]?.id ?? null);
    documents.restoreSession(normalized);
  }
  const history: SessionHistory = {
    ...documents,
    session,
    setSession(next) {
      const id = activeSongId();
      documents.setSession((current) => {
        if (!current || id == null) {
          const value = typeof next === "function" ? next(null) : next;
          return value ? normalizeProjectDocument(migrateSessionToProject(value)) : null;
        }
        const normalized = normalizeProjectDocument(current);
        const before = projectSongSession(normalized, id)!;
        const after = typeof next === "function" ? next(before) : next;
        if (after === before) return current;
        return after ? normalizeProjectDocument(commitSongSession(normalized, id, after), normalized) : null;
      });
    },
    setView(next) {
      const id = activeSongId();
      if (id == null) return;
      documents.setView((current) => {
        const normalized = normalizeProjectDocument(current);
        const before = projectSongSession(normalized, id);
        if (!before) return current;
        const after = next(before);
        return after === before ? current : normalizeProjectDocument(commitSongSession(normalized, id, after), normalized);
      });
    },
    resetSession(next) {
      if (next) resetProject(migrateSessionToProject(next));
      else { setSelectedSong(null); documents.resetSession(null); }
    },
    restoreSession(next) { restoreProject(migrateSessionToProject(next)); },
    // Compatibility only. Persistence calls markSaved with its captured project.
    markSaved(next) { if (next === session()) documents.markSaved(project()); },
  };
  return {
    project, session, activeSongId, history, editProject, resetProject, restoreProject,
    markSaved: documents.markSaved,
    // An arrow property, not a method: App passes it on as a bare callback.
    selectSong: (id: number) => {
      if (!project()?.songs.some((song) => song.id === id)) return false;
      if (id === activeSongId()) return true;
      setSelectedSong(id);
      // Navigation is not a document edit, but edits on opposite sides of a
      // song switch must remain distinct undo steps even when made rapidly.
      documents.beginTransaction();
      return true;
    },
  };
}

/** `restored` with the folded tracks and the curve lanes of `shown`. These
 *  only change how a song is shown, so undo and redo leave them as they are. */
export function keepTrackView(shown: ProjectDocument, restored: ProjectDocument): ProjectDocument {
  let changed = false;
  const songs = restored.songs.map((song) => {
    const now = shown.songs.find((s) => s.id === song.id);
    if (!now) return song;
    let songChanged = false;
    const tracks = song.tracks.map((track) => {
      const view = now.tracks.find((t) => t.id === track.id);
      if (!view || (!!view.collapsed === !!track.collapsed && view.automation_view === track.automation_view)) return track;
      songChanged = true;
      return { ...track, collapsed: view.collapsed, automation_view: view.automation_view };
    });
    if (!songChanged) return song;
    changed = true;
    return { ...song, tracks };
  });
  return changed ? { ...restored, songs } : restored;
}
