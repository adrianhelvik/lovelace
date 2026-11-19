import { For, Show, createMemo, createSignal, onCleanup, onMount, type JSX } from "solid-js";
import type { Session } from "../types";
import { identifyChord } from "../chords";

interface Props {
  session: Session;
  onClose: () => void;
  /** Pick a clip — App should scroll the arrangement to it, drop it into the
   *  current selection, and close the finder. */
  onPick: (clipId: number) => void;
}

interface Row {
  clipId: number;
  trackName: string;
  label: string;
  bar: number; // 1-based for display
  comment: string;
}

/** ⌘F overlay listing every clip with a fuzzy text filter — typing into the
 *  input filters by track name + clip label + bar number, ↑/↓ moves the
 *  highlight, Enter picks. Mirrors VS Code's quick-open: small, keyboard-only,
 *  closes on Esc. */
export default function ClipFinder(props: Props): JSX.Element {
  const [query, setQuery] = createSignal("");
  const [cursor, setCursor] = createSignal(0);

  /** Every clip flattened, in track-then-time order. The auto label uses the
   *  same chord-detection heuristic as the clip body so what you read in the
   *  finder matches what you see on the arrangement. */
  const rows = createMemo<Row[]>(() => {
    const bpb = props.session.time_signature[0];
    const out: Row[] = [];
    for (const t of props.session.tracks) {
      if (t.is_group) continue;
      for (const c of t.clips) {
        let label = c.name ?? "";
        if (!label) {
          const pitches = c.notes.filter((n) => !n.muted).map((n) => n.pitch);
          if (pitches.length >= 2) {
            const chord = identifyChord(pitches);
            if (chord) label = chord;
          }
          if (!label) label = `${c.notes.length} note${c.notes.length === 1 ? "" : "s"}`;
        }
        out.push({
          clipId: c.id,
          trackName: t.name,
          label,
          bar: Math.floor(c.start_bars) + 1,
          comment: c.comment ?? "",
          // (bpb only used for sort tie-break below)
          ...{ _sort: c.start_bars * bpb },
        } as Row);
      }
    }
    return out.sort((a, b) => (a as any)._sort - (b as any)._sort);
  });

  const filtered = createMemo<Row[]>(() => {
    const q = query().trim().toLowerCase();
    if (q === "") return rows();
    return rows().filter((r) =>
      r.trackName.toLowerCase().includes(q) ||
      r.label.toLowerCase().includes(q) ||
      r.comment.toLowerCase().includes(q) ||
      `${r.bar}`.includes(q),
    );
  });

  function commit() {
    const list = filtered();
    if (list.length === 0) return;
    const c = Math.max(0, Math.min(list.length - 1, cursor()));
    props.onPick(list[c]!.clipId);
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      props.onClose();
      return;
    }
    if (e.key === "ArrowDown") {
      e.preventDefault();
      setCursor((c) => Math.min(filtered().length - 1, c + 1));
      return;
    }
    if (e.key === "ArrowUp") {
      e.preventDefault();
      setCursor((c) => Math.max(0, c - 1));
      return;
    }
    if (e.key === "Enter") {
      e.preventDefault();
      commit();
      return;
    }
  }

  onMount(() => {
    // Reset the cursor whenever the filter changes so the highlight stays in-range.
    window.addEventListener("keydown", onKey, true);
    onCleanup(() => window.removeEventListener("keydown", onKey, true));
  });

  return (
    <div
      class="absolute inset-0 z-50 flex items-start justify-center bg-(--color-scrim) backdrop-blur-sm pt-24 px-4"
      onClick={props.onClose}
      role="dialog"
      aria-modal="true"
      aria-label="find clip"
    >
      <div
        class="w-full max-w-[560px] max-h-[60vh] flex flex-col bg-(--color-surface) rounded-lg border border-(--color-border-strong) shadow-2xl overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <input
          ref={(el) => queueMicrotask(() => el.focus())}
          class="w-full bg-(--color-bg) text-sm px-4 py-3 border-b border-(--color-border) outline-none placeholder-(--color-text-muted)"
          placeholder="Find clip — track / name / bar"
          value={query()}
          onInput={(e) => {
            setQuery(e.currentTarget.value);
            setCursor(0);
          }}
        />
        <div class="flex-1 overflow-y-auto">
          <Show
            when={filtered().length > 0}
            fallback={
              <div class="px-4 py-3 text-xs text-(--color-text-muted)">
                {rows().length === 0
                  ? "No clips yet."
                  : `No matches for "${query()}".`}
              </div>
            }
          >
            <For each={filtered()}>
              {(row, i) => (
                <button
                  class="w-full flex items-center gap-3 text-left text-xs px-4 py-1.5 transition-colors"
                  classList={{
                    "bg-(--color-accent)/20 text-(--color-text)": i() === cursor(),
                    "text-(--color-text-dim) hover:bg-(--color-panel-hi) hover:text-(--color-text)": i() !== cursor(),
                  }}
                  onMouseEnter={() => setCursor(i())}
                  onClick={() => props.onPick(row.clipId)}
                >
                  <span class="flex-1 truncate font-medium">
                    {row.label}
                    <Show when={row.comment !== ""}>
                      <span class="ml-1.5 text-(--color-text-muted) text-[10px] font-normal">
                        📝 {row.comment.slice(0, 28)}{row.comment.length > 28 ? "…" : ""}
                      </span>
                    </Show>
                  </span>
                  <span class="text-(--color-text-muted) truncate min-w-0">{row.trackName}</span>
                  <span class="font-mono text-(--color-text-muted) tabular shrink-0 w-10 text-right">
                    bar {row.bar}
                  </span>
                </button>
              )}
            </For>
          </Show>
        </div>
        <div class="px-3 py-1.5 border-t border-(--color-border) text-[10px] text-(--color-text-muted) font-mono">
          ↑↓ navigate · Enter pick · Esc close · {filtered().length} of {rows().length} clip{rows().length === 1 ? "" : "s"}
        </div>
      </div>
    </div>
  );
}
