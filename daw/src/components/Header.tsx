import { Show, createSignal, onCleanup, onMount, type JSX } from "solid-js";
import { menuItem, menuSeparator, openContextMenu } from "../contextMenu";

interface Props {
  projectName: string;
  isDirty?: boolean;
  bounceStatus?: string | null;
  onNew: () => void;
  onOpen: () => void;
  onSave: () => void;
  onSaveAs: () => void;
  onBounce: () => void;
  onExportStems: () => void;
  onExportMidi: () => void;
  onShowShortcuts: () => void;
  onShowProjectInfo: () => void;
  onShowSections: () => void;
  onShowBuses: () => void;
  /** Whether the project has any graph synths (gates the 'Synths' button). */
  hasGraphSynths: boolean;
  onShowGraphSynths: () => void;
  /** Whether the project has any preserved verbatim .lace regions. */
  hasPreserved: boolean;
  onShowPreserved: () => void;
  /** Most-recent-first list of project file paths. Empty hides the menu. */
  recents: string[];
  /** Open a recent project at `path` (no file dialog). */
  onOpenRecent: (path: string) => void;
  mixerOpen: boolean;
  onToggleMixer: () => void;
  browserOpen: boolean;
  onToggleBrowser: () => void;
  sourceOpen: boolean;
  onToggleSource: () => void;
}

function basename(path: string): string {
  const slash = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return slash >= 0 ? path.slice(slash + 1) : path;
}

export default function Header(props: Props): JSX.Element {
  const [recentsOpen, setRecentsOpen] = createSignal(false);
  let recentsPopRef: HTMLDivElement | undefined;

  // Close the recents popover on outside click / Escape.
  function onDocClick(e: MouseEvent) {
    if (!recentsOpen()) return;
    if (recentsPopRef && e.target instanceof Node && recentsPopRef.contains(e.target)) return;
    setRecentsOpen(false);
  }
  function onDocKey(e: KeyboardEvent) {
    if (e.key === "Escape" && recentsOpen()) setRecentsOpen(false);
  }
  onMount(() => {
    window.addEventListener("mousedown", onDocClick);
    window.addEventListener("keydown", onDocKey);
    onCleanup(() => {
      window.removeEventListener("mousedown", onDocClick);
      window.removeEventListener("keydown", onDocKey);
    });
  });

  return (
    <header class="flex items-center gap-3 px-5 py-2.5 bg-(--color-surface) border-b border-(--color-border) shrink-0 flex-wrap">
      <div class="flex items-center gap-2">
        <span class="inline-block w-2 h-2 rounded-full bg-(--color-accent)" />
        <h1 class="text-sm font-semibold tracking-tight">Lovelace DAW</h1>
      </div>
      <div class="flex items-center gap-1.5">
        <span class="text-xs text-(--color-text-muted)">·</span>
        <button
          class="text-xs text-(--color-text-dim) hover:text-(--color-text) transition-colors"
          onClick={props.onShowProjectInfo}
          title="project info — title, author, notes"
        >
          {props.projectName}
          {props.isDirty ? "*" : ""}
        </button>
      </div>
      <div class="ml-auto flex items-center gap-1.5">
        {props.bounceStatus && (
          <span class="text-xs text-(--color-text-muted) mr-2">
            {props.bounceStatus}
          </span>
        )}
        <button
          class="chip-button hover:chip-button-hover"
          onClick={props.onNew}
          title="start a blank project"
        >
          New
        </button>
        <button
          class="chip-button hover:chip-button-hover"
          onClick={props.onOpen}
          title="open a .lvld project, import a .mid, or audition a .lace script"
        >
          Open…
        </button>
        <Show when={props.recents.length > 0}>
          <div class="relative" ref={recentsPopRef}>
            <button
              class="chip-button hover:chip-button-hover"
              classList={{ "bg-(--color-accent) text-[#18130a] border-(--color-accent-bright)": recentsOpen() }}
              onClick={() => setRecentsOpen((v) => !v)}
              title="recently opened projects"
            >
              Recent ▾
            </button>
            <Show when={recentsOpen()}>
              <div class="absolute top-full right-0 mt-1 z-30 min-w-64 max-w-96 bg-(--color-surface) border border-(--color-border-strong) rounded shadow-lg py-1 text-xs">
                {props.recents.map((p) => (
                  <button
                    class="w-full text-left px-3 py-1.5 hover:bg-(--color-panel-hi) flex flex-col"
                    onClick={() => {
                      setRecentsOpen(false);
                      props.onOpenRecent(p);
                    }}
                    title={p}
                  >
                    <span class="text-(--color-text) truncate">{basename(p)}</span>
                    <span class="text-[10px] text-(--color-text-muted) truncate font-mono">{p}</span>
                  </button>
                ))}
              </div>
            </Show>
          </div>
        </Show>
        <button
          class="chip-button hover:chip-button-hover"
          onClick={props.onSave}
          onContextMenu={(e) => {
            openContextMenu(e, [
              menuItem("Save", props.onSave, { hint: "⌘S" }),
              menuItem("Save as…", props.onSaveAs, { hint: "⌘⇧S" }),
            ]);
          }}
          title="save (right-click for Save As…)"
        >
          Save
        </button>
        <button
          class="chip-button hover:chip-button-hover flex items-center gap-1"
          onClick={(e) => {
            const r = e.currentTarget.getBoundingClientRect();
            const synth = new MouseEvent("contextmenu", {
              clientX: r.left,
              clientY: r.bottom + 2,
              bubbles: true,
            });
            openContextMenu(synth, [
              menuItem("Bounce to WAV…", props.onBounce, { hint: "⌘B" }),
              menuItem("Export stems (per-track WAV)…", props.onExportStems),
              menuSeparator,
              menuItem("Export MIDI (.mid)…", props.onExportMidi),
            ]);
          }}
          title="export the session"
          aria-label="export menu"
        >
          Export <span class="text-[9px]">▾</span>
        </button>
        <span class="w-px h-4 bg-(--color-border) mx-1" />
        <button
          class="chip-button hover:chip-button-hover"
          classList={{ "bg-(--color-accent) text-[#18130a] border-(--color-accent-bright)": props.browserOpen }}
          onClick={props.onToggleBrowser}
          title="show / hide the browser sidebar (B)"
        >
          Browser
        </button>
        <button
          class="chip-button hover:chip-button-hover"
          classList={{ "bg-(--color-accent) text-[#18130a] border-(--color-accent-bright)": props.mixerOpen }}
          onClick={props.onToggleMixer}
          title="show the mixer (M)"
        >
          Mixer
        </button>
        <button
          class="chip-button hover:chip-button-hover"
          classList={{ "bg-(--color-accent) text-[#18130a] border-(--color-accent-bright)": props.sourceOpen }}
          onClick={props.onToggleSource}
          title="show the Lovelace source workspace (⌘/Ctrl-Shift-L)"
        >
          Source
        </button>
        <button
          class="chip-button hover:chip-button-hover"
          onClick={props.onShowSections}
          title="sections — per-section mix overrides (verse/chorus levels, pans, transpose, swing)"
        >
          Sections
        </button>
        <button
          class="chip-button hover:chip-button-hover"
          onClick={props.onShowBuses}
          title="buses & master mix — summing groups with their own FX, sends, sidechain ducking"
        >
          Buses
        </button>
        <Show when={props.hasGraphSynths}>
          <button
            class="chip-button hover:chip-button-hover"
            onClick={props.onShowGraphSynths}
            title="graph synths — edit node-graph synth bodies"
          >
            Synths
          </button>
        </Show>
        <Show when={props.hasPreserved}>
          <button
            class="chip-button hover:chip-button-hover w-7"
            onClick={props.onShowPreserved}
            title="preserved .lace regions — verbatim source that round-trips byte-for-byte"
            aria-label="show preserved .lace regions"
          >
            ⓘ
          </button>
        </Show>
        <button
          class="chip-button hover:chip-button-hover w-7"
          onClick={props.onShowShortcuts}
          title="keyboard shortcuts (?)"
          aria-label="show keyboard shortcuts"
        >
          ?
        </button>
      </div>
    </header>
  );
}
