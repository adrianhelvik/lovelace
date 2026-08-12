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
import { FAV_CATEGORY, INSTRUMENT_PRESETS, PRESET_CATEGORIES, USER_CATEGORY } from "../presets";
import type { InstrumentPreset } from "../presets";
import type { UserEffectChain } from "../effects";
import type { UserPattern } from "../patterns";
import BrowserEffects from "./BrowserEffects";
import BrowserPatterns from "./BrowserPatterns";
import BrowserAuditionBar from "./BrowserAuditionBar";

type Tab = "instruments" | "effects" | "patterns";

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
  /** Current sidebar width in px (persisted by App). */
  width: number;
  /** Live width update during drag; App debounces persistence. */
  onResize: (width: number) => void;
}

const MIN_BROWSER_WIDTH = 200;
const MAX_BROWSER_WIDTH = 520;

interface AuditionedInstrument {
  kind: "instrument";
  trackId: number;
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

type AuditionedChoice =
  | AuditionedInstrument
  | AuditionedEffects
  | AuditionedPattern;

/** Persistent, target-aware library for auditioning instruments and adding
 * effects or patterns without leaving the arrangement. */
export default function BrowserSidebar(props: Props): JSX.Element {
  const [tab, setTab] = createSignal<Tab>("instruments");
  const [openCats, setOpenCats] = createSignal<ReadonlySet<string>>(
    // Open Favourites + User by default (when populated) and the first three
    // built-in categories.
    new Set([FAV_CATEGORY, USER_CATEGORY, ...PRESET_CATEGORIES.slice(0, 3)]),
  );
  const [query, setQuery] = createSignal("");
  const [auditionedChoice, setAuditionedChoice] =
    createSignal<AuditionedChoice | null>(null);
  let sidebar: HTMLElement | undefined;
  let searchInput: HTMLInputElement | undefined;
  onMount(() => queueMicrotask(() => searchInput?.focus()));
  const q = () => query().trim().toLowerCase();
  const searching = () => q() !== "";
  const searchPlaceholder = () => {
    if (tab() === "instruments") return "Filter instruments…";
    if (tab() === "patterns") return "Filter patterns…";
    return "Filter effects…";
  };
  const hit = (...fields: string[]) =>
    !searching() || fields.some((f) => f.toLowerCase().includes(q()));

  // Favourites pinned above User, which pins above the built-in categories.
  const allCategories = createMemo(() => {
    const cats: string[] = [];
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

  const targetTrackName = () =>
    props.tracks.find((track) => track.id === auditionedChoice()?.trackId)
      ?.name ?? "track";

  function auditionMessage(choice: AuditionedChoice): string | undefined {
    if (choice.kind === "effects" && choice.previewKind === "audio") {
      return "Previewing first audio clip with ";
    }
    if (choice.kind === "instrument" || choice.previewing) return undefined;
    return choice.kind === "effects"
      ? "Ready to add (audio preview unavailable) "
      : "Ready to use (audio preview unavailable) ";
  }

  function auditionAcceptLabel(choice: AuditionedChoice): string {
    if (choice.kind === "instrument") return "Use sound";
    return choice.kind === "effects" ? choice.acceptLabel : "Use pattern";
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
    if (id == null || !canPreviewNotes(id)) return;
    setAuditionedChoice({
      kind: "instrument",
      trackId: id,
      name: preset.name,
      expression: preset.expression,
    });
    props.onAuditionPreset(id, preset.expression);
  }

  function stopAudition() {
    if (auditionedChoice() == null) return;
    props.onStopBrowserAudition();
    setAuditionedChoice(null);
  }

  function acceptAudition() {
    const current = auditionedChoice();
    if (current == null || current.trackId !== effectiveTargetId()) return;
    props.onStopBrowserAudition();
    setAuditionedChoice(null);
    if (current.kind === "instrument") {
      props.onApplyPreset(current.trackId, current.expression);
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

  const noteTargetUnavailable = createMemo(() => {
    const id = effectiveTargetId();
    return id != null && !canPreviewNotes(id);
  });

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
        current.kind !== "instrument" &&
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
      style={{ width: `${props.width}px` }}
      onKeyDown={(event) => {
        if (event.key !== "Escape" || auditionedChoice() == null) return;
        event.preventDefault();
        event.stopPropagation();
        stopAudition();
        searchInput?.focus();
      }}
    >
      <header class="shrink-0 flex items-center px-3 py-2 border-b border-(--color-border)">
        <h2 class="text-[11px] font-semibold tracking-wider uppercase text-(--color-text-muted)">
          Browser
        </h2>
        <button
          class="ml-auto w-5 h-5 rounded text-xs text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
          onClick={() => {
            stopAudition();
            props.onClose();
          }}
          title="hide browser (Shift-B)"
          aria-label="hide browser sidebar"
        >
          ✕
        </button>
      </header>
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

      <div class="shrink-0 flex border-b border-(--color-border)">
        <button
          class="flex-1 py-1.5 text-[11px] uppercase tracking-wider transition-colors"
          classList={{
            "text-(--color-text) bg-(--color-panel-hi) border-b-2 border-(--color-accent)":
              tab() === "instruments",
            "text-(--color-text-muted) hover:text-(--color-text) hover:bg-(--color-panel-hi)/50":
              tab() !== "instruments",
          }}
          onClick={() => {
            stopAudition();
            setTab("instruments");
          }}
        >
          Instruments
        </button>
        <button
          class="flex-1 py-1.5 text-[11px] uppercase tracking-wider transition-colors"
          classList={{
            "text-(--color-text) bg-(--color-panel-hi) border-b-2 border-(--color-accent)":
              tab() === "effects",
            "text-(--color-text-muted) hover:text-(--color-text) hover:bg-(--color-panel-hi)/50":
              tab() !== "effects",
          }}
          onClick={() => {
            stopAudition();
            setTab("effects");
          }}
        >
          Effects
        </button>
        <button
          class="flex-1 py-1.5 text-[11px] uppercase tracking-wider transition-colors"
          classList={{
            "text-(--color-text) bg-(--color-panel-hi) border-b-2 border-(--color-accent)":
              tab() === "patterns",
            "text-(--color-text-muted) hover:text-(--color-text) hover:bg-(--color-panel-hi)/50":
              tab() !== "patterns",
          }}
          onClick={() => {
            stopAudition();
            setTab("patterns");
          }}
          title="user-saved MIDI patterns (save a clip's notes from its context menu)"
        >
          Patterns
        </button>
      </div>

      {/* Search */}
      <div class="shrink-0 px-3 py-2 border-b border-(--color-border)">
        <div class="relative">
          <input
            ref={searchInput}
            type="text"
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
            placeholder={searchPlaceholder()}
            class="w-full bg-(--color-bg) border border-(--color-border) rounded px-2 py-1 pr-6 text-xs text-(--color-text) outline-none focus:border-(--color-accent) placeholder:text-(--color-text-muted)"
          />
          <Show when={query() !== ""}>
            <button
              class="absolute right-1 top-1/2 -translate-y-1/2 w-4 h-4 rounded text-[10px] text-(--color-text-muted) hover:text-(--color-text) hover:bg-(--color-panel-hi)"
              onClick={() => setQuery("")}
              title="clear"
            >
              ✕
            </button>
          </Show>
        </div>
      </div>

      <div class="shrink-0 px-3 py-2 border-b border-(--color-border) flex items-center gap-2">
        <span class="text-[10px] uppercase tracking-wider text-(--color-text-muted) shrink-0">
          Apply to
        </span>
        <select
          aria-label="Apply to track"
          class="flex-1 min-w-0 bg-(--color-bg) border border-(--color-border) rounded px-1.5 py-0.5 text-xs text-(--color-text) outline-none focus:border-(--color-accent)"
          value={effectiveTargetId() ?? ""}
          onChange={(e) => {
            const v = e.currentTarget.value;
            stopAudition();
            props.onChangeTarget(v === "" ? null : Number(v));
          }}
          disabled={props.tracks.length === 0}
        >
          <option value="">Select a track…</option>
          <For each={props.tracks}>
            {(t) => <option value={t.id}>{t.name}</option>}
          </For>
        </select>
      </div>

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

      <div class="flex-1 min-h-0 overflow-y-auto">
        <Show when={tab() === "instruments"}>
          <Show
            when={!noteTargetUnavailable()}
            fallback={
              <p role="note" class="px-4 py-3 text-xs text-(--color-text-muted)">
                Choose an instrument or MIDI track to audition sounds. Audio
                tracks can audition processing in Effects.
              </p>
            }
          >
            <For each={allCategories()}>
              {(cat) => {
                const presets = () => presetsIn(cat);
                return (
                  <Show when={presets().length > 0}>
                    <section>
                      <button
                        class="w-full flex items-center gap-2 px-3 py-1.5 text-left text-xs font-semibold text-(--color-text-dim) hover:bg-(--color-panel-hi) hover:text-(--color-text) border-b border-(--color-border)/50"
                        onClick={() => toggleCat(cat)}
                      >
                        <span class="text-[8px]">{catOpen(cat) ? "▼" : "▶"}</span>
                        <span class="flex-1">{cat}</span>
                        <span class="text-[10px] text-(--color-text-muted) tabular">
                          {presets().length}
                        </span>
                      </button>
                      <Show when={catOpen(cat)}>
                        <ul class="py-0.5">
                          <For each={presets()}>
                            {(p) => (
                              <li class="relative group/preset">
                                <button
                                  class="w-full flex flex-col items-start px-4 py-1 pr-8 text-left hover:bg-(--color-panel-hi) text-(--color-text-dim) hover:text-(--color-text) transition-colors cursor-grab active:cursor-grabbing disabled:opacity-40 disabled:cursor-not-allowed"
                                  classList={{
                                    "bg-(--color-accent)/15 text-(--color-text) ring-1 ring-inset ring-(--color-accent)/50":
                                      isAuditioning(p),
                                  }}
                                  data-browser-audition
                                  aria-pressed={isAuditioning(p)}
                                  onClick={() => auditionInstrument(p)}
                                  onDblClick={acceptAudition}
                                  onKeyDown={(event) => onPresetKeyDown(event, p)}
                                  title={`${p.description}\n\nClick to preview. Double-click or press Enter again to use this sound. Drag onto a track header to apply directly.`}
                                  disabled={effectiveTargetId() == null}
                                  draggable={true}
                                  onDragStart={(e) => onInstrumentDragStart(e, p.expression, p.name)}
                                >
                                  <span class="text-xs leading-tight">{p.name}</span>
                                  <span class="text-[10px] text-(--color-text-muted) truncate w-full leading-tight">
                                    {p.description}
                                  </span>
                                </button>
                                {/* ★ favourite toggle — visible always when set, on hover otherwise. */}
                                <button
                                  class="absolute right-1 top-1 w-4 h-4 rounded text-[12px] leading-none transition-opacity"
                                  classList={{
                                    "text-(--color-accent-bright) opacity-100": props.favorites.has(p.name),
                                    "text-(--color-text-muted) hover:text-(--color-text) opacity-0 group-hover/preset:opacity-100":
                                      !props.favorites.has(p.name),
                                  }}
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    props.onToggleFavorite(p.name);
                                  }}
                                  title={props.favorites.has(p.name) ? "Unfavourite" : "Favourite"}
                                >
                                  ★
                                </button>
                                <Show when={p.category === USER_CATEGORY}>
                                  <button
                                    class="absolute right-5 top-1 w-4 h-4 rounded text-[10px] text-(--color-text-muted) hover:text-red-300 hover:bg-(--color-panel) opacity-0 group-hover/preset:opacity-100"
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      if (confirm(`Remove preset "${p.name}"?`)) {
                                        props.onRemoveUserPreset(p.name);
                                      }
                                    }}
                                    title="remove user preset"
                                  >
                                    ✕
                                  </button>
                                </Show>
                              </li>
                            )}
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

        <Show when={tab() === "patterns"}>
          <Show
            when={!noteTargetUnavailable()}
            fallback={
              <p role="note" class="px-4 py-3 text-xs text-(--color-text-muted)">
                Choose an instrument or MIDI track to audition patterns.
              </p>
            }
          >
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
        </Show>
      </div>
    </aside>
  );
}
