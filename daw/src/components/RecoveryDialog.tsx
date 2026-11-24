import { onMount, type JSX } from "solid-js";

import type { RecoveryDraft } from "../recovery";

interface Props {
  draft: RecoveryDraft;
  busy: boolean;
  onRecover: () => void;
  onDiscard: () => void;
}

/** The project's file name, else its title, such as the demo song's. */
function projectName(path: string | null, title: string | undefined): string {
  if (!path) return title?.trim() || "Untitled sketch";
  const separator = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return separator >= 0 ? path.slice(separator + 1) : path;
}

function savedAt(updatedAtMs: number): string {
  return new Intl.DateTimeFormat(undefined, {
    dateStyle: "medium",
    timeStyle: "short",
  }).format(new Date(updatedAtMs));
}

/** Startup recovery is a deliberate two-way decision. There is no backdrop or
 * Escape dismissal: disappearing the prompt must never silently discard work. */
export default function RecoveryDialog(props: Props): JSX.Element {
  let recoverButton: HTMLButtonElement | undefined;
  onMount(() => queueMicrotask(() => recoverButton?.focus()));

  const songs = () => props.draft.project.songs.length;
  const tracks = () => props.draft.project.songs.reduce(
    (count, song) => count + song.tracks.filter((track) => !track.is_group).length, 0);
  const clips = () => props.draft.project.songs.reduce(
    (count, song) => count + song.tracks.reduce((sum, track) => sum + track.clips.length, 0), 0);
  const notes = () => props.draft.project.songs.reduce(
    (count, song) => count + song.tracks.reduce(
      (sum, track) => sum + track.clips.reduce((clipCount, clip) => clipCount + clip.notes.length, 0), 0), 0);

  return (
    <div
      class="absolute inset-0 z-60 flex items-start justify-center bg-(--color-scrim) backdrop-blur-sm px-4 pb-4 pt-[min(8vh,72px)]"
      role="dialog"
      aria-modal="true"
      aria-labelledby="recovery-title"
      aria-describedby="recovery-description"
    >
      <section class="w-full max-w-[520px] rounded-xl border border-(--color-accent)/70 bg-(--color-surface) shadow-2xl overflow-hidden">
        <div class="h-1 bg-(--color-accent)" />
        <div class="p-6">
          <p class="text-[10px] font-semibold uppercase tracking-[0.18em] text-(--color-accent-bright)">
            Crash recovery
          </p>
          <h2 id="recovery-title" class="mt-2 text-xl font-semibold text-(--color-text)">
            Pick up where you left off?
          </h2>
          <p id="recovery-description" class="mt-2 text-sm leading-6 text-(--color-text-dim)">
            Lovelace found unfinished work for{" "}
            <span class="font-semibold text-(--color-text)">
              {projectName(props.draft.project_path, props.draft.project.title)}
            </span>
            . Recovering opens it as unsaved work. Your saved file stays as it is
            until you choose Save.
          </p>

          <div class="mt-4 rounded-lg border border-(--color-border) bg-(--color-bg)/70 px-4 py-3">
            <div class="flex items-center gap-3 text-xs text-(--color-text-dim)">
              <span>{songs()} song{songs() === 1 ? "" : "s"}</span>
              <span aria-hidden="true">·</span>
              <span>{tracks()} track{tracks() === 1 ? "" : "s"}</span>
              <span aria-hidden="true">·</span>
              <span>{clips()} clip{clips() === 1 ? "" : "s"}</span>
              <span aria-hidden="true">·</span>
              <span>{notes()} note{notes() === 1 ? "" : "s"}</span>
            </div>
            <p class="mt-1 text-[11px] text-(--color-text-muted)">
              Recovery point {savedAt(props.draft.updated_at_ms)}
            </p>
            {props.draft.source_draft && (
              <p class="mt-2 text-xs text-(--color-accent-bright)">
                Includes an unapplied Lovelace source draft.
              </p>
            )}
            {props.draft.recording_draft && (
              <p class="mt-2 text-xs text-(--color-accent-bright)">
                Includes {props.draft.recording_draft.duration_secs.toFixed(1)}s
                from an interrupted microphone take. Recovering places it on
                its armed track.
              </p>
            )}
          </div>

          <div class="mt-6 flex items-center justify-end gap-3">
            <button
              class="h-9 rounded px-3 text-xs text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-danger) disabled:opacity-40"
              onClick={() => props.onDiscard()}
              disabled={props.busy}
            >
              Discard recovery
            </button>
            <button
              ref={recoverButton}
              class="h-9 rounded bg-(--color-accent) px-4 text-xs font-semibold text-(--color-bg) hover:brightness-110 disabled:opacity-40"
              onClick={() => props.onRecover()}
              disabled={props.busy}
            >
              {props.busy
                ? "Opening…"
                : props.draft.recording_draft
                  ? "Recover work + take"
                  : "Recover work"}
            </button>
          </div>
        </div>
      </section>
    </div>
  );
}
