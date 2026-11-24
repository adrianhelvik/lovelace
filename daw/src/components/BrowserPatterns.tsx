import { formatBars } from "../units";
import { For, Show, type JSX } from "solid-js";

import type { UserPattern } from "../patterns";
import { confirmAction } from "../choiceDialog";
import { menuItem, openContextMenu } from "../contextMenu";
import UiIcon from "./UiIcon";
import { asHandler } from "../asHandler";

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
        <div class="px-3 py-3 text-xs text-(--color-text-muted)" title="Right-click a clip and choose Save as phrase">
          No saved phrases
        </div>
      }
    >
      <Show
        when={patterns().length > 0}
        fallback={
          <p class="px-4 py-3 text-xs text-(--color-text-muted)">
            No matches
          </p>
        }
      >
        <ul class="py-1">
          <For each={patterns()}>
            {(pattern) => {
              const key = `pattern:${pattern.name}:${pattern.saved_at}`;
              const audition = () => props.onAudition(key, pattern);
              const removePattern = async () => {
                if (await confirmAction({ title: `Remove the saved phrase "${pattern.name}"?`, message: "You can't undo this.", confirmLabel: "Remove" })) {
                  if (props.auditionedKey === key) props.onCancel();
                  props.onRemove(pattern.name);
                }
              };
              return (
                <li
                  class="relative group/pattern"
                  onContextMenu={(event) => openContextMenu(event, [
                    menuItem("Remove", asHandler(removePattern), { danger: true }),
                  ])}
                >
                  <button
                    class="toggle w-full flex items-center gap-2 px-3 h-8 pr-7 text-left cursor-grab active:cursor-grabbing"
                    data-browser-audition
                    aria-pressed={props.auditionedKey === key}
                    onClick={audition}
                    onDblClick={props.onAccept}
                    onKeyDown={(event) =>
                      props.onCandidateKeyDown(event, key, audition)
                    }
                    title={`${formatBars(pattern.length_bars)} · ${pattern.notes.length} notes`}
                    draggable={true}
                    onDragStart={(event) => onPatternDragStart(event, pattern)}
                  >
                    <UiIcon name="pattern" size={17} class="shrink-0 text-(--color-accent-bright)/65" />
                    <span class="text-xs leading-tight truncate flex-1">{pattern.name}</span>
                    <UiIcon name="grip" size={12} class="shrink-0 text-(--color-text-muted)/45 opacity-0 group-hover/pattern:opacity-100" />
                  </button>
                  <button
                    class="absolute right-1 top-1 w-4 h-4 rounded text-[10px] text-(--color-text-muted) hover:text-(--color-danger) hover:bg-(--color-panel) opacity-0 group-hover/pattern:opacity-100 focus-visible:opacity-100 focus-visible:outline-2 focus-visible:outline-(--color-accent-bright)"
                    aria-label={`Remove saved phrase ${pattern.name}`}
                    onClick={(event) => {
                      event.stopPropagation();
                      void removePattern();
                    }}
                    title="Remove saved phrase"
                  >
                    <UiIcon name="close" size={12} />
                  </button>
                </li>
              );
            }}
          </For>
        </ul>
      </Show>
      <div class="px-3 py-2 border-t border-(--color-border)">
        <button
          class="h-7 w-7 flex items-center justify-center rounded text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
          onClick={() => props.onManage()}
          title="Manage saved phrases" aria-label="Manage saved phrases"
        >
          <UiIcon name="settings" size={15} />
        </button>
      </div>
    </Show>
  );
}
