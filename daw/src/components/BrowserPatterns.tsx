import { For, Show, type JSX } from "solid-js";

import type { UserPattern } from "../patterns";

interface Props {
  targetTrackId: number | null;
  query: string;
  patterns: UserPattern[];
  auditionedKey: string | null;
  onAudition: (key: string, pattern: UserPattern) => void;
  onAccept: () => void;
  onCancel: () => void;
  onCandidateKeyDown: (
    event: KeyboardEvent,
    key: string,
    audition: () => void,
  ) => void;
  onRemove: (name: string) => void;
  onManage: () => void;
}

const PATTERN_MIME = "application/x-lovelace-pattern";

function onPatternDragStart(event: DragEvent, pattern: UserPattern) {
  if (!event.dataTransfer) return;
  event.dataTransfer.setData(PATTERN_MIME, JSON.stringify(pattern));
  event.dataTransfer.setData("text/plain", pattern.name);
  event.dataTransfer.effectAllowed = "copy";
}

export default function BrowserPatterns(props: Props): JSX.Element {
  const patterns = () => {
    const query = props.query.trim().toLowerCase();
    return query === ""
      ? props.patterns
      : props.patterns.filter((pattern) =>
          pattern.name.toLowerCase().includes(query),
        );
  };

  return (
    <Show
      when={props.patterns.length > 0}
      fallback={
        <div class="px-4 py-3 text-xs text-(--color-text-muted)">
          No saved patterns yet. Right-click a clip → "Save notes as pattern…"
          to add one.
        </div>
      }
    >
      <Show
        when={patterns().length > 0}
        fallback={
          <p class="px-4 py-3 text-xs text-(--color-text-muted)">
            No patterns match “{props.query}”.
          </p>
        }
      >
        <ul class="py-1">
          <For each={patterns()}>
            {(pattern) => {
              const key = `pattern:${pattern.name}:${pattern.saved_at}`;
              const audition = () => props.onAudition(key, pattern);
              return (
                <li class="relative group/pattern">
                  <button
                    class="w-full flex flex-col items-start px-3 py-1.5 pr-7 text-left hover:bg-(--color-panel-hi) text-(--color-text-dim) hover:text-(--color-text) transition-colors cursor-grab active:cursor-grabbing disabled:opacity-40 disabled:cursor-not-allowed"
                    classList={{
                      "bg-(--color-accent)/15 text-(--color-text) ring-1 ring-inset ring-(--color-accent)/50":
                        props.auditionedKey === key,
                    }}
                    data-browser-audition
                    aria-pressed={props.auditionedKey === key}
                    onClick={audition}
                    onDblClick={props.onAccept}
                    onKeyDown={(event) =>
                      props.onCandidateKeyDown(event, key, audition)
                    }
                    title="Click to preview on the target track. Double-click or press Enter again to replace the selected clip's notes. Drag onto a clip to apply directly."
                    disabled={props.targetTrackId == null}
                    draggable={true}
                    onDragStart={(event) => onPatternDragStart(event, pattern)}
                  >
                    <span class="text-xs leading-tight">{pattern.name}</span>
                    <span class="text-[10px] text-(--color-text-muted) tabular">
                      {pattern.length_bars} bar
                      {pattern.length_bars === 1 ? "" : "s"} ·{" "}
                      {pattern.notes.length} note
                      {pattern.notes.length === 1 ? "" : "s"}
                    </span>
                  </button>
                  <button
                    class="absolute right-1 top-1 w-4 h-4 rounded text-[10px] text-(--color-text-muted) hover:text-red-300 hover:bg-(--color-panel) opacity-0 group-hover/pattern:opacity-100"
                    onClick={(event) => {
                      event.stopPropagation();
                      if (confirm(`Remove pattern "${pattern.name}"?`)) {
                        if (props.auditionedKey === key) props.onCancel();
                        props.onRemove(pattern.name);
                      }
                    }}
                    title="remove user pattern"
                  >
                    ✕
                  </button>
                </li>
              );
            }}
          </For>
        </ul>
      </Show>
      <div class="px-3 py-2 border-t border-(--color-border)">
        <button
          class="w-full chip-button hover:chip-button-hover text-[11px]"
          onClick={props.onManage}
        >
          Manage patterns…
        </button>
      </div>
    </Show>
  );
}
