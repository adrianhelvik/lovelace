import { Show, type JSX } from "solid-js";
import type { Track } from "../types";
import InlineEdit from "./InlineEdit";
import { menuItem, menuSeparator, menuSwatches, openContextMenu } from "../contextMenu";
import { CLIP_COLORS } from "./PianoRoll";
import { MeterBarV } from "./Meter";

interface Props {
  track: Track;
  /** Effective colour (the group's own colour, or a positional fallback). */
  color: string;
  width: number;
  height: number;
  /** Number of member tracks (shown when the group is collapsed). */
  childCount: number;
  /** When true, the folder won't be heard (muted, or something else is soloed
   *  and this isn't) — the header fades. */
  dimmed?: boolean;
  /** Loudest member's playback peak (linear) — a thin meter at the right edge
   *  while `playing`. */
  meterLevel?: () => number;
  playing?: boolean;
  selected: boolean;
  onSelect: (additive: boolean, toggle: boolean) => void;
  /** Toggle whether the member tracks are shown (stored on `track.collapsed`). */
  onToggleCollapse: () => void;
  onRename: (next: string) => void;
  onToggleMute: () => void;
  onToggleSolo: () => void;
  onChangeVolume: (v: number) => void;
  onChangeColor: (color: string | undefined) => void;
  /** Dissolve the group — members become top-level tracks. */
  onUngroup: () => void;
  /** Add a fresh track as a member of this group (inserted after its members). */
  onAddTrack: () => void;
  /** Delete the group track (members are ungrouped, not removed). */
  onRemove: () => void;
}

/** A folder/group track header — a slim bar above its member tracks. Shows a
 *  collapse caret, the group name, a master volume, M/S, and a context menu. */
export default function GroupHeader(props: Props): JSX.Element {
  const collapsed = () => !!props.track.collapsed; // here: "members hidden"
  const volume = () => props.track.volume ?? 1.0;

  function onHeaderClick(e: MouseEvent) {
    if ((e.target as HTMLElement).closest("input, button, select, [contenteditable]")) return;
    props.onSelect(e.shiftKey, e.metaKey || e.ctrlKey);
  }

  function onContextMenu(e: MouseEvent) {
    if ((e.target as HTMLElement).closest('input:not([type="range"]), textarea')) return;
    if (!props.selected) props.onSelect(false, false);
    openContextMenu(e, [
      menuItem(collapsed() ? "Show member tracks" : "Hide member tracks", () => props.onToggleCollapse()),
      menuItem(props.track.muted ? "Unmute group" : "Mute group", () => props.onToggleMute()),
      menuItem(props.track.solo ? "Unsolo group" : "Solo group", () => props.onToggleSolo()),
      menuSeparator,
      menuSwatches("Colour", CLIP_COLORS, props.track.color, props.onChangeColor, { clearLabel: "Auto colour" }),
      menuSeparator,
      menuItem("Add track to group", () => props.onAddTrack()),
      menuItem("Ungroup", () => props.onUngroup()),
      menuItem(
        "Delete group",
        () => {
          if (confirm(`Delete group "${props.track.name}"? Its tracks stay (ungrouped).`)) props.onRemove();
        },
        { danger: true },
      ),
    ]);
  }

  return (
    <div
      class="relative flex items-center gap-1.5 border-b border-(--color-border) shrink-0 sticky left-0 z-10 group/gh transition-opacity"
      classList={{
        "bg-(--color-panel-hi)": props.selected,
        "bg-(--color-surface)": !props.selected,
        "opacity-50": props.dimmed,
      }}
      style={{
        width: `${props.width}px`,
        height: `${props.height}px`,
        "box-shadow": `inset 3px 0 0 ${props.color}`,
      }}
      onContextMenu={onContextMenu}
      onClick={onHeaderClick}
    >
      <button
        class="ml-1.5 shrink-0 w-3.5 h-3.5 rounded text-[8px] leading-none text-(--color-text-muted) hover:text-(--color-text) hover:bg-(--color-panel-hi)"
        onClick={(e) => {
          e.stopPropagation();
          props.onToggleCollapse();
        }}
        title={collapsed() ? "show member tracks" : "hide member tracks"}
      >
        {collapsed() ? "▶" : "▼"}
      </button>
      <span class="shrink-0 text-[9px]" title="track group" style={{ color: props.color }}>▣</span>
      <span class="flex-1 min-w-0 text-xs font-semibold leading-tight">
        <InlineEdit value={props.track.name} onCommit={props.onRename} placeholder="group name" fullWidth />
      </span>
      <Show when={collapsed() && props.childCount > 0}>
        <span class="shrink-0 text-[9px] text-(--color-text-muted) font-mono">
          {props.childCount} trk
        </span>
      </Show>
      <input
        type="range"
        min="0"
        max="1.5"
        step="0.01"
        value={volume()}
        onInput={(e) => props.onChangeVolume(Number(e.currentTarget.value))}
        onClick={(e) => e.stopPropagation()}
        class="w-12 h-1 accent-(--color-accent) shrink-0"
        title={`group volume ${volume().toFixed(2)}`}
      />
      <div class="flex gap-0.5 shrink-0 pr-1.5">
        <button
          class="text-[10px] w-5 h-5 rounded font-semibold border transition-colors"
          classList={{
            "bg-(--color-panel) hover:bg-(--color-panel-hi) text-(--color-text-dim) border-(--color-border)": !props.track.muted,
            "bg-red-700 hover:bg-red-600 text-red-50 border-red-500": !!props.track.muted,
          }}
          onClick={(e) => {
            e.stopPropagation();
            props.onToggleMute();
          }}
          title={props.track.muted ? "unmute group" : "mute group"}
        >
          M
        </button>
        <button
          class="text-[10px] w-5 h-5 rounded font-semibold border transition-colors"
          classList={{
            "bg-(--color-panel) hover:bg-(--color-panel-hi) text-(--color-text-dim) border-(--color-border)": !props.track.solo,
            "bg-(--color-accent) hover:bg-(--color-accent-bright) text-[#18130a] border-(--color-accent-bright)": !!props.track.solo,
          }}
          onClick={(e) => {
            e.stopPropagation();
            props.onToggleSolo();
          }}
          title={props.track.solo ? "unsolo group" : "solo group"}
        >
          S
        </button>
      </div>
      <Show when={props.playing}>
        <div class="absolute right-0 top-0.5 bottom-0.5 w-1 pointer-events-none">
          <MeterBarV level={props.meterLevel?.() ?? 0} class="!w-1" />
        </div>
      </Show>
    </div>
  );
}
