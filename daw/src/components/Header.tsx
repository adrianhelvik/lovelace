import { Show, type JSX } from "solid-js";
import { menuItem, menuSeparator, openContextMenu, type MenuItem } from "../contextMenu";
import UiIcon from "./UiIcon";

interface Props {
  projectName: string;
  onShowCommands?: () => void;
  /** Undo and redo buttons. Without them the buttons are left out. */
  onUndo?: () => void;
  onRedo?: () => void;
  canUndo?: boolean;
  canRedo?: boolean;
  isDirty?: boolean;
  bounceStatus?: string | null;
  onNew: () => void;
  onOpen: () => void;
  /** Opens the demo song. Without it the menu leaves the item out. */
  onOpenDemo?: () => void;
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
  /** The patch canvas toggle. Without it the button is left out. */
  patchOpen?: boolean;
  onTogglePatch?: () => void;
  videoOpen?: boolean;
  onToggleVideo?: () => void;
  browserOpen: boolean;
  onToggleBrowser: () => void;
  sourceOpen: boolean;
  onToggleSource: () => void;
}

function openMenu(event: MouseEvent, items: MenuItem[]) {
  const button = event.currentTarget as HTMLElement;
  const rect = button.getBoundingClientRect();
  openContextMenu(new MouseEvent("contextmenu", { clientX: rect.left, clientY: rect.bottom + 5 }), items, button);
}

export default function Header(props: Props): JSX.Element {
  const iconButton = "grid h-7 w-7 shrink-0 place-items-center rounded-md text-(--color-text-muted) transition-colors hover:bg-(--color-panel)/70 hover:text-(--color-text) focus-visible:outline focus-visible:outline-2 focus-visible:outline-(--color-accent)";
  const toggleButton = "toggle grid h-7 w-7 shrink-0 place-items-center rounded-md";
  return (
    <header class="flex h-9 shrink-0 items-center gap-1 border-b border-(--color-border) bg-(--color-surface) px-2">
      <button class={iconButton} aria-label="Project menu" aria-haspopup="menu" title="Project · new, open, save, export" onClick={(e) => openMenu(e, [
        menuItem("New project", props.onNew, { hint: "⌘N" }),
        menuItem("Open…", props.onOpen, { hint: "⌘O" }),
        ...(props.onOpenDemo ? [menuItem("Open demo song", props.onOpenDemo)] : []),
        ...props.recents.slice(0, 5).map((path) => menuItem(path.split("/").pop() ?? path, () => props.onOpenRecent(path))),
        menuSeparator,
        menuItem("Save", props.onSave, { hint: "⌘S" }),
        menuItem("Save as…", props.onSaveAs, { hint: "⌘⇧S" }),
        menuItem("Project details", props.onShowProjectInfo),
        menuSeparator,
        menuItem("Export audio…", props.onBounce, { hint: "⌘B" }),
        menuItem("Export stems…", props.onExportStems),
        menuItem("Export MIDI…", props.onExportMidi),
      ])}><UiIcon name="folder" size={16} /></button>
      <span class="mx-1 h-3.5 w-px bg-(--color-border)" aria-hidden="true" />
      <button class="flex min-w-0 items-center gap-1.5 rounded px-1.5 py-1 text-left hover:bg-(--color-panel)/45" onClick={() => props.onShowProjectInfo()} aria-label={`Project details · ${props.projectName}`} title="Project details">
        <span class="min-w-0 truncate text-[11px] font-medium text-(--color-text-dim)">{props.projectName}</span>
        <Show when={props.isDirty}><span class="h-1.5 w-1.5 shrink-0 rounded-full bg-(--color-accent-bright)" aria-label="Unsaved changes" /></Show>
      </button>
      <Show when={props.onUndo && props.onRedo}>
        <span class="mx-1 h-3.5 w-px bg-(--color-border)" aria-hidden="true" />
        <button class={`${iconButton} disabled:opacity-35`} aria-label="Undo" title="Undo · ⌘Z" disabled={!props.canUndo} onClick={() => props.onUndo!()}><UiIcon name="undo" size={15} /></button>
        <button class={`${iconButton} disabled:opacity-35`} aria-label="Redo" title="Redo · ⌘⇧Z" disabled={!props.canRedo} onClick={() => props.onRedo!()}><UiIcon name="redo" size={15} /></button>
      </Show>
      <Show when={props.bounceStatus}><span class="ml-1 max-w-48 truncate text-[10px] text-(--color-text-muted)" role="status">{props.bounceStatus}</span></Show>
      <span class="ml-auto" />
      <Show when={props.onToggleVideo}>
        <button class="toggle flex h-7 shrink-0 items-center gap-1.5 rounded-md px-2 text-[11px]" aria-pressed={!!props.videoOpen}
          onClick={() => props.onToggleVideo!()} title="Strøk video workspace"><UiIcon name="video" size={16} />Video</button>
        <span class="mx-1 h-3.5 w-px bg-(--color-border)" aria-hidden="true" />
      </Show>
      <button class={toggleButton} aria-label="Sounds" aria-pressed={props.browserOpen} onClick={() => props.onToggleBrowser()} title="Sounds · ⇧B"><UiIcon name="sound" size={16} /></button>
      <button class={toggleButton} aria-label="Mixer" aria-pressed={props.mixerOpen} onClick={() => props.onToggleMixer()} title="Mixer · ⇧M"><UiIcon name="mixer" size={16} /></button>
      <Show when={props.onTogglePatch}>
        <button class={toggleButton} aria-label="Patch canvas" aria-pressed={!!props.patchOpen} onClick={() => props.onTogglePatch!()} title="Patch canvas · ⇧P"><UiIcon name="patch" size={16} /></button>
      </Show>
      <button class={iconButton} aria-label="Workspace menu" aria-haspopup="menu" classList={{ "bg-(--color-accent)/12 text-(--color-accent-bright)": props.sourceOpen }} title="Workspace" onClick={(e) => openMenu(e, [
        menuItem("Source", props.onToggleSource, { hint: "⌘⇧L" }),
        menuItem("Sections", props.onShowSections),
        menuItem("Routing & buses", props.onShowBuses),
        ...(props.hasGraphSynths ? [menuItem("Synth graphs", props.onShowGraphSynths)] : []),
        ...(props.hasPreserved ? [menuItem("Preserved source", props.onShowPreserved)] : []),
        menuSeparator,
        menuItem("Keyboard shortcuts", props.onShowShortcuts, { hint: "?" }),
      ])}><UiIcon name="more" size={17} /></button>
      <Show when={props.onShowCommands}>
        <button class={iconButton} onClick={() => props.onShowCommands?.()} aria-label="Find a command" title="Find a command · ⌘K"><UiIcon name="search" size={16} /></button>
      </Show>
    </header>
  );
}
