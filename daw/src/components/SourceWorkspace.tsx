import {
  Show,
  batch,
  createEffect,
  createMemo,
  createSignal,
  onMount,
  untrack,
  type JSX,
} from "solid-js";

import { confirmAction } from "../choiceDialog";
import type { RecoverableSourceDraft } from "../recovery";

interface Props {
  source: string;
  loading: boolean;
  loadError: string | null;
  /** A local draft retained across panel closure or restored after a crash. */
  initialDraft?: RecoverableSourceDraft | null;
  onDraftChange?: (draft: RecoverableSourceDraft | null) => void;
  onApplyAndPlay: (source: string) => Promise<string>;
  onClose: () => void;
}

function errorText(error: unknown): string {
  return String(error).replace(/^Error:\s*/, "");
}

/** A guarded draft surface: GUI/project state remains on the last valid
 * program until parse + import + native graph construction all succeed. */
export default function SourceWorkspace(props: Props): JSX.Element {
  // The draft and the source it started from are taken once. The effect below
  // follows the source from then on.
  const initialDraft = props.initialDraft;
  const initialSource = untrack(() => props.source);
  const [draft, setDraft] = createSignal(initialDraft?.text ?? initialSource);
  const [baseline, setBaseline] = createSignal(
    initialDraft?.baseline ?? initialSource,
  );
  const [guiChanged, setGuiChanged] = createSignal(
    initialDraft != null && initialDraft.baseline !== initialSource,
  );
  const [applying, setApplying] = createSignal(false);
  const [applyError, setApplyError] = createSignal<string | null>(null);
  const [applied, setApplied] = createSignal(false);
  let editor: HTMLTextAreaElement | undefined;

  const dirty = createMemo(() => draft() !== baseline());
  const lineCount = createMemo(() => draft().split("\n").length);

  // Follow GUI edits while the source has no local draft. Once the user has
  // typed, preserve their work and surface the conflict instead of overwriting.
  createEffect(() => {
    const incoming = props.source;
    const previous = untrack(baseline);
    if (incoming === previous) {
      setGuiChanged(false);
      return;
    }
    if (untrack(draft) === previous) {
      setBaseline(incoming);
      setDraft(incoming);
      setGuiChanged(false);
      setApplied(false);
    } else {
      setGuiChanged(true);
      setApplied(false);
    }
  });

  createEffect(() => {
    props.onDraftChange?.(
      dirty() ? { text: draft(), baseline: baseline() } : null,
    );
  });

  onMount(() => queueMicrotask(() => editor?.focus()));

  async function resetFromGui() {
    if (
      dirty() &&
      !(await confirmAction({
        title: "Discard your source edits?",
        message: "The editor goes back to the source of the current project. You can't undo this.",
        confirmLabel: "Discard",
      }))
    ) {
      return;
    }
    setDraft(props.source);
    setBaseline(props.source);
    setGuiChanged(false);
    setApplyError(null);
    setApplied(false);
    queueMicrotask(() => editor?.focus());
  }

  function requestClose() {
    // Closing is only a workspace change. The parent keeps a dirty draft so
    // switching to Browser/Arrangement cannot silently discard source work.
    props.onClose();
  }

  async function applyAndPlay() {
    if (applying() || props.loading || draft().trim() === "") return;
    const submitted = draft();
    setApplying(true);
    setApplyError(null);
    setApplied(false);
    try {
      const canonical = await props.onApplyAndPlay(submitted);
      // Compilation and playback can take long enough to continue composing.
      // Only normalize the submitted draft; newer text stays recoverable.
      const continuedEditing = draft() !== submitted;
      batch(() => {
        setBaseline(canonical);
        if (!continuedEditing) setDraft(canonical);
        setGuiChanged(false);
        setApplied(!continuedEditing);
      });
    } catch (error) {
      setApplyError(errorText(error));
    } finally {
      setApplying(false);
    }
  }

  function insertIndent(target: HTMLTextAreaElement) {
    const start = target.selectionStart;
    const end = target.selectionEnd;
    const next = `${draft().slice(0, start)}  ${draft().slice(end)}`;
    setDraft(next);
    setApplyError(null);
    setApplied(false);
    queueMicrotask(() => {
      target.setSelectionRange(start + 2, start + 2);
    });
  }

  function onEditorKeyDown(event: KeyboardEvent) {
    const mod = event.metaKey || event.ctrlKey;
    if (mod && event.key === "Enter") {
      event.preventDefault();
      void applyAndPlay();
      return;
    }
    if (mod && event.shiftKey && (event.key === "l" || event.key === "L")) {
      event.preventDefault();
      requestClose();
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      requestClose();
      return;
    }
    if (event.key === "Tab" && !mod && !event.altKey) {
      event.preventDefault();
      insertIndent(event.currentTarget as HTMLTextAreaElement);
    }
  }

  return (
    <aside
      class="w-[46vw] min-w-[420px] max-w-[720px] min-h-0 shrink-0 flex flex-col bg-(--color-surface) border-l border-(--color-border-strong)"
      aria-label="Lovelace source workspace"
    >
      <header class="shrink-0 flex items-center gap-2 px-3 py-2 border-b border-(--color-border)">
        <div class="min-w-0">
          <h2 class="text-xs font-semibold text-(--color-text)">Lovelace source</h2>
          <p class="text-[10px] text-(--color-text-muted)">
            {lineCount()} {lineCount() === 1 ? "line" : "lines"}
            {" · last valid project keeps playing on error"}
          </p>
        </div>
        <button
          class="ml-auto chip-button hover:chip-button-hover h-8"
          onClick={() => { void resetFromGui(); }}
          disabled={props.loading || (!dirty() && !guiChanged())}
          title="discard the draft and emit the current GUI state"
        >
          Reset from GUI
        </button>
        <button
          class="h-8 rounded border border-(--color-accent-bright) bg-(--color-accent) px-3 text-xs font-semibold text-(--color-bg) hover:brightness-110 disabled:opacity-40"
          onClick={() => void applyAndPlay()}
          disabled={props.loading || applying() || draft().trim() === ""}
          title="parse, compile, update the GUI, and play (⌘/Ctrl-Enter)"
        >
          {applying() ? "Checking…" : "Apply & play"}
        </button>
        <button
          class="w-8 h-8 rounded text-(--color-text-muted) hover:text-(--color-text) hover:bg-(--color-panel-hi)"
          onClick={requestClose}
          title="close source (⌘/Ctrl-Shift-L)"
          aria-label="close source workspace"
        >
          ✕
        </button>
      </header>

      <Show
        when={!props.loading}
        fallback={
          <div class="flex-1 flex items-center justify-center text-xs text-(--color-text-muted)">
            Emitting the current project…
          </div>
        }
      >
        <Show
          when={!props.loadError}
          fallback={
            <div class="m-3 rounded border border-(--color-danger-border) bg-(--color-danger-tint) p-3 text-xs text-(--color-danger)" role="alert">
              Source is unavailable: {props.loadError}
            </div>
          }
        >
          <textarea
            ref={editor}
            class="flex-1 min-h-0 resize-none bg-(--color-bg) px-4 py-3 font-mono text-[12px] leading-5 text-(--color-text) outline-none selection:bg-(--color-accent)/40"
            aria-label="Lovelace source editor"
            value={draft()}
            onInput={(event) => {
              setDraft(event.currentTarget.value);
              setApplyError(null);
              setApplied(false);
            }}
            onKeyDown={onEditorKeyDown}
            spellcheck={false}
            wrap="off"
          />
          <footer class="shrink-0 min-h-10 border-t border-(--color-border) px-3 py-2 text-[11px]">
            <Show when={applyError()}>
              {(message) => (
                <pre class="max-h-28 overflow-auto whitespace-pre-wrap text-(--color-danger)" role="alert">
                  {message()}
                </pre>
              )}
            </Show>
            <Show when={!applyError() && applying()}>
              <p class="text-(--color-accent-bright)" role="status">
                Parsing, importing, and constructing the native audio graph…
              </p>
            </Show>
            <Show when={!applyError() && !applying() && guiChanged()}>
              <p class="text-(--color-warning)" role="status">
                The GUI changed after this draft began. Apply replaces it; Reset picks up the GUI version.
              </p>
            </Show>
            <Show when={!applyError() && !applying() && !guiChanged() && dirty()}>
              <p class="text-(--color-text-muted)" role="status">
                Draft not applied · ⌘/Ctrl-Enter checks and plays it
              </p>
            </Show>
            <Show when={!applyError() && !applying() && !guiChanged() && !dirty()}>
              <p class="text-(--color-text-muted)" role="status">
                {applied() ? "Applied and playing" : "Source and GUI are in sync"}
              </p>
            </Show>
          </footer>
        </Show>
      </Show>
    </aside>
  );
}
