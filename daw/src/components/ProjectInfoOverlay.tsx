import { onCleanup, onMount, type JSX } from "solid-js";

interface Props {
  title: string;
  author: string;
  notes: string;
  /** Read-only summary lines shown alongside the editable fields. */
  trackCount: number;
  clipCount: number;
  bpm: number;
  onChangeTitle: (next: string) => void;
  onChangeAuthor: (next: string) => void;
  onChangeNotes: (next: string) => void;
  onClose: () => void;
}

export default function ProjectInfoOverlay(props: Props): JSX.Element {
  function onKeyDown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.stopPropagation();
      props.onClose();
    }
  }
  onMount(() => {
    window.addEventListener("keydown", onKeyDown);
    onCleanup(() => window.removeEventListener("keydown", onKeyDown));
  });

  return (
    <div
      class="absolute inset-0 z-50 flex items-center justify-center bg-black/50 backdrop-blur-sm p-4"
      onClick={props.onClose}
      role="dialog"
      aria-modal="true"
      aria-labelledby="project-info-title"
    >
      <div
        class="w-full max-w-[560px] max-h-[90vh] flex flex-col bg-(--color-surface) rounded-lg border border-(--color-border-strong) shadow-2xl overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <header class="flex items-center px-5 py-3 border-b border-(--color-border) shrink-0">
          <h2 id="project-info-title" class="text-sm font-semibold">Project info</h2>
          <button
            class="ml-auto chip-button hover:chip-button-hover"
            onClick={props.onClose}
            aria-label="close project info (Esc)"
          >
            Close
          </button>
        </header>
        <div class="p-5 flex flex-col gap-3 text-xs overflow-y-auto">
          <label class="flex flex-col gap-1">
            <span class="text-(--color-text-muted) text-[11px] uppercase tracking-wider">Title</span>
            <input
              type="text"
              class="bg-(--color-bg) border border-(--color-border) focus:border-(--color-accent) outline-none rounded px-2 py-1.5 text-(--color-text)"
              value={props.title}
              placeholder="untitled"
              onInput={(e) => props.onChangeTitle(e.currentTarget.value)}
            />
          </label>
          <label class="flex flex-col gap-1">
            <span class="text-(--color-text-muted) text-[11px] uppercase tracking-wider">Author</span>
            <input
              type="text"
              class="bg-(--color-bg) border border-(--color-border) focus:border-(--color-accent) outline-none rounded px-2 py-1.5 text-(--color-text)"
              value={props.author}
              placeholder="—"
              onInput={(e) => props.onChangeAuthor(e.currentTarget.value)}
            />
          </label>
          <label class="flex flex-col gap-1">
            <span class="text-(--color-text-muted) text-[11px] uppercase tracking-wider">Notes</span>
            <textarea
              class="bg-(--color-bg) border border-(--color-border) focus:border-(--color-accent) outline-none rounded px-2 py-1.5 text-(--color-text) font-mono text-[11px] resize-y min-h-[120px]"
              value={props.notes}
              placeholder="session notes — credits, lyrics, automation cues, anything"
              onInput={(e) => props.onChangeNotes(e.currentTarget.value)}
            />
          </label>
          <div class="border-t border-(--color-border) pt-3 grid grid-cols-3 gap-3 text-(--color-text-dim)">
            <div>
              <div class="text-(--color-text-muted) text-[10px] uppercase tracking-wider">Tempo</div>
              <div class="font-mono">{props.bpm.toFixed(2)} BPM</div>
            </div>
            <div>
              <div class="text-(--color-text-muted) text-[10px] uppercase tracking-wider">Tracks</div>
              <div class="font-mono">{props.trackCount}</div>
            </div>
            <div>
              <div class="text-(--color-text-muted) text-[10px] uppercase tracking-wider">Clips</div>
              <div class="font-mono">{props.clipCount}</div>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
