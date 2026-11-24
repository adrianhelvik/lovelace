import {
  For,
  Show,
  createEffect,
  createMemo,
  createSignal,
  onCleanup,
  onMount,
  type JSX,
} from "solid-js";
import type { EffectSpec, Track } from "../types";
import { FAV_CATEGORY, INSTRUMENT_PRESETS, PRESET_CATEGORIES, PRESET_NAME_MIME, USER_CATEGORY } from "../presets";
import type { InstrumentPreset } from "../presets";
import type { UserEffectChain } from "../effects";
import type { UserPattern } from "../patterns";
import { confirmAction } from "../choiceDialog";
import { menuItem, menuSeparator, openContextMenu } from "../contextMenu";
import BrowserEffects from "./BrowserEffects";
import BrowserPatterns from "./BrowserPatterns";
import BrowserAuditionBar from "./BrowserAuditionBar";
import BrowserFiles, { type PickedFile } from "./BrowserFiles";
import type { AudioFileInfo, FileBrowserApi } from "../fileBrowser";
import UiIcon from "./UiIcon";
import { invoke } from "@tauri-apps/api/core";
import { matchesLocalSoundSearch } from "../soundSearch";
import { asHandler } from "../asHandler";

type Tab = "instruments" | "effects" | "patterns" | "files";

interface Props {
  tracks: Track[];
  /** Which track receives the next click; the user picks via selection or the
   *  in-panel dropdown. `null` deliberately means no destination. */
  targetTrackId: number | null;
  onChangeTarget: (trackId: number | null) => void;
  /** Audition without changing the canonical session or undo history. */
  onAuditionPreset: (trackId: number, expression: string) => void;
  /** Commit an auditioned preset as one undoable edit. */
  onApplyPreset: (trackId: number, expression: string) => void;
  /** Preview a sound without an existing track. Paired with
   * `onCreatePhraseFromPreset` to expose the New phrase destination. */
  onAuditionStandalonePreset?: (expression: string, name?: string) => void;
  /** Create a new phrase only after the standalone preview is accepted. */
  onCreatePhraseFromPreset?: (expression: string, name: string) => void;
  /** Audition effects through an isolated candidate chain. */
  onAuditionEffects: (trackId: number, effects: EffectSpec[]) => void;
  /** Commit previewed effects as one undoable chain edit. */
  onApplyEffects: (trackId: number, effects: EffectSpec[]) => void;
  /** Release anything currently sounding in the Browser preview engine. */
  onStopBrowserAudition: () => void;
  /** User-saved presets (loaded from localStorage by App). */
  userPresets: InstrumentPreset[];
  /** Remove a user preset by name (the trash button next to each User row). */
  onRemoveUserPreset: (name: string) => void;
  /** User-saved effect chains. */
  userEffectChains: UserEffectChain[];
  onRemoveUserEffectChain: (name: string) => void;
  /** Favourite preset names (by preset.name). */
  favorites: ReadonlySet<string>;
  /** Toggle a preset's favourite status. */
  onToggleFavorite: (name: string) => void;
  /** User-saved MIDI patterns (newest-first). */
  userPatterns: UserPattern[];
  /** Audition a saved pattern through the destination track without editing. */
  onAuditionPattern: (trackId: number, pattern: UserPattern) => void;
  /** Apply a pattern to the *current* clip selection (App resolves "current"
   *  and shows the resize confirmation). */
  onApplyPattern: (pattern: UserPattern) => void;
  /** Remove a saved pattern by name. */
  onRemoveUserPattern: (name: string) => void;
  /** Open the standalone Pattern Manager modal — full rename / delete UI. */
  onOpenPatternManager: () => void;
  onClose: () => void;
  /** The folders of audio files of the Files tab. Without it the tab is
   *  not shown. */
  files?: FileBrowserApi;
  /** Play the audio file at `path`, `seconds` long, at `levelDb`, without
   *  changing the song. */
  onAuditionFile?: (path: string, seconds: number, levelDb: number) => void;
  /** Add the audio file at `path` to the song at the playhead. */
  onPlaceFile?: (path: string) => void;
  /** Current sidebar width in px (persisted by App). */
  width: number;
  /** Live width update during drag; App debounces persistence. */
  onResize: (width: number) => void;
}

const MIN_BROWSER_WIDTH = 200;
const MAX_BROWSER_WIDTH = 520;
const SUGGESTED_CATEGORY = "Suggested sounds";

interface AuditionedInstrument {
  kind: "instrument";
  trackId: number | null;
  name: string;
  expression: string;
}

interface AuditionedEffects {
  kind: "effects";
  trackId: number;
  key: string;
  name: string;
  effects: EffectSpec[];
  acceptLabel: string;
  previewing: boolean;
  previewKind: "notes" | "audio" | null;
}

interface AuditionedPattern {
  kind: "pattern";
  trackId: number;
  key: string;
  name: string;
  pattern: UserPattern;
  previewing: boolean;
}

interface AuditionedFile {
  kind: "file";
  trackId: number | null;
  name: string;
  file: PickedFile;
}

/** Where the preview level of the Files tab is kept between runs. */
const FILE_LEVEL_KEY = "lovelace.filePreviewLevel";

function storedFileLevel(): number {
  try {
    const stored = Number(localStorage.getItem(FILE_LEVEL_KEY));
    return localStorage.getItem(FILE_LEVEL_KEY) != null && Number.isFinite(stored) ? Math.max(-30, Math.min(6, stored)) : 0;
  } catch {
    return 0;
  }
}

type AuditionedChoice =
  | AuditionedFile
  | AuditionedInstrument
  | AuditionedEffects
  | AuditionedPattern;

/** Persistent, target-aware library for auditioning instruments and adding
 * effects or patterns without leaving the arrangement. */
export default function BrowserSidebar(props: Props): JSX.Element {
  const [tab, setTab] = createSignal<Tab>("instruments");
  const tabButtons = () => {
    const buttons: { key: Tab; icon: string; label: string }[] = [
      { key: "instruments", icon: "sound", label: "Sounds" },
      { key: "effects", icon: "effects", label: "Effects" },
      { key: "patterns", icon: "pattern", label: "Saved phrases" },
    ];
    if (props.files) buttons.push({ key: "files", icon: "folder", label: "Files" });
    return buttons;
  };
  const [openCats, setOpenCats] = createSignal<ReadonlySet<string>>(
    // Open Favourites + User by default (when populated) and the first three
    // built-in categories.
    new Set([FAV_CATEGORY, USER_CATEGORY, ...PRESET_CATEGORIES.slice(0, 3)]),
  );
  const [query, setQuery] = createSignal("");
  const [soundSearchAvailable, setSoundSearchAvailable] = createSignal(false);
  const [soundSearchPending, setSoundSearchPending] = createSignal(false);
  const [soundSearchError, setSoundSearchError] = createSignal(false);
  const [suggestedPresetIds, setSuggestedPresetIds] = createSignal<string[]>([]);
  let soundSearchRequest = 0;
  const [auditionedChoice, setAuditionedChoice] =
    createSignal<AuditionedChoice | null>(null);
  const [fileLevel, setFileLevel] = createSignal(storedFileLevel());
  /** Whether the picked file still sounds. A click on it then stops it. */
  const [fileSounding, setFileSounding] = createSignal(false);
  let fileSoundingTimer: ReturnType<typeof setTimeout> | undefined;
  let fileAuditionRequest = 0;
  onCleanup(() => clearTimeout(fileSoundingTimer));
  let sidebar: HTMLElement | undefined;
  let searchInput: HTMLInputElement | undefined;
  onMount(() => queueMicrotask(() => {
    if (!sidebar?.contains(document.activeElement)) searchInput?.focus();
  }));
  onMount(() => {
    let mounted = true;
    void (async () => {
      try {
        const available = await invoke<boolean>("sound_search_available");
        if (mounted) setSoundSearchAvailable(available === true);
      } catch {
        if (mounted) setSoundSearchAvailable(false);
      }
    })();
    onCleanup(() => { mounted = false; soundSearchRequest++; });
  });
  const q = () => query().trim().toLowerCase();
  const searching = () => q() !== "";
  const hit = (...fields: string[]) => {
    if (!searching()) return true;
    return matchesLocalSoundSearch(q(), fields);
  };

  createEffect(() => {
    query(); tab();
    soundSearchRequest++;
    setSoundSearchPending(false);
    setSoundSearchError(false);
    setSuggestedPresetIds([]);
  });

  async function searchSounds() {
    const semanticQuery = query().trim().slice(0, 300);
    if (!semanticQuery || tab() !== "instruments" || !soundSearchAvailable()) return;
    const request = ++soundSearchRequest;
    setSoundSearchPending(true);
    setSoundSearchError(false);
    try {
      const ranked = await invoke<string[]>("search_sounds", {
        query: semanticQuery,
        candidates: INSTRUMENT_PRESETS.map((preset, index) => ({
          id: `preset:${index}`,
          name: preset.name,
          category: preset.category,
          description: preset.description,
        })),
      });
      if (request !== soundSearchRequest || tab() !== "instruments" || query().trim().slice(0, 300) !== semanticQuery) return;
      const valid = new Set(INSTRUMENT_PRESETS.map((_, index) => `preset:${index}`));
      setSuggestedPresetIds([...new Set(Array.isArray(ranked) ? ranked : [])].filter((id) => valid.has(id)));
    } catch {
      if (request === soundSearchRequest) setSoundSearchError(true);
    } finally {
      if (request === soundSearchRequest) setSoundSearchPending(false);
    }
  }

  function cancelSoundSearch() {
    soundSearchRequest++;
    setSoundSearchPending(false);
  }

  // Favourites pinned above User, which pins above the built-in categories.
  const allCategories = createMemo(() => {
    const cats: string[] = [];
    if (suggestedPresetIds().length > 0) cats.push(SUGGESTED_CATEGORY);
    if (props.favorites.size > 0) cats.push(FAV_CATEGORY);
    if (props.userPresets.length > 0) cats.push(USER_CATEGORY);
    return [...cats, ...PRESET_CATEGORIES];
  });
  const allPresets = createMemo<InstrumentPreset[]>(() => [
    ...props.userPresets,
    ...INSTRUMENT_PRESETS,
  ]);
  /** Instrument presets in `cat` matching the current filter. The synthetic
   *  Favorites category collects favourited presets from anywhere. */
  const presetsIn = (cat: string) => {
    if (cat === SUGGESTED_CATEGORY) return suggestedPresetIds().flatMap((id) => {
      const index = Number(id.slice("preset:".length));
      return INSTRUMENT_PRESETS[index] ?? [];
    });
    if (cat === FAV_CATEGORY) {
      return allPresets().filter(
        (preset) =>
          props.favorites.has(preset.name) &&
          hit(preset.name, preset.description, preset.category),
      );
    }
    return allPresets().filter(
      (preset) =>
        preset.category === cat &&
        hit(preset.name, preset.description, preset.category),
    );
  };
  /** Open while searching (so matches are visible) or when expanded manually. */
  const catOpen = (cat: string) => searching() || openCats().has(cat);

  function toggleCat(cat: string) {
    setOpenCats((s) => {
      const n = new Set(s);
      n.has(cat) ? n.delete(cat) : n.add(cat);
      return n;
    });
  }

  /** Resolve only an explicit, still-existing target. Browsing must never
   * silently rewrite the first track because selection context was lost. */
  const effectiveTargetId = createMemo<number | null>(() => {
    const explicit = props.targetTrackId;
    if (explicit != null && props.tracks.some((t) => t.id === explicit))
      return explicit;
    return null;
  });

  const standaloneAvailable = () =>
    props.onAuditionStandalonePreset != null &&
    props.onCreatePhraseFromPreset != null;

  const targetTrackName = () => {
    const choice = auditionedChoice();
    if (choice?.kind === "instrument" && choice.trackId == null) return "New phrase";
    if (choice?.kind === "file") return "the song";
    return props.tracks.find((track) => track.id === choice?.trackId)?.name ?? "track";
  };

  function auditionMessage(choice: AuditionedChoice): string | undefined {
    if (choice.kind === "effects" && choice.previewKind === "audio") {
      return "Previewing first audio clip with ";
    }
    if (choice.kind === "instrument" || choice.kind === "file" || choice.previewing) return undefined;
    return choice.kind === "effects"
      ? "Ready to add (audio preview unavailable) "
      : "Ready to use (audio preview unavailable) ";
  }

  function auditionAcceptLabel(choice: AuditionedChoice): string {
    if (choice.kind === "instrument") return choice.trackId == null ? "Create phrase" : "Use sound";
    if (choice.kind === "file") return "Add at playhead";
    return choice.kind === "effects" ? choice.acceptLabel : "Use phrase";
  }

  function auditionedEffectKey(): string | null {
    const choice = auditionedChoice();
    return choice?.kind === "effects" ? choice.key : null;
  }

  function auditionedPatternKey(): string | null {
    const choice = auditionedChoice();
    return choice?.kind === "pattern" ? choice.key : null;
  }

  function isAuditioning(preset: InstrumentPreset) {
    const current = auditionedChoice();
    return (
      current?.kind === "instrument" &&
      current.trackId === effectiveTargetId() &&
      current.expression === preset.expression
    );
  }

  function auditionInstrument(preset: InstrumentPreset) {
    const id = effectiveTargetId();
    if (id == null) {
      if (!standaloneAvailable()) return;
      setAuditionedChoice({
        kind: "instrument",
        trackId: null,
        name: preset.name,
        expression: preset.expression,
      });
      props.onAuditionStandalonePreset!(preset.expression, preset.name);
      return;
    }
    if (!canPreviewNotes(id)) return;
    setAuditionedChoice({
      kind: "instrument",
      trackId: id,
      name: preset.name,
      expression: preset.expression,
    });
    props.onAuditionPreset(id, preset.expression);
  }

  function stopAudition() {
    fileAuditionRequest++;
    clearTimeout(fileSoundingTimer);
    setFileSounding(false);
    if (auditionedChoice() == null) return;
    props.onStopBrowserAudition();
    setAuditionedChoice(null);
  }

  /** Play `file`, or stop it when it is the picked file and still sounds. */
  async function auditionFile(file: PickedFile, known: AudioFileInfo | null) {
    const current = auditionedChoice();
    if (current?.kind === "file" && current.file.path === file.path && fileSounding()) {
      stopAudition();
      return;
    }
    const request = ++fileAuditionRequest;
    setAuditionedChoice({ kind: "file", trackId: effectiveTargetId(), name: file.name, file });
    let info = known;
    if (!info && props.files) {
      try {
        info = await props.files.info(file.folder, file.relative, 48);
      } catch {
        info = null;
      }
    }
    if (request !== fileAuditionRequest) return;
    if (!info) {
      setAuditionedChoice(null);
      return;
    }
    clearTimeout(fileSoundingTimer);
    setFileSounding(true);
    fileSoundingTimer = setTimeout(() => setFileSounding(false), info.seconds * 1000 + 250);
    props.onAuditionFile?.(file.path, info.seconds, fileLevel());
  }

  function changeFileLevel(db: number) {
    setFileLevel(db);
    try {
      localStorage.setItem(FILE_LEVEL_KEY, String(db));
    } catch {
      // The level then lasts until the app closes.
    }
  }

  function acceptAudition() {
    const current = auditionedChoice();
    if (current == null || current.trackId !== effectiveTargetId()) return;
    if (current.kind === "file") {
      props.onPlaceFile?.(current.file.path);
      return;
    }
    props.onStopBrowserAudition();
    setAuditionedChoice(null);
    if (current.kind === "instrument") {
      if (current.trackId == null) {
        props.onCreatePhraseFromPreset?.(current.expression, current.name);
      } else {
        props.onApplyPreset(current.trackId, current.expression);
      }
    } else if (current.kind === "effects") {
      props.onApplyEffects(current.trackId, structuredClone(current.effects));
    } else {
      props.onApplyPattern(structuredClone(current.pattern));
    }
  }

  function auditionButtons(): HTMLButtonElement[] {
    return sidebar
      ? Array.from(
          sidebar.querySelectorAll<HTMLButtonElement>(
            "button[data-browser-audition]:not(:disabled)",
          ),
        )
      : [];
  }

  function moveAuditionFocus(current: HTMLButtonElement, delta: -1 | 1) {
    const buttons = auditionButtons();
    const index = buttons.indexOf(current);
    const next = buttons[index + delta];
    if (!next) return;
    next.focus();
    next.click();
  }

  function onPresetKeyDown(event: KeyboardEvent, preset: InstrumentPreset) {
    if (event.key === "Enter") {
      event.preventDefault();
      if (isAuditioning(preset)) acceptAudition();
      else auditionInstrument(preset);
      return;
    }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      moveAuditionFocus(
        event.currentTarget as HTMLButtonElement,
        event.key === "ArrowDown" ? 1 : -1,
      );
    }
  }

  function canPreviewNotes(trackId: number): boolean {
    const track = props.tracks.find((candidate) => candidate.id === trackId);
    return (
      track != null &&
      track.is_group !== true &&
      !(
        track.clips.length > 0 &&
        track.clips.every((clip) => clip.audio != null)
      )
    );
  }

  function effectPreviewKind(
    trackId: number,
  ): "notes" | "audio" | null {
    const track = props.tracks.find((candidate) => candidate.id === trackId);
    if (track == null || track.is_group === true) return null;
    if (
      track.clips.length > 0 &&
      track.clips.every((clip) => clip.audio != null)
    ) {
      return track.clips.some((clip) => !clip.muted && clip.audio != null)
        ? "audio"
        : null;
    }
    return "notes";
  }

  function auditionEffects(
    key: string,
    name: string,
    effects: EffectSpec[],
    acceptLabel: string,
  ) {
    const id = effectiveTargetId();
    if (id == null) return;
    const previewKind = effectPreviewKind(id);
    const previewing = previewKind != null;
    setAuditionedChoice({
      kind: "effects",
      trackId: id,
      key,
      name,
      effects: structuredClone(effects),
      acceptLabel,
      previewing,
      previewKind,
    });
    if (previewing) props.onAuditionEffects(id, effects);
    else props.onStopBrowserAudition();
  }

  function auditionPattern(key: string, pattern: UserPattern) {
    const id = effectiveTargetId();
    if (id == null || !canPreviewNotes(id)) return;
    setAuditionedChoice({
      kind: "pattern",
      trackId: id,
      key,
      name: pattern.name,
      pattern: structuredClone(pattern),
      previewing: true,
    });
    props.onAuditionPattern(id, pattern);
  }

  function onCandidateKeyDown(
    event: KeyboardEvent,
    key: string,
    audition: () => void,
  ) {
    if (event.key === "Enter") {
      event.preventDefault();
      const current = auditionedChoice();
      if (
        current != null &&
        (current.kind === "effects" || current.kind === "pattern") &&
        current.trackId === effectiveTargetId() &&
        current.key === key
      ) {
        acceptAudition();
      } else {
        audition();
      }
      return;
    }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      moveAuditionFocus(
        event.currentTarget as HTMLButtonElement,
        event.key === "ArrowDown" ? 1 : -1,
      );
    }
  }

  createEffect(() => {
    const targetId = effectiveTargetId();
    if (auditionedChoice() != null && auditionedChoice()!.trackId !== targetId) {
      stopAudition();
    }
  });
  onCleanup(() => {
    if (auditionedChoice() != null) props.onStopBrowserAudition();
  });

  // Drag-and-drop: each tile sets a custom MIME type so a track header can
  // accept it as a drop and apply / append directly. We set both the custom
  // type (carries the payload) and `text/plain` (fallback so the browser
  // shows a drag image and other tracks-of-thought drop targets see *some*
  // text).
  const INSTR_MIME = "application/x-lovelace-instrument";
  function onInstrumentDragStart(
    e: DragEvent,
    expression: string,
    label: string,
  ) {
    if (!e.dataTransfer) return;
    e.dataTransfer.setData(INSTR_MIME, expression);
    e.dataTransfer.setData(PRESET_NAME_MIME, label);
    e.dataTransfer.setData("text/plain", label);
    e.dataTransfer.effectAllowed = "copy";
  }
  const instrumentHasAnyMatch = () =>
    allCategories().some((category) => presetsIn(category).length > 0);

  function onResizePointerDown(e: PointerEvent) {
    e.preventDefault();
    const startX = e.clientX;
    const startW = props.width;
    const move = (ev: PointerEvent) => {
      const next = Math.max(
        MIN_BROWSER_WIDTH,
        Math.min(MAX_BROWSER_WIDTH, startW + (ev.clientX - startX)),
      );
      props.onResize(next);
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }

  return (
    <aside
      ref={sidebar}
      class="shrink-0 relative flex flex-col bg-(--color-surface) border-r border-(--color-border) overflow-hidden"
      aria-label="Sound browser"
      style={{ width: `${props.width}px` }}
      onKeyDown={(event) => {
        if (event.key !== "Escape" || auditionedChoice() == null) return;
        event.preventDefault();
        event.stopPropagation();
        stopAudition();
        searchInput?.focus();
      }}
    >
      {/* drag-to-resize handle sits over the right border. 6px hit-area
          centred on the border so the cursor lands on it without precision. */}
      <div
        class="absolute top-0 right-[-3px] bottom-0 w-1.5 cursor-col-resize z-10 group"
        onPointerDown={onResizePointerDown}
        title="drag to resize the browser"
        role="separator"
        aria-orientation="vertical"
        aria-label="resize browser sidebar"
      >
        <div class="absolute inset-y-0 left-[3px] w-px bg-transparent group-hover:bg-(--color-accent)/60 transition-colors" />
      </div>

      <div class="shrink-0 flex items-center gap-1 px-2 py-1 border-b border-(--color-border)">
        <div role="tablist" aria-label="Sound browser categories" class="flex flex-1 gap-1"
          onKeyDown={(event) => {
            const tabs: Tab[] = props.files ? ["instruments", "effects", "patterns", "files"] : ["instruments", "effects", "patterns"];
            const index = tabs.indexOf(tab());
            const next = event.key === "ArrowRight" ? (index + 1) % tabs.length
              : event.key === "ArrowLeft" ? (index + tabs.length - 1) % tabs.length
              : event.key === "Home" ? 0 : event.key === "End" ? tabs.length - 1 : null;
            const nextTab = next == null ? undefined : tabs[next];
            if (nextTab === undefined) return;
            event.preventDefault();
            stopAudition();
            setTab(nextTab);
            sidebar?.querySelector<HTMLButtonElement>(`#browser-tab-${nextTab}`)?.focus();
          }}>
          <For each={tabButtons()}>
            {(item) => <button
              id={`browser-tab-${item.key}`}
              role="tab" aria-label={item.label} title={item.label}
              aria-selected={tab() === item.key} aria-controls="browser-results"
              tabIndex={tab() === item.key ? 0 : -1}
              class="h-8 flex-1 flex items-center justify-center rounded transition-colors focus-visible:outline-2 focus-visible:outline-(--color-accent)"
              classList={{
                "text-(--color-accent-bright) bg-(--color-accent)/12": tab() === item.key,
                "text-(--color-text-muted) hover:text-(--color-text) hover:bg-(--color-panel-hi)": tab() !== item.key,
              }}
              onClick={() => { stopAudition(); setTab(item.key); }}
            ><UiIcon name={item.icon} size={17} /></button>}
          </For>
        </div>
        <button class="h-8 w-7 flex items-center justify-center rounded text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
          onClick={() => { stopAudition(); props.onClose(); }}
          title="Hide browser · Shift-B" aria-label="hide browser sidebar">
          <UiIcon name="close" size={15} />
        </button>
      </div>

      {/* Search */}
      <div class="shrink-0 flex items-center gap-1.5 px-2 py-1.5 border-b border-(--color-border)">
        <div class="relative flex-1 min-w-0">
          <span class="absolute left-2 top-1/2 -translate-y-1/2 text-(--color-text-muted) pointer-events-none"><UiIcon name="search" size={13} /></span>
          <input
            ref={searchInput}
            type="search"
            aria-label={`Search ${tab()}`}
            value={query()}
            onInput={(e) => setQuery(e.currentTarget.value)}
            onKeyDown={(event) => {
              if (event.key !== "ArrowDown") return;
              const first = auditionButtons()[0];
              if (!first) return;
              event.preventDefault();
              first.focus();
              first.click();
            }}
            placeholder="Search"
            class="w-full h-7 bg-(--color-bg) border border-(--color-border) rounded pl-7 pr-6 text-xs text-(--color-text) outline-none focus:border-(--color-accent) placeholder:text-(--color-text-muted)"
          />
          <Show when={query() !== ""}>
            <button
              class="absolute right-1 top-1/2 -translate-y-1/2 w-4 h-4 rounded text-[10px] text-(--color-text-muted) hover:text-(--color-text) hover:bg-(--color-panel-hi)"
              onClick={() => setQuery("")}
              title="Clear search" aria-label="Clear search"
            >
              <UiIcon name="close" size={12} />
            </button>
          </Show>
        </div>
        <select
          aria-label="Apply to track"
          title="Preview destination"
          class="w-[88px] min-w-0 h-7 bg-(--color-bg) border border-(--color-border) rounded px-1 text-[11px] text-(--color-text) outline-none focus:border-(--color-accent)"
          value={effectiveTargetId() ?? ""}
          onChange={(e) => {
            const v = e.currentTarget.value;
            stopAudition();
            props.onChangeTarget(v === "" ? null : Number(v));
          }}
          disabled={props.tracks.length === 0 && !(tab() === "instruments" && standaloneAvailable())}
        >
          <option value="">{tab() === "instruments" && standaloneAvailable() ? "New phrase" : "Track…"}</option>
          <For each={props.tracks}>
            {(t) => <option value={t.id}>{t.name}</option>}
          </For>
        </select>
        <Show when={tab() === "instruments" && soundSearchAvailable()}>
          <button
            class="h-7 w-7 shrink-0 grid place-items-center rounded border border-(--color-border) text-(--color-text-muted) hover:border-(--color-accent) hover:text-(--color-text) disabled:opacity-40"
            disabled={!soundSearchPending() && query().trim() === ""}
            aria-label={soundSearchPending() ? "Cancel sound search" : "Find sounds that match a description"}
            title={soundSearchPending() ? "Cancel sound search" : "Find sounds that match a description"}
            onClick={() => soundSearchPending() ? cancelSoundSearch() : void searchSounds()}
          ><UiIcon name={soundSearchPending() ? "close" : "sparkle"} size={14} /></button>
        </Show>
      </div>

      <Show when={soundSearchError()}>
        <p class="shrink-0 border-b border-(--color-border) px-3 py-1.5 text-[10px] text-(--color-text-muted)" role="status">Suggestions unavailable. Local search still works.</p>
      </Show>

      <Show when={auditionedChoice()}>
        {(choice) => (
          <BrowserAuditionBar
            itemName={choice().name}
            trackName={targetTrackName()}
            message={auditionMessage(choice())}
            acceptLabel={auditionAcceptLabel(choice())}
            onAccept={acceptAudition}
            onCancel={() => {
              stopAudition();
              searchInput?.focus();
            }}
          />
        )}
      </Show>

      <div id="browser-results" role="tabpanel" aria-labelledby={`browser-tab-${tab()}`} class="flex-1 min-h-0 overflow-y-auto">
        <Show when={tab() === "instruments"}>
            <For each={allCategories()}>
              {(cat) => {
                const presets = () => presetsIn(cat);
                return (
                  <Show when={presets().length > 0}>
                    <section>
                      <button
                        class="w-full flex items-center gap-2 px-3 py-1.5 text-left text-xs font-semibold text-(--color-text-dim) hover:bg-(--color-panel-hi) hover:text-(--color-text) border-b border-(--color-border)/50"
                        onClick={() => toggleCat(cat)}
                        aria-expanded={catOpen(cat)}
                      >
                        <UiIcon name="chevronRight" size={11} class={catOpen(cat) ? "rotate-90" : ""} />
                        <span class="flex-1">{cat}</span>
                        <span class="text-[10px] text-(--color-text-muted) tabular">
                          {presets().length}
                        </span>
                      </button>
                      <Show when={catOpen(cat)}>
                        <ul class="py-0.5">
                          <For each={presets()}>
                            {(p) => {
                              const isFavourite = () => props.favorites.has(p.name);
                              const toggleFavourite = () => props.onToggleFavorite(p.name);
                              const removePreset = async () => {
                                if (await confirmAction({ title: `Remove the preset "${p.name}"?`, message: "You can't undo this.", confirmLabel: "Remove" })) {
                                  props.onRemoveUserPreset(p.name);
                                }
                              };
                              return (
                              <li
                                class="relative group/preset"
                                onContextMenu={(e) => openContextMenu(e, [
                                  menuItem(isFavourite() ? "Unfavourite" : "Favourite", toggleFavourite),
                                  menuSeparator,
                                  p.category === USER_CATEGORY && menuItem("Remove", asHandler(removePreset), { danger: true }),
                                ])}
                              >
                                <button
                                  class="toggle w-full flex items-center gap-2 px-3 h-8 pr-11 text-left cursor-grab active:cursor-grabbing"
                                  data-browser-audition
                                  aria-pressed={isAuditioning(p)}
                                  onClick={() => auditionInstrument(p)}
                                  onDblClick={acceptAudition}
                                  onKeyDown={(event) => onPresetKeyDown(event, p)}
                                  title={p.description}
                                  draggable={true}
                                  onDragStart={(e) => onInstrumentDragStart(e, p.expression, p.name)}
                                >
                                  <span class="text-(--color-text-muted)/60 group-hover/preset:text-(--color-accent-bright) shrink-0"><UiIcon name="wave" size={20} /></span>
                                  <span class="text-xs leading-tight truncate flex-1">{p.name}</span>
                                  <span class="shrink-0 text-(--color-text-muted)/45 opacity-0 group-hover/preset:opacity-100"><UiIcon name="grip" size={12} /></span>
                                </button>
                                {/* ★ favourite toggle — visible always when set, on hover otherwise. */}
                                <button
                                  class="toggle absolute right-1 top-1 w-4 h-4 rounded text-[12px] leading-none focus-visible:opacity-100 focus-visible:outline-2 focus-visible:outline-(--color-accent-bright)"
                                  classList={{ "opacity-0 group-hover/preset:opacity-100": !isFavourite() }}
                                  aria-label={`Favourite ${p.name}`}
                                  aria-pressed={isFavourite()}
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    toggleFavourite();
                                  }}
                                  title={isFavourite() ? "Unfavourite" : "Favourite"}
                                >
                                  {isFavourite() ? "★" : "☆"}
                                </button>
                                <Show when={p.category === USER_CATEGORY}>
                                  <button
                                    class="absolute right-5 top-1 w-4 h-4 rounded text-[10px] text-(--color-text-muted) hover:text-(--color-danger) hover:bg-(--color-panel) opacity-0 group-hover/preset:opacity-100 focus-visible:opacity-100 focus-visible:outline-2 focus-visible:outline-(--color-accent-bright)"
                                    aria-label={`Remove preset ${p.name}`}
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      void removePreset();
                                    }}
                                    title="remove user preset"
                                  >
                                    <UiIcon name="close" size={12} />
                                  </button>
                                </Show>
                              </li>
                              );
                            }}
                          </For>
                        </ul>
                      </Show>
                    </section>
                  </Show>
                );
              }}
            </For>
            <Show when={!instrumentHasAnyMatch()}>
              <p class="px-4 py-3 text-xs text-(--color-text-muted)">
                No instruments match “{query()}”.
              </p>
            </Show>
        </Show>

        <Show when={tab() === "effects"}>
          <BrowserEffects
            targetTrackId={effectiveTargetId()}
            query={query()}
            userEffectChains={props.userEffectChains}
            auditionedKey={auditionedEffectKey()}
            onAudition={auditionEffects}
            onAccept={acceptAudition}
            onCancel={stopAudition}
            onCandidateKeyDown={onCandidateKeyDown}
            onRemoveUserEffectChain={props.onRemoveUserEffectChain}
          />
        </Show>

        <Show when={tab() === "files" && props.files}>
          {(api) => (
            <BrowserFiles api={api()} query={query()}
              selectedPath={((choice) => choice?.kind === "file" ? choice.file.path : null)(auditionedChoice())}
              onAudition={(file, info) => void auditionFile(file, info)}
              onPlace={(file) => props.onPlaceFile?.(file.path)}
              level={fileLevel()} onLevel={changeFileLevel} />
          )}
        </Show>

        <Show when={tab() === "patterns"}>
            <BrowserPatterns
              targetTrackId={effectiveTargetId()}
              query={query()}
              patterns={props.userPatterns}
              auditionedKey={auditionedPatternKey()}
              onAudition={auditionPattern}
              onAccept={acceptAudition}
              onCancel={stopAudition}
              onCandidateKeyDown={onCandidateKeyDown}
              onRemove={props.onRemoveUserPattern}
              onManage={props.onOpenPatternManager}
            />
        </Show>
      </div>
    </aside>
  );
}
