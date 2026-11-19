import { For, Index, Show, createEffect, createMemo, createSignal, onCleanup, onMount, type JSX } from "solid-js";
import { createDefaultEffect, effectCatalog, effectDef, effectParamScale } from "../effects";
import { readSoundExpressionEffects, replaceSoundExpressionSource, writeSoundExpressionEffects } from "../soundExpressionEffects";
import InstrumentLibrary from "./InstrumentLibrary";
import UiIcon from "./UiIcon";
import ParameterControl from "./ParameterControl";

export interface SoundEditorProps {
  name: string;
  expression: string;
  usageCount?: number;
  scopeLabel?: string;
  initialSection?: "instrument" | "effects";
  onSectionChange?: (section: "instrument" | "effects") => void;
  onChange: (expression: string, discrete: boolean) => void;
  onClose: () => void;
  onMakePrivate?: () => void;
  onChooseSound?: () => void;
  laneName?: string;
  onOpenLaneEffects?: () => void;
  onUndo?: () => void;
  onRedo?: () => void;
  presentation?: "modal" | "docked";
  onToggleAudition?: () => void;
  /** Plays a candidate preset before it replaces this sound. */
  onAuditionPreset?: (expression: string) => void;
  /** Names the phrase that onAuditionPreset plays. */
  presetAuditionSource?: string;
  auditioning?: boolean;
  auditionLabel?: string;
  auditionDisabled?: boolean;
  auditionBusy?: boolean;
}

export default function SoundEditor(props: SoundEditorProps): JSX.Element {
  const [section, setSection] = createSignal<"instrument" | "effects">(props.initialSection ?? "instrument");
  const [adding, setAdding] = createSignal(false);
  const [query, setQuery] = createSignal("");
  const [browsing, setBrowsing] = createSignal(false);
  const [advanced, setAdvanced] = createSignal(false);
  const [sourceDraft, setSourceDraft] = createSignal("");
  const [pickerHighlight, setPickerHighlight] = createSignal(0);
  const parts = createMemo(() => readSoundExpressionEffects(props.expression));
  const filtered = createMemo(() => {
    const q = query().trim().toLowerCase();
    return effectCatalog().filter((def) => !q || `${def.label} ${def.kind} ${def.description}`.toLowerCase().includes(q));
  });
  let panel!: HTMLDivElement;
  let returnFocus: HTMLElement | null = null;

  const changeEffects = (effects: ReturnType<typeof parts>["effects"], discrete: boolean) =>
    props.onChange(writeSoundExpressionEffects(props.expression, effects), discrete);

  function containKeys(event: KeyboardEvent) {
    event.stopPropagation();
    const target = event.target as HTMLElement;
    const editingText = target.matches('textarea, input:not([type="range"])') || target.isContentEditable;
    if (!editingText && event.code === "Space" && props.onToggleAudition && !props.auditionDisabled) {
      event.preventDefault(); props.onToggleAudition(); return;
    }
    if (props.presentation === "docked" && event.key === "Escape") {
      event.preventDefault();
      if (adding()) setAdding(false); else props.onClose();
      return;
    }
    if (!editingText && (event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "z") {
      event.preventDefault();
      if (event.shiftKey) props.onRedo?.(); else props.onUndo?.();
      return;
    }
    if (props.presentation === "docked" || event.key !== "Tab") return;
    const focusable = [...panel.querySelectorAll<HTMLElement>('button:not([disabled]), input:not([disabled]), textarea:not([disabled]), select:not([disabled]), [tabindex]:not([tabindex="-1"])')]
      .filter((item) => item.offsetParent !== null);
    if (focusable.length === 0) { event.preventDefault(); panel.focus(); return; }
    const first = focusable[0]!, last = focusable[focusable.length - 1]!;
    if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last.focus(); }
    else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first.focus(); }
  }

  onMount(() => {
    if (props.presentation === "docked") return;
    returnFocus = document.activeElement as HTMLElement | null;
    panel.focus({ preventScroll: true });
    const owner = panel.ownerDocument.defaultView ?? window;
    const outside = (event: PointerEvent) => {
      if (event.composedPath().includes(panel)) return;
      event.preventDefault(); event.stopImmediatePropagation();
      // Closing on pointerdown unmounts the backdrop before the browser's
      // matching click. Consume that click so it cannot edit the roll below.
      const swallow = (click: MouseEvent) => { click.preventDefault(); click.stopImmediatePropagation(); clear(); };
      const clear = () => { owner.removeEventListener("click", swallow, true); owner.clearTimeout(timer); };
      const timer = owner.setTimeout(clear, 400);
      owner.addEventListener("click", swallow, true);
      props.onClose();
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault(); event.stopImmediatePropagation();
      if (adding()) setAdding(false); else props.onClose();
    };
    owner.addEventListener("pointerdown", outside, true);
    owner.addEventListener("keydown", escape, true);
    onCleanup(() => { owner.removeEventListener("pointerdown", outside, true); owner.removeEventListener("keydown", escape, true); returnFocus?.focus?.({ preventScroll: true }); });
  });

  createEffect(() => { query(); setPickerHighlight(0); });
  createEffect(() => {
    const requested = props.initialSection;
    if (requested) setSection(requested);
  });
  const chooseEffect = (kind: string) => {
    changeEffects([...parts().effects, createDefaultEffect(kind)], true);
    setAdding(false); setQuery("");
  };

  return (
    <div class={props.presentation === "docked" ? "flex h-full min-h-0 w-full" : "absolute inset-0 z-50 flex items-center justify-center bg-(--color-scrim) p-3 backdrop-blur-sm"}>
      <div ref={panel} tabIndex={-1} role="dialog" aria-labelledby="sound-editor-title"
        aria-modal={props.presentation === "docked" ? undefined : "true"}
        class={props.presentation === "docked" ? "flex h-full min-h-0 w-full flex-col overflow-hidden border border-(--color-border-strong) bg-(--color-surface) outline-none" : "flex max-h-[92dvh] w-full max-w-[680px] flex-col overflow-hidden rounded-xl border border-(--color-border-strong) bg-(--color-surface) shadow-2xl outline-none"}
        onKeyDown={containKeys} onPointerDown={(e) => e.stopPropagation()}>
        <header class={props.presentation === "docked" ? "grid grid-cols-[2rem_minmax(0,1fr)_2rem_2rem] items-center gap-2 border-b border-(--color-border) px-3 py-3" : "flex flex-wrap items-center gap-2 border-b border-(--color-border) px-4 py-3 sm:flex-nowrap sm:gap-3"}>
          <span class="grid h-8 w-8 shrink-0 place-items-center rounded-lg bg-(--color-accent)/15 text-(--color-accent-bright)"><UiIcon name="sound" size={17}/></span>
          <div class="min-w-0 flex-1">
            <h2 id="sound-editor-title" class="truncate text-sm font-semibold">{props.name}</h2>
            <div class="truncate text-[10px] text-(--color-text-muted)" title={props.scopeLabel}>
              {props.scopeLabel ?? (props.usageCount != null ? `Shared sound · ${props.usageCount} ${props.usageCount === 1 ? "phrase" : "phrases"}` : "Track sound")}
            </div>
          </div>
          <Show when={props.onToggleAudition}><button class="icon-button toggle" disabled={props.auditionDisabled} aria-label={props.auditioning ? "Stop audition" : props.auditionBusy ? "Cancel audition" : "Audition sound"} aria-pressed={!!props.auditioning} title={`${props.auditionLabel ?? "Audition sound"} · Space`} onClick={props.onToggleAudition}>{props.auditionBusy ? <span class="animate-pulse text-xs" aria-hidden="true">…</span> : <UiIcon name={props.auditioning ? "stop" : "play"} size={15}/>}</button></Show>
          <button class="icon-button" aria-label="Close sound editor" title="Close · Esc" onClick={props.onClose}><UiIcon name="close" size={15}/></button>
          <Show when={props.onChooseSound || ((props.usageCount ?? 0) > 1 && props.onMakePrivate)}><div class={props.presentation === "docked" ? "col-span-4 flex flex-wrap gap-2 border-t border-(--color-border) pt-2" : "contents"}>
            <Show when={props.onChooseSound}><button class="chip-button hover:chip-button-hover text-[11px]" onClick={props.onChooseSound}>Choose sound</button></Show>
            <Show when={(props.usageCount ?? 0) > 1 && props.onMakePrivate}><button class="chip-button hover:chip-button-hover text-[11px]" onClick={props.onMakePrivate}>Copy for this phrase</button></Show>
          </div></Show>
        </header>

        <nav class="flex min-w-0 border-b border-(--color-border) px-3 pt-2" aria-label="Sound editor sections">
          <For each={[{ id: "instrument" as const, label: "Instrument" }, { id: "effects" as const, label: `Sound effects${parts().effects.length ? ` · ${parts().effects.length}` : ""}` }]}>
            {(item) => <button class="border-b-2 px-3 py-2 text-xs transition-colors" classList={{ "border-(--color-accent) text-(--color-text)": section() === item.id, "border-transparent text-(--color-text-muted) hover:text-(--color-text)": section() !== item.id }} onClick={() => { setSection(item.id); props.onSectionChange?.(item.id); }}>{item.label}</button>}
          </For>
          <Show when={props.onOpenLaneEffects}>
            <button class="ml-auto min-w-0 truncate px-2 text-[10px] text-(--color-text-muted) hover:text-(--color-accent-bright)" title={`Track effects · ${props.laneName ?? "this track"}`} onClick={props.onOpenLaneEffects}>Track effects · {props.laneName ?? "this track"} ↗</button>
          </Show>
        </nav>

        <main class="min-h-0 flex-1 overflow-y-auto p-4">
          <Show when={section() === "instrument"} fallback={
            <div class="flex flex-col gap-3">
              <p class="text-[11px] text-(--color-text-muted)">These effects go with the sound wherever it plays. Track effects stay on one track in one song.</p>
              <Show when={parts().effects.length > 0} fallback={<div class="rounded-lg border border-dashed border-(--color-border) px-4 py-8 text-center text-sm text-(--color-text-muted)">No sound effects yet.</div>}>
                <Index each={parts().effects}>{(fx, index) => {
                  const def = () => effectDef(fx().kind);
                  return <section class="rounded-lg border border-(--color-border) bg-(--color-bg)/55 p-3">
                    <div class="mb-3 flex items-center gap-2"><span class="font-mono text-[10px] text-(--color-text-dim)">{index + 1}</span><strong class="text-xs">{def()?.label ?? fx().kind}</strong><span class="text-[10px] text-(--color-text-muted)">{fx().kind}</span>
                      <button class="ml-auto icon-button" aria-label={`Move ${fx().kind} earlier`} disabled={index === 0} onClick={() => { const next = [...parts().effects]; [next[index - 1], next[index]] = [next[index]!, next[index - 1]!]; changeEffects(next, true); }}><UiIcon name="chevronUp" size={12}/></button>
                      <button class="icon-button" aria-label={`Move ${fx().kind} later`} disabled={index === parts().effects.length - 1} onClick={() => { const next = [...parts().effects]; [next[index], next[index + 1]] = [next[index + 1]!, next[index]!]; changeEffects(next, true); }}><UiIcon name="chevronDown" size={12}/></button>
                      <button class="icon-button" aria-label={`Remove ${fx().kind}`} onClick={() => changeEffects(parts().effects.filter((_, i) => i !== index), true)}><UiIcon name="close" size={12}/></button>
                    </div>
                    <div class="flex flex-col gap-2"><Index each={fx().params}>{(value, paramIndex) => { const p = () => def()?.params[paramIndex]; const set = (nextValue: number) => { const next = parts().effects.map((item, i) => i === index ? { ...item, params: item.params.map((v, j) => j === paramIndex ? nextValue : v) } : item); changeEffects(next, false); }; return <ParameterControl label={p()?.name ?? `arg ${paramIndex + 1}`} value={value()} min={p()?.min ?? 0} max={p()?.max ?? 1} step={p()?.step ?? .01} unit={p()?.unit} scale={effectParamScale(p())} onInput={set} onReset={() => { const fallback = p()?.default; if (fallback != null) set(fallback); }} />; }}</Index></div>
                    <div class="mt-2 text-right text-[10px] text-(--color-text-dim)">Drag or arrows for precision · double-click resets</div>
                  </section>;
                }}</Index>
              </Show>
              <button class="chip-button hover:chip-button-hover w-full" onClick={() => setAdding((v) => !v)}>{adding() ? "Cancel" : "+ Add sound effect"}</button>
              <Show when={adding()}><div class="rounded-lg border border-(--color-border-strong) bg-(--color-panel) p-2"><input ref={(element) => queueMicrotask(() => { if (element.isConnected) element.focus({ preventScroll: true }); })} value={query()} aria-label="Filter sound effects" onInput={(e) => setQuery(e.currentTarget.value)} onKeyDown={(event) => { const list = filtered(); if (event.key === "ArrowDown") { event.preventDefault(); setPickerHighlight((i) => Math.min(list.length - 1, i + 1)); } else if (event.key === "ArrowUp") { event.preventDefault(); setPickerHighlight((i) => Math.max(0, i - 1)); } else if (event.key === "Enter" && list[pickerHighlight()]) { event.preventDefault(); chooseEffect(list[pickerHighlight()]!.kind); } }} placeholder="Filter effects…" class="mb-2 w-full rounded border border-(--color-border) bg-(--color-bg) px-2 py-1.5 text-xs outline-none focus:border-(--color-accent)"/><div class="max-h-52 overflow-y-auto"><For each={filtered()} fallback={<div class="px-3 py-8 text-center text-xs text-(--color-text-muted)">No effects match “{query()}”. Try a broader name.</div>}>{(def, index) => <button class="flex w-full items-start gap-3 rounded px-2 py-2 text-left hover:bg-(--color-panel-hi)" classList={{ "bg-(--color-panel-hi)": index() === pickerHighlight() }} onPointerMove={() => setPickerHighlight(index())} onClick={() => chooseEffect(def.kind)}><span class="min-w-28 text-xs font-medium">{def.label}</span><span class="text-[10px] text-(--color-text-muted)">{def.description}</span></button>}</For></div></div></Show>
            </div>
          }>
            <div class="flex flex-col gap-3">
              <InstrumentLibrary embedded="controls" currentExpression={parts().sourceExpression} trackName={props.name} trackColor="var(--color-accent)" onClose={() => {}}
                onSelect={(next) => props.onChange(replaceSoundExpressionSource(props.expression, next), true)}
                onTweakInstrument={(next) => props.onChange(writeSoundExpressionEffects(next, parts().effects), false)} />
              <button class="chip-button hover:chip-button-hover w-full" onClick={() => setBrowsing((value) => !value)}>{browsing() ? "Hide sounds" : "Browse sounds…"}</button>
              <Show when={browsing()}><div class="max-h-[42dvh] overflow-hidden rounded-lg border border-(--color-border)"><InstrumentLibrary embedded="browser" currentExpression={parts().sourceExpression} trackName={props.name} trackColor="var(--color-accent)" onClose={() => setBrowsing(false)}
                onAudition={props.onAuditionPreset} auditionSource={props.presetAuditionSource}
                onSelect={(next) => { props.onChange(replaceSoundExpressionSource(props.expression, next), true); setBrowsing(false); }} onTweakInstrument={() => {}} /></div></Show>
              <button class="text-left text-[10px] text-(--color-text-muted) hover:text-(--color-text)" onClick={() => { setSourceDraft(parts().sourceExpression); setAdvanced((value) => !value); }}>Edit as Lovelace code {advanced() ? "▴" : "▾"}</button>
              <Show when={advanced()}><div class="flex flex-col gap-2 rounded-lg border border-(--color-border) bg-(--color-bg)/55 p-3">
                <label class="flex flex-col gap-1 text-[10px] uppercase tracking-wider text-(--color-text-muted)">Lovelace expression<textarea class="min-h-24 resize-y rounded border border-(--color-border) bg-(--color-bg) p-3 font-mono text-xs normal-case tracking-normal text-(--color-text) outline-none focus:border-(--color-accent)" value={sourceDraft()} onInput={(e) => setSourceDraft(e.currentTarget.value)} spellcheck={false}/></label>
                <div class="flex items-center justify-between gap-3"><span class="text-[10px] text-(--color-text-dim)">Apply compiles this source on the next preview or playback.</span><button class="chip-button hover:chip-button-hover" disabled={!sourceDraft().trim() || sourceDraft() === parts().sourceExpression} onClick={() => props.onChange(replaceSoundExpressionSource(props.expression, sourceDraft()), true)}>Apply source</button></div>
              </div></Show>
            </div>
          </Show>
        </main>
      </div>
    </div>
  );
}
