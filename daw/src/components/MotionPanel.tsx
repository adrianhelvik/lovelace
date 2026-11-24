import { For, Show, createEffect, createMemo, createSignal, onCleanup, type JSX } from "solid-js";
import { createDefaultEffect, effectCatalog, effectDef, type EffectDef, type EffectParam } from "../effects";
import type { AutoPoint, EffectSpec, Note, Track } from "../types";
import AutomationOverlay, { type AutoRange } from "./AutomationOverlay";
import UiIcon from "./UiIcon";
import NoteMotionControls from "./NoteMotionControls";

export interface MotionPanelProps {
  track: Track;
  notes: Note[];
  scopeLabel: string;
  phraseStart: number;
  phraseEnd: number;
  songBeats: number;
  beatsPerBar: number;
  bpm: number;
  trackColor: string;
  onChangeEffects: (effects: EffectSpec[]) => void;
  onTransformNotes: (edit: (note: Note) => Note) => void;
  onBeginEdit: () => void;
  onClose: () => void;
  onShowAutomation: (effectIndex: number, paramIndex: number) => void;
  onPlay?: () => void;
  isPlaying?: boolean;
}

type Mode = "phrase" | "notes";
type DeviceKind = "vibrato" | "tremolo" | "lpf" | "drive" | "delay";
type Shape = "hold" | "rise" | "fall" | "swell" | "pulse";

const DEVICE_KINDS: readonly DeviceKind[] = ["vibrato", "tremolo", "lpf", "drive", "delay"];
const DEVICE_META: Record<DeviceKind, { label: string; glyph: string }> = {
  vibrato: { label: "Vibrato", glyph: "∿" },
  tremolo: { label: "Tremolo", glyph: "≋" },
  lpf: { label: "Filter", glyph: "⌁" },
  drive: { label: "Drive", glyph: "△" },
  delay: { label: "Delay", glyph: "↝" },
};
const SHAPES: ReadonlyArray<{ shape: Shape; label: string; glyph: string }> = [
  { shape: "hold", label: "Hold", glyph: "━" },
  { shape: "rise", label: "Rise", glyph: "╱" },
  { shape: "fall", label: "Fall", glyph: "╲" },
  { shape: "swell", label: "Swell", glyph: "⌒" },
  { shape: "pulse", label: "Pulse", glyph: "▔▁" },
];

// Positional defaults used by the audio natives when a saved/imported effect
// omits trailing arguments. These intentionally differ from a few catalog
// starting points, which only apply when Motion creates a new effect.
const NATIVE_DEFAULTS: Record<DeviceKind, readonly number[]> = {
  vibrato: [5, 0.003, 1],
  tremolo: [5, 0.7, 1],
  lpf: [1000, 0.5],
  drive: [0.5, 1],
  delay: [0.3, 0.4, 0.5],
};

const control = "rounded-md border border-(--color-border) bg-(--color-panel) px-2.5 py-1.5 text-[11px] text-(--color-text) transition-colors hover:border-(--color-border-strong) hover:bg-(--color-panel-hi) focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-(--color-accent) disabled:cursor-default disabled:opacity-40";
const focusRing = "focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-(--color-accent)";

function isDeviceKind(kind: string): kind is DeviceKind {
  return DEVICE_KINDS.includes(kind as DeviceKind);
}

function shortParamName(name: string): string {
  const names: Record<string, string> = {
    rate: "Speed",
    depth: "Depth",
    cutoff: "Tone",
    resonance: "Resonance",
    amount: "Amount",
    mix: "Mix",
    time: "Time",
    feedback: "Feedback",
  };
  return names[name.toLowerCase()] ?? name;
}

function decimals(step: number): number {
  if (step >= 1) return 0;
  if (step >= 0.1) return 1;
  if (step >= 0.01) return 2;
  if (step >= 0.001) return 3;
  return 4;
}

function formatParam(value: number, param: EffectParam): string {
  if (param.unit === "Hz" && Math.abs(value) >= 1000) return `${(value / 1000).toFixed(1)} kHz`;
  if (param.unit === "s" && Math.abs(value) < 1) return `${Math.round(value * 1000)} ms`;
  if (!param.unit && param.min === 0 && param.max <= 1) return `${Math.round(value * 100)}%`;
  return `${value.toFixed(decimals(param.step))}${param.unit ? ` ${param.unit}` : ""}`;
}

function beatLabel(beat: number, beatsPerBar: number): string {
  const barLength = Math.max(1, beatsPerBar);
  const clamped = Math.max(0, beat);
  const bar = Math.floor(clamped / barLength) + 1;
  const within = clamped % barLength + 1;
  return `${bar}.${within.toFixed(2).replace(/\.00$/, "")}`;
}

function shapeSegment(shape: Shape, start: number, end: number, low: number, high: number): AutoPoint[] {
  const span = Math.max(0.25, end - start);
  const point = (fraction: number, value: number): AutoPoint => ({
    beat: start + span * fraction,
    value,
  });
  if (shape === "pulse") {
    // One-beat gates keep Pulse on the musical grid. For unusually long
    // selections, increase by whole beats so a paired-edge pulse stays compact.
    const stride = Math.max(1, Math.ceil(span / 29));
    const pulse: AutoPoint[] = [];
    let step = 0;
    for (let beat = start; beat < end; beat += stride) {
      pulse.push({ beat, value: step++ % 2 === 0 ? high : low });
    }
    pulse.push({ beat: end, value: step % 2 === 0 ? high : low });
    return pulse;
  }
  return shape === "hold"
    ? [point(0, high), point(1, high)]
    : shape === "rise"
      ? [point(0, low), point(1, high)]
      : shape === "fall"
        ? [point(0, high), point(1, low)]
        : [point(0, low), point(0.5, high), point(1, low)];
}

function envelopeValueAt(points: AutoPoint[], beat: number, easing: AutoPoint["curve"]): number {
  const sorted = [...points].sort((a, b) => a.beat - b.beat);
  const first = sorted[0], last = sorted[sorted.length - 1];
  if (!first || !last) return 0;
  if (beat <= first.beat) return first.value;
  if (beat >= last.beat) return last.value;
  const rightIndex = sorted.findIndex((point) => point.beat >= beat);
  const left = sorted[rightIndex - 1];
  const right = sorted[rightIndex];
  if (!left || !right) return last.value;
  if (easing === "step") return left.value;
  const linear = (beat - left.beat) / Math.max(1e-9, right.beat - left.beat);
  const rising = right.value >= left.value;
  const tau = 5;
  const fraction = easing === "exponential"
    ? rising
      ? (1 - Math.exp(-linear * tau)) / (1 - Math.exp(-tau))
      : (Math.exp(linear * tau) - 1) / (Math.exp(tau) - 1)
    : easing === "logarithmic"
      ? rising
        ? Math.log(linear * (Math.exp(tau) - 1) + 1) / tau
        : 1 - Math.log((1 - linear) * (Math.exp(tau) - 1) + 1) / tau
      : linear;
  return left.value + (right.value - left.value) * fraction;
}

function spliceShape(existing: AutoPoint[], shape: Shape, start: number, end: number, low: number, high: number): AutoPoint[] {
  const before = existing.filter((point) => point.beat < start);
  const after = existing.filter((point) => point.beat > end);
  let segment = shapeSegment(shape, start, end, low, high);
  const [first] = segment;
  if (!first) return existing;
  const hasOutsideAutomation = before.length > 0 || after.length > 0;
  if (before.length === 0 && start > 0) before.push({ beat: 0, value: first.value });
  const existingEasing = existing.find((point) => point.curve && point.curve !== "linear")?.curve;
  if (shape === "pulse" && hasOutsideAutomation && existingEasing === "step") {
    segment[segment.length - 1] = { beat: end, value: envelopeValueAt(existing, end, existingEasing) };
  } else if (shape === "pulse" && hasOutsideAutomation) {
    // The engine has one easing mode per envelope. Keep that mode so playback
    // outside the edited phrase, preserve its values at both boundaries, and
    // draw fast pulse edges as close pairs inside the phrase (at most 60).
    const edge = Math.min(0.02, Math.max(0.001, (end - start) / 400));
    const paired: AutoPoint[] = [
      { beat: start, value: envelopeValueAt(existing, start, existingEasing) },
      { beat: Math.min(end, start + edge), value: first.value },
    ];
    let previous = first;
    for (const point of segment.slice(1, -1)) {
      paired.push({ beat: point.beat - edge, value: previous.value }, point);
      previous = point;
    }
    paired.push(
      { beat: Math.max(start, end - edge), value: previous.value },
      { beat: end, value: envelopeValueAt(existing, end, existingEasing) },
    );
    segment = paired;
  }
  const easing = shape === "pulse" && !hasOutsideAutomation ? "step" : existingEasing;
  return [...before, ...segment, ...after]
    .sort((a, b) => a.beat - b.beat)
    .map((point) => ({ ...point, curve: easing }));
}

function controlMode(param: EffectParam): "scale" | "shift" {
  return param.min === 0 && /amount|depth|mix|feedback|resonance/i.test(param.name) ? "scale" : "shift";
}

function defaultParamIndex(kind: DeviceKind): number {
  return kind === "vibrato" || kind === "tremolo" ? 1 : 0;
}

function nativeParamDefault(kind: string, index: number, def: EffectDef): number {
  return isDeviceKind(kind)
    ? NATIVE_DEFAULTS[kind][index] ?? def.params[index]?.default ?? 0
    : def.params[index]?.default ?? 0;
}

/** The effect's settings with the gaps filled, up to the settings every
 *  version of the effect has. A later, optional setting (an `lpf` slope) is
 *  left out, so the effect keeps the call it had. */
function normalizedParams(fx: EffectSpec, def: EffectDef): number[] {
  const params = [...fx.params];
  const count = Math.max(params.length, def.minParams ?? def.params.length);
  for (let index = 0; index < count; index++) {
    if (params[index] == null) params[index] = nativeParamDefault(fx.kind, index, def);
  }
  return params;
}

export default function MotionPanel(props: MotionPanelProps): JSX.Element {
  const initialKind = (): DeviceKind => {
    const existing = (props.track.effects ?? []).find((fx) => isDeviceKind(fx.kind));
    return existing && isDeviceKind(existing.kind) ? existing.kind : "vibrato";
  };
  const [mode, setMode] = createSignal<Mode>("phrase");
  const [deviceKind, setDeviceKind] = createSignal<DeviceKind>(initialKind());
  const [selectedEffect, setSelectedEffect] = createSignal<number | null>(null);
  const [paramIndex, setParamIndex] = createSignal(defaultParamIndex(initialKind()));
  const [laneWidth, setLaneWidth] = createSignal(550);
  const [laneHost, setLaneHost] = createSignal<HTMLDivElement>();

  const devices = createMemo(() => DEVICE_KINDS.map((kind) => ({
    kind,
    def: effectCatalog().find((candidate) => candidate.kind === kind)!,
  })));
  const instances = createMemo(() => (props.track.effects ?? []).flatMap((fx, index) =>
    fx.kind === deviceKind() ? [{ fx, index }] : [],
  ));
  const active = createMemo(() => {
    const selected = selectedEffect();
    return instances().find((instance) => instance.index === selected) ?? instances()[0];
  });
  const definition = createMemo(() => effectDef(deviceKind())!);
  const parameter = createMemo(() => {
    const params = definition().params;
    const param = params[paramIndex()] ?? params[0];
    if (!param) throw new Error(`The ${deviceKind()} effect has no parameters`);
    return param;
  });
  const activeParamIndex = () => Math.min(paramIndex(), Math.max(0, definition().params.length - 1));
  const points = () => active()?.fx.param_automation?.[activeParamIndex()] ?? [];
  const isAutomated = (index = activeParamIndex()) => (active()?.fx.param_automation?.[index]?.length ?? 0) >= 2;
  const staticValue = (index = activeParamIndex()) => {
    const entry = active();
    return entry?.fx.params[index]
      ?? nativeParamDefault(entry?.fx.kind ?? deviceKind(), index, definition());
  };
  const representative = (index = activeParamIndex()) => {
    const param = definition().params[index];
    const curve = active()?.fx.param_automation?.[index] ?? [];
    if (!param || curve.length < 2) return staticValue(index);
    if (controlMode(param) === "scale") return Math.max(param.min, ...curve.map((item) => item.value));
    return curve.reduce((sum, item) => sum + item.value, 0) / curve.length;
  };
  const range = (): AutoRange => ({
    lo: parameter().min,
    hi: parameter().max,
    label: shortParamName(parameter().name),
    fmt: (value) => formatParam(value, parameter()),
  });

  createEffect(() => {
    const kind = deviceKind();
    setSelectedEffect(null);
    setParamIndex(defaultParamIndex(kind));
  });
  createEffect(() => {
    const host = laneHost();
    if (!host || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver((entries) => {
      const width = entries[0]?.contentRect.width;
      if (width && Number.isFinite(width)) setLaneWidth(Math.max(1, width));
    });
    observer.observe(host);
    setLaneWidth(Math.max(1, host.getBoundingClientRect().width || 550));
    onCleanup(() => observer.disconnect());
  });

  function selectDevice(kind: DeviceKind) {
    setDeviceKind(kind);
  }

  function replaceEffect(index: number, replacement: EffectSpec, begin = true) {
    if (begin) props.onBeginEdit();
    props.onChangeEffects((props.track.effects ?? []).map((fx, current) => current === index ? replacement : fx));
  }

  function addDevice() {
    const effects = props.track.effects ?? [];
    props.onBeginEdit();
    props.onChangeEffects([...effects, createDefaultEffect(deviceKind())]);
    setSelectedEffect(effects.length);
  }

  function toggleEnabled() {
    const entry = active();
    if (!entry) return;
    replaceEffect(entry.index, { ...entry.fx, enabled: entry.fx.enabled === false });
  }

  function setManualParam(index: number, value: number, begin = false) {
    const entry = active();
    if (!entry) return;
    const params = normalizedParams(entry.fx, definition());
    params[index] = value;
    replaceEffect(entry.index, { ...entry.fx, params }, begin);
  }

  function setAudibleParam(index: number, raw: number) {
    const entry = active();
    const param = definition().params[index];
    if (!entry || !param) return;
    const value = Math.max(param.min, Math.min(param.max, raw));
    const curve = entry.fx.param_automation?.[index] ?? [];
    if (curve.length < 2) {
      setManualParam(index, value);
      return;
    }
    const mode = controlMode(param);
    const current = representative(index);
    const next = curve.map((point) => ({
      ...point,
      value: mode === "scale"
        ? current > param.min + 1e-9
          ? Math.max(param.min, Math.min(param.max, param.min + (point.value - param.min) * (value - param.min) / (current - param.min)))
          : value
        : Math.max(param.min, Math.min(param.max, point.value + value - current)),
    }));
    replaceEffect(entry.index, {
      ...entry.fx,
      param_automation: { ...entry.fx.param_automation, [index]: next },
    }, false);
  }

  function setCurve(next: AutoPoint[]) {
    const entry = active();
    if (!entry) return;
    replaceEffect(entry.index, {
      ...entry.fx,
      param_automation: { ...entry.fx.param_automation, [activeParamIndex()]: next },
    }, false);
  }

  function clearCurve() {
    const entry = active();
    if (!entry) return;
    const automation = { ...entry.fx.param_automation };
    delete automation[activeParamIndex()];
    replaceEffect(entry.index, {
      ...entry.fx,
      param_automation: Object.keys(automation).length ? automation : undefined,
    });
  }

  function applyShape(shape: Shape) {
    const entry = active();
    if (!entry) return;
    const index = activeParamIndex();
    const param = definition().params[index];
    if (!param) return;
    const high = representative(index);
    replaceEffect(entry.index, {
      ...entry.fx,
      param_automation: {
        ...entry.fx.param_automation,
        [index]: spliceShape(
          entry.fx.param_automation?.[index] ?? [],
          shape,
          props.phraseStart,
          props.phraseEnd,
          param.min,
          high,
        ),
      },
    });
  }

  function onPanelKeyDown(event: KeyboardEvent) {
    event.stopPropagation();
    if (event.key !== "Escape") return;
    event.preventDefault();
    props.onClose();
  }

  return (
    <aside
      class="fixed right-4 top-20 z-80 flex max-h-[calc(100vh-6rem)] w-[min(480px,calc(100vw-2rem))] flex-col overflow-hidden rounded-xl border border-(--color-border-strong) bg-(--color-surface) text-(--color-text) shadow-2xl"
      role="dialog"
      aria-modal="false"
      aria-labelledby="motion-panel-title"
      onKeyDown={onPanelKeyDown}
    >
      <header class="shrink-0 border-b border-(--color-border)">
        <div class="flex h-12 items-center gap-2 px-3">
          <span class="h-6 w-1 rounded-full" style={{ "background-color": props.trackColor }} aria-hidden="true" />
          <h2 id="motion-panel-title" class="min-w-0 truncate text-sm font-semibold">
            Motion <span class="font-normal text-(--color-text-dim)">· {props.track.name}</span>
          </h2>
          <Show when={props.track.fx_bypass}><span class="rounded bg-(--color-panel) px-1.5 py-0.5 text-[10px] uppercase text-(--color-text-muted)" title="the track effect chain is bypassed">Chain off</span></Show>
          <Show when={props.track.effect_chain_id != null}><span class="rounded bg-(--color-panel) px-1.5 py-0.5 text-[10px] uppercase text-(--color-text-muted)" title="edits follow this linked effect chain">Linked</span></Show>
          <Show when={props.onPlay}>
            <button class="icon-button ml-auto" onClick={() => props.onPlay?.()} aria-label={props.isPlaying ? "Stop motion loop" : "Loop motion phrase"} title="loop this phrase in song context">
              <UiIcon name={props.isPlaying ? "stop" : "play"}/>
            </button>
          </Show>
          <button class={props.onPlay ? "icon-button" : "icon-button ml-auto"} onClick={() => props.onClose()} aria-label="Close motion panel" title="Close"><UiIcon name="close"/></button>
        </div>
        <div class="grid grid-cols-2 px-3" role="tablist" aria-label="Motion scope">
          <button role="tab" aria-selected={mode() === "phrase"} class={`border-b-2 py-2 text-[11px] font-medium ${focusRing}`} classList={{ "border-(--color-accent)": mode() === "phrase", "border-transparent text-(--color-text-muted)": mode() !== "phrase" }} onClick={() => setMode("phrase")} aria-label="Phrase" title="Timeline motion"><span class="flex justify-center"><UiIcon name="automation"/></span></button>
          <button role="tab" aria-selected={mode() === "notes"} class={`border-b-2 py-2 text-[11px] font-medium ${focusRing}`} classList={{ "border-(--color-accent)": mode() === "notes", "border-transparent text-(--color-text-muted)": mode() !== "notes" }} onClick={() => setMode("notes")} aria-label="Notes" title="Restart motion on every note"><span class="flex justify-center"><UiIcon name="notes"/></span></button>
        </div>
      </header>

      <div class="flex-1 overflow-y-auto">
        <Show when={mode() === "phrase"} fallback={
          <div class="p-3">
            <NoteMotionControls notes={props.notes} bpm={props.bpm} onTransform={props.onTransformNotes} onBeginEdit={props.onBeginEdit} />
          </div>
        }>
          <div class="border-b border-(--color-border) p-2">
            <div class="grid grid-cols-5 gap-1" role="tablist" aria-label="Motion device">
              <For each={devices()}>{(device) => {
                const count = () => (props.track.effects ?? []).filter((fx) => fx.kind === device.kind).length;
                return (
                  <button
                    role="tab"
                    aria-selected={deviceKind() === device.kind}
                    aria-label={device.def.label}
                    title={device.def.label}
                    class={`relative rounded-lg border px-1 py-2 text-center transition-colors ${focusRing}`}
                    classList={{
                      "border-(--color-accent)/70 bg-(--color-accent)/12 text-(--color-text)": deviceKind() === device.kind,
                      "border-transparent text-(--color-text-muted) hover:border-(--color-border) hover:bg-(--color-panel)/60 hover:text-(--color-text)": deviceKind() !== device.kind,
                    }}
                    onClick={() => selectDevice(device.kind)}
                  >
                    <span class="block font-mono text-base leading-none" style={{ color: deviceKind() === device.kind ? props.trackColor : undefined }} aria-hidden="true">{DEVICE_META[device.kind].glyph}</span>
                    
                    <Show when={count() > 0}><span class="absolute right-1.5 top-1.5 h-1.5 w-1.5 rounded-full bg-(--color-accent)" aria-label={`${count()} on track`} /></Show>
                  </button>
                );
              }}</For>
            </div>
          </div>

          <Show when={active()} fallback={
            <div class="grid min-h-72 place-items-center p-6">
              <button class={`group grid h-40 w-full place-items-center rounded-xl border border-dashed border-(--color-border-strong) bg-(--color-bg)/45 transition-colors hover:border-(--color-accent)/60 hover:bg-(--color-panel)/35 ${focusRing}`} onClick={addDevice} aria-label={`Add ${definition().label}`}>
                <span>
                  <span class="mx-auto grid h-12 w-12 place-items-center rounded-full border border-(--color-border-strong) bg-(--color-panel) font-mono text-2xl text-(--color-accent-bright)" aria-hidden="true">+</span>
                  <span class="mt-3 block text-xs font-semibold">Add {DEVICE_META[deviceKind()].label}</span>
                </span>
              </button>
            </div>
          }>
            {(entry) => (
              <div class="p-3">
                <div class="mb-2 flex min-h-7 items-center gap-2">
                  <Show when={instances().length > 1} fallback={<span class="text-xs font-semibold">{definition().label}</span>}>
                    <select class="rounded-md border border-(--color-border) bg-(--color-bg) px-2 py-1 text-[11px] outline-none focus:border-(--color-accent)" aria-label={`${definition().label} instance`} value={entry().index} onChange={(event) => setSelectedEffect(Number(event.currentTarget.value))}>
                      <For each={instances()}>{(instance, index) => <option value={instance.index}>{DEVICE_META[deviceKind()].label} {index() + 1}</option>}</For>
                    </select>
                  </Show>
                  <span class="font-mono text-[10px] text-(--color-text-muted)">{beatLabel(props.phraseStart, props.beatsPerBar)}–{beatLabel(props.phraseEnd, props.beatsPerBar)}</span>
                  <button role="switch" aria-checked={entry().fx.enabled !== false} aria-label={`Enable ${definition().label}`} class={`ml-auto flex items-center gap-1.5 rounded px-1 py-1 text-[10px] text-(--color-text-muted) ${focusRing}`} onClick={toggleEnabled}>
                    <span class="relative h-4 w-7 rounded-full border" classList={{ "border-(--color-accent-bright) bg-(--color-accent)": entry().fx.enabled !== false, "border-(--color-border-strong) bg-(--color-bg)": entry().fx.enabled === false }}>
                      <span class="absolute top-px h-3 w-3 rounded-full bg-white transition-[left]" classList={{ "left-[13px]": entry().fx.enabled !== false, "left-px": entry().fx.enabled === false }} />
                    </span>
                    {entry().fx.enabled !== false ? "On" : "Off"}
                  </button>
                </div>

                <div class="overflow-hidden rounded-xl border border-(--color-border-strong) bg-(--color-bg)">
                  <div class="flex items-center gap-1 border-b border-(--color-border) px-2 py-1.5">
                    <For each={definition().params}>{(param, index) => (
                      <button
                        class="toggle rounded px-2 py-1 text-[10px]"
                        aria-pressed={activeParamIndex() === index()}
                        onClick={() => setParamIndex(index())}
                        aria-label={`Edit ${shortParamName(param.name)} automation${isAutomated(index()) ? ", automated" : ""}`}
                      >
                        <span class="inline-flex items-center gap-1">{shortParamName(param.name)}<Show when={isAutomated(index())}><UiIcon name="automation" size={10} /></Show></span>
                      </button>
                    )}</For>
                    <button class={`${control} ml-auto px-2 py-1 text-[10px]`} onClick={() => props.onShowAutomation(entry().index, activeParamIndex())} aria-label="Track lane" title="Show on timeline"><UiIcon name="automation" size={14}/></button>
                  </div>
                  <div ref={setLaneHost} class="relative h-[170px] w-full overflow-hidden" aria-label={`${range().label} motion canvas`}>
                    <div class="pointer-events-none absolute inset-0 z-10" aria-hidden="true">
                      <div class="absolute inset-y-0 border-x border-(--color-accent)/20 bg-(--color-accent)/5" style={{ left: `${Math.max(0, Math.min(100, props.phraseStart / Math.max(1, props.songBeats) * 100))}%`, width: `${Math.max(0, Math.min(100, (props.phraseEnd - props.phraseStart) / Math.max(1, props.songBeats) * 100))}%` }} />
                    </div>
                    <AutomationOverlay range={range()} points={points()} staticValue={staticValue()} songBeats={Math.max(1, props.songBeats)} pixelsPerBeat={laneWidth() / Math.max(1, props.songBeats)} height={170} trackColor={props.trackColor} onBeginEdit={props.onBeginEdit} hideClose={true} onChange={setCurve} onClose={() => {}} beatsPerBar={props.beatsPerBar} />
                  </div>
                  <div class="flex items-center justify-between border-t border-(--color-border) px-2 py-1 font-mono text-[10px] text-(--color-text-muted)" aria-hidden="true">
                    <span>{beatLabel(0, props.beatsPerBar)}</span>
                    <span class="min-w-0 truncate px-2" title={props.scopeLabel}>{beatLabel(props.phraseStart, props.beatsPerBar)}–{beatLabel(props.phraseEnd, props.beatsPerBar)}</span>
                    <span>{beatLabel(Math.max(1, props.songBeats), props.beatsPerBar)}</span>
                  </div>
                </div>

                <div class="mt-2 grid grid-cols-5 gap-1">
                  <For each={SHAPES}>{(shape) => (
                    <button class={`rounded-md border border-(--color-border) bg-(--color-bg)/55 px-1 py-1.5 font-mono text-[10px] text-(--color-text-dim) transition-colors hover:border-(--color-accent)/55 hover:bg-(--color-panel-hi) hover:text-(--color-text) ${focusRing}`} onClick={() => applyShape(shape.shape)} aria-label={`Apply ${shape.label} to ${shortParamName(parameter().name)}`} title={`${shape.label} across the selected phrase`}>
                      <span class="text-lg text-(--color-accent-bright)" aria-hidden="true">{shape.glyph}</span>
                    </button>
                  )}</For>
                </div>

                <div class="mt-3 grid grid-cols-1 gap-2" classList={{ "min-[420px]:grid-cols-2": definition().params.length === 2, "min-[420px]:grid-cols-3": definition().params.length >= 3 }}>
                  <For each={definition().params}>{(param, index) => (
                    <label class="min-w-0 rounded-lg border border-(--color-border) bg-(--color-bg)/45 px-2.5 py-2">
                      <span class="flex items-center justify-between gap-2 text-[10px] uppercase tracking-wider text-(--color-text-muted)">
                        {shortParamName(param.name)}
                        <output class="truncate font-mono text-[10px] normal-case tracking-normal text-(--color-text)">{formatParam(representative(index()), param)}</output>
                      </span>
                      <input class="mt-2 w-full accent-(--color-accent)" type="range" min={param.min} max={param.max} step={param.step} value={representative(index())} aria-label={`${definition().label} ${shortParamName(param.name)}${isAutomated(index()) ? " curve" : ""}`} onPointerDown={props.onBeginEdit} onKeyDown={props.onBeginEdit} onInput={(event) => setAudibleParam(index(), Number(event.currentTarget.value))} />
                    </label>
                  )}</For>
                </div>

                <div class="mt-2 flex h-7 items-center">
                  <Show when={isAutomated()}>
                    <span class="text-[10px] text-(--color-text-muted)">{points().length} pts</span>
                    <button class="ml-auto rounded px-2 py-1 text-[10px] text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)" onClick={clearCurve} aria-label={`Clear ${shortParamName(parameter().name)} automation`} title={`return to manual ${formatParam(staticValue(), parameter())}`}>Clear · {formatParam(staticValue(), parameter())}</button>
                  </Show>
                </div>
              </div>
            )}
          </Show>
        </Show>
      </div>
    </aside>
  );
}
