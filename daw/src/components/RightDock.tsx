import { For, type JSX } from "solid-js";
import UiIcon from "./UiIcon";
import type { RightDockLayout } from "../windowLayout";

export type DockTab = "track" | "mix";

const TABS: { id: DockTab; label: string }[] = [
  { id: "track", label: "Track" },
  { id: "mix", label: "Mix check" },
];

/** The panel on the right of the window, with one tab per panel. Only the
 *  chosen tab's panel shows. Both panels stay mounted, so the Mix check
 *  keeps its results while the Track tab shows. Closing the dock hides
 *  both. `layout` says whether it sits beside the song, and how wide, or
 *  under it. */
export default function RightDock(props: {
  tab: DockTab;
  onTab: (tab: DockTab) => void;
  onClose: () => void;
  track: JSX.Element;
  mix: JSX.Element;
  layout: RightDockLayout;
}): JSX.Element {
  return (
    <aside aria-label="Right dock"
      class="flex shrink-0 flex-col border-(--color-border-strong) bg-(--color-surface)"
      classList={{
        "h-full border-l": props.layout.side,
        "h-[42%] min-h-[220px] w-full border-t": !props.layout.side,
      }}
      style={{ width: props.layout.side ? `${props.layout.width}px` : undefined }}>
      <div class="flex h-9 shrink-0 items-end gap-1 border-b border-(--color-border) px-2" role="tablist" aria-label="Right dock tabs">
        <For each={TABS}>
          {(tab) => (
            <button role="tab" id={`right-dock-tab-${tab.id}`} aria-selected={props.tab === tab.id} aria-controls={`right-dock-${tab.id}`}
              class="border-b-2 px-3 pb-1.5 pt-2 text-xs transition-colors"
              classList={{
                "border-(--color-accent) text-(--color-text)": props.tab === tab.id,
                "border-transparent text-(--color-text-muted) hover:text-(--color-text)": props.tab !== tab.id,
              }}
              onClick={() => props.onTab(tab.id)}>
              {tab.label}
            </button>
          )}
        </For>
        <button class="icon-button mb-1 ml-auto h-6 w-6" aria-label="Close the right dock" title="Close · Esc" onClick={() => props.onClose()}>
          <UiIcon name="close" size={14} />
        </button>
      </div>
      <div id="right-dock-track" role="tabpanel" aria-labelledby="right-dock-tab-track" class="min-h-0 flex-1" classList={{ hidden: props.tab !== "track" }}>
        {props.track}
      </div>
      <div id="right-dock-mix" role="tabpanel" aria-labelledby="right-dock-tab-mix" class="flex min-h-0 flex-1" classList={{ hidden: props.tab !== "mix" }}>
        {props.mix}
      </div>
    </aside>
  );
}
