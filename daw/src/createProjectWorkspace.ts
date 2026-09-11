import { createMemo, createSignal } from "solid-js";
import { createDocumentHistory, type SessionHistory } from "./history";
import { commitSongSession, migrateSessionToProject, normalizeProjectDocument, projectSongSession } from "./projectDocument";
import type { ProjectDocument } from "./types";

/** Own one project history. Session is an editing view, never stored authority. */
export function createProjectWorkspace() {
  const documents = createDocumentHistory<ProjectDocument>(null);
  const [selectedSong, setSelectedSong] = createSignal<number | null>(null);
  const project = createMemo(() => {
    const current = documents.session();
    return current ? normalizeProjectDocument(current) : null;
  });
  const activeSongId = createMemo(() => {
    const current = project();
    return current?.songs.some((song) => song.id === selectedSong()) ? selectedSong()! : current?.songs[0]?.id ?? null;
  });
  const session = createMemo(() => {
    const current = project();
    const id = activeSongId();
    return current && id != null ? projectSongSession(current, id) ?? null : null;
  });
  function editProject(edit: (current: ProjectDocument) => ProjectDocument, discrete = true) {
    if (discrete) documents.beginTransaction();
    documents.setSession((current) => current ? edit(normalizeProjectDocument(current)) : current);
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
          return value ? migrateSessionToProject(value) : null;
        }
        const normalized = normalizeProjectDocument(current);
        const before = projectSongSession(normalized, id)!;
        const after = typeof next === "function" ? next(before) : next;
        if (after === before) return current;
        return after ? commitSongSession(normalized, id, after) : null;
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
    selectSong(id: number) {
      if (!project()?.songs.some((song) => song.id === id)) return false;
      setSelectedSong(id);
      return true;
    },
  };
}
