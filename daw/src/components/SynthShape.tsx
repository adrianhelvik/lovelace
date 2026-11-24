import { pictureDrag } from "./pictureDrag";
import MixValueField from "./MixValueField";
import { For, Show, createMemo, createSignal, untrack, type JSX } from "solid-js";
import {
  parseChain,
  extractEnvelope,
  extractFilter,
  envelopePath,
  envelopePoints,
  filterResponsePath,
  freqToX,
  xToFreq,
  withEnvelope,
  withDefaultEnvelope,
  withDefaultFilter,
  withFilterMode,
  withFilterKeyTracking,
  activeBasicWave,
  withBasicWaveChoice,
  waveformPath,
  BASIC_WAVES,
  extractMorph,
  withMorph,
  withMorphDepth,
  withWavetableFile,
  morphWaveformPath,
  morphLabel,
  MORPH_FRAMES,
  extractFmShape,
  oscillatorMode,
  withFmShape,
  withOscillatorMode,
  drumVoice,
  withDrumVoiceSetting,
  ENVELOPE_FIELDS,
  FILTER_FIELDS,
  envelopeFieldValue,
  envelopeHandleLabel,
  formatEnvelopeTime,
  withEnvelopeField,
  withFilterValues,
  filterDepthField,
  filterPeakCutoff,
  filterRangePath,
  withFilterDepth,
  extractLfo,
  withLfo,
  withoutLfo,
  withDefaultLfo,
  lfoWavePath,
  LFO_FIELDS,
  LFO_SHAPES,
  LFO_SYNC_LENGTHS,
  customStages,
  extractBlend,
  withBlend,
  withDefaultBlend,
  withoutBlend,
  blendWavePath,
  BLEND_FIELDS,
  extractVoicing,
  withVoicing,
  unisonCopies,
  VOICE_FIELDS,
  VOICE_MODES,
  type Voicing,
  type Blend,
  type BasicWave,
  type Lfo,
  type OscillatorMode,
  type Envelope,
  type EnvelopeKey,
} from "../synthShape";
import ParameterControl from "./ParameterControl";
import { pickWavetableFile } from "../project";
import { readSoundExpressionEffects } from "../soundExpressionEffects";

interface Props {
  /** The instrument / synth-out expression to visualize. */
  expression: string;
  /** When given, the filter curve becomes a draggable XY pad (x = cutoff,
   *  y = resonance) that rewrites the expression. Omit for a read-only view. */
  onChange?: (expression: string) => void;
  /** True where the pictures can use a whole column, as in the Track panel.
   *  The envelope and the filter then draw larger, one under the other. */
  wide?: boolean;
}

/** A live picture of an instrument's two timbral shapes — the amplitude
 *  envelope and the filter's frequency response — read straight from its source
 *  expression. Renders nothing it can't parse, so it never shows a wrong curve.
 *  Reactive: as the knobs rewrite the expression, these redraw. */

/** The FM sliders' ranges. They widen to hold a value already past them, so a
 *  loaded sound is never clamped by opening its panel. */
const ratioMin = (ratio: number) => Math.min(0.25, ratio);
const ratioMax = (ratio: number) => Math.max(16, Math.ceil(ratio));
const depthMax = (depth: number) => Math.max(2000, Math.ceil(depth / 500) * 500);

/** A typed number, such as "3.5" or "800 Hz", held to [min, max]. Text with
 *  no number in it is refused and the old value stays. */
export function typedInRange(text: string, min: number, max: number): number | null {
  const match = /-?\d+(?:[.,]\d+)?/.exec(text);
  if (!match) return null;
  const value = Number(match[0].replace(",", "."));
  return Number.isFinite(value) ? Math.max(min, Math.min(max, value)) : null;
}

export default function SynthShape(props: Props): JSX.Element {
  // The pictures' size in view box units. A wide picture also scales to the
  // width of its column. Fixed for the life of the shape: the drag frame below
  // is built once, and every caller passes a constant.
  const W = untrack(() => (props.wide ? 288 : 132));
  const H = untrack(() => (props.wide ? 96 : 46));
  const [hovered, setHovered] = createSignal<"a" | "ds" | "r" | null>(null);
  const [filterHover, setFilterHover] = createSignal(false);
  const env = createMemo(() => extractEnvelope(props.expression));
  const filter = createMemo(() => extractFilter(props.expression));
  const osc = createMemo(() => activeBasicWave(props.expression));
  const fm = createMemo(() => extractFmShape(props.expression));
  const mode = createMemo(() => oscillatorMode(props.expression));
  const morph = createMemo(() => extractMorph(props.expression));
  const sourceCalls = createMemo(() => parseChain(readSoundExpressionEffects(props.expression).sourceExpression));
  const hasEnvelopeStage = createMemo(() => sourceCalls().some(({ fn }) => fn === "adsr" || fn === "ar"));
  const hasFilterStage = createMemo(() => sourceCalls().some(({ fn }) => ["lpf", "hpf", "bpf", "ladder", "lpf_vel", "lpf_env"].includes(fn)));
  /** A drum voice has its own envelope, so it offers no envelope and no
   *  filter to add. */
  const drum = createMemo(() => drumVoice(props.expression));
  const lfo = createMemo(() => extractLfo(props.expression));
  const custom = createMemo(() => customStages(props.expression));
  const hasLfoStage = createMemo(() => sourceCalls().some(({ fn }) => fn === "modulate"));
  const blend = createMemo(() => extractBlend(props.expression));
  const hasBlendStage = createMemo(() => sourceCalls().some(({ fn }) => fn === "blend"));
  const voicing = createMemo(() => extractVoicing(props.expression));

  const hz = (f: number) => (f >= 1000 ? `${(f / 1000).toFixed(1)} kHz` : `${Math.round(f)} Hz`);
  const secs = formatEnvelopeTime;

  /** Write a cutoff + resonance into the filter call. Targets the real source
   *  call (`lpf` / `lpf_vel`) and the resonance arg at its correct index. */
  function setFilter(cutoff: number, res: number) {
    const f = filter();
    if (!f || !props.onChange) return;
    props.onChange(withFilterValues(props.expression, f, cutoff, res));
  }

  /** A drag on the filter picture. Sideways moves the cutoff, up and down
   *  the resonance. Both move from where they were at the press, and the
   *  drag locks to its first axis, as in the effect pictures. Shift makes
   *  the move four times finer. */
  const filterDrag = pictureDrag<{ cutoff: number; res: number }>(
    { width: W, height: H, left: 2, right: W - 2, top: 0, bottom: H },
    () => { const f = filter(); return f ? { cutoff: f.cutoff, res: f.res ?? 0 } : null; },
    (start, dx, dy, event) => {
      const scale = event.shiftKey ? 0.25 : 1;
      const cutoff = dx === 0 ? start.cutoff : xToFreq(freqToX(start.cutoff, W) + dx * scale, W);
      const res = Math.max(0, Math.min(1, start.res - (dy / H) * scale));
      setFilter(cutoff, res);
    },
  );

  /** Map a horizontal pointer position over the morph display to a morph
   *  position (0 = sine at the left, 1 = square at the right) and rewrite it
   *  into the expression. Shift damps the move for fine adjustment. */
  function dragMorph(e: PointerEvent, svg: SVGSVGElement) {
    const m = morph();
    if (!m || !props.onChange) return;
    const r = svg.getBoundingClientRect();
    let pos = Math.max(0, Math.min(1, (e.clientX - r.left) / r.width));
    if (e.shiftKey) pos = m.morph + (pos - m.morph) * 0.25;
    props.onChange(withMorph(props.expression, pos));
  }

  /** Open the OS file dialog for a WAV and swap the instrument's leading
   *  oscillator to a `wavetable_file(...)` over the picked file (Serum-style
   *  custom wavetable). No-op if the dialog is cancelled. */
  async function loadWavetable() {
    if (!props.onChange) return;
    const path = await pickWavetableFile();
    if (!path) return;
    props.onChange(withWavetableFile(props.expression, path));
  }

  /** Basename of a wavetable file's path token (quotes stripped), for the
   *  caption — e.g. `"/a/b/growl.wav"` → `growl.wav`. */
  function fileName(pathToken: string | null): string {
    if (!pathToken) return "wavetable";
    const unquoted = pathToken.replace(/^["']|["']$/g, "");
    const parts = unquoted.split(/[/\\]/);
    return parts[parts.length - 1] || unquoted;
  }

  // Envelope handle dragging. Times move multiplicatively (so a 5 ms attack and
  // a 3 s release are both reachable with the same gesture sensitivity);
  // sustain moves linearly with vertical travel. The drag works from a snapshot
  // taken at pointer-down so it never drifts as the curve redraws under it.
  type EnvHandle = "a" | "ds" | "r";
  const [envDrag, setEnvDrag] = createSignal<{ kind: EnvHandle; x: number; y: number; env0: Envelope } | null>(null);
  const clampT = (t: number) => Math.max(0.0005, Math.min(8, t));
  const clamp01 = (v: number) => Math.max(0, Math.min(1, v));

  function startEnv(kind: EnvHandle, e: PointerEvent & { currentTarget: Element }) {
    const en = env();
    if (!en || !props.onChange) return;
    e.preventDefault();
    e.stopPropagation();
    e.currentTarget.setPointerCapture(e.pointerId);
    setEnvDrag({ kind, x: e.clientX, y: e.clientY, env0: { ...en } });
  }
  function moveEnv(e: PointerEvent & { currentTarget: Element }) {
    const d = envDrag();
    if (!d || !props.onChange || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
    const fine = e.shiftKey ? 0.25 : 1; // Shift = fine adjustment
    const K = 0.012 * fine;
    const dx = e.clientX - d.x;
    const dy = e.clientY - d.y;
    const grow = (base: number) => clampT(Math.max(base, 0.0005) * Math.exp(dx * K));
    const next: Envelope = { ...d.env0 };
    if (d.kind === "a") next.attack = grow(d.env0.attack);
    else if (d.kind === "r") next.release = grow(d.env0.release);
    else {
      next.decay = grow(d.env0.decay);
      next.sustain = clamp01(d.env0.sustain - (dy / (H - 4)) * fine);
    }
    props.onChange(withEnvelope(props.expression, next));
  }
  const endEnv = () => setEnvDrag(null);

  /** Reset a single envelope param (or the sustain corner's pair) to a sensible
   *  default — double-click on its handle. */
  const ENV_DEFAULTS: Envelope = { attack: 0.005, decay: 0.1, sustain: 0.7, release: 0.2 };
  function resetEnv(kind: EnvHandle) {
    const en = env();
    if (!en || !props.onChange) return;
    const next: Envelope = { ...en };
    if (kind === "a") next.attack = ENV_DEFAULTS.attack;
    else if (kind === "r") next.release = ENV_DEFAULTS.release;
    else {
      next.decay = ENV_DEFAULTS.decay;
      next.sustain = ENV_DEFAULTS.sustain;
    }
    props.onChange(withEnvelope(props.expression, next));
  }

  return (
    <Show when={env() || filter() || osc() || fm() || morph() || drum() || (props.onChange && sourceCalls().length > 0)}>
      <div class="mb-3">
        <Show when={props.onChange && mode()}>
          <div class="mb-2 flex flex-wrap items-center gap-1" role="group" aria-label="Oscillator mode">
            <span class="mr-1 text-[10px] uppercase tracking-wider text-(--color-text-muted)">Synthesis</span>
            <For each={[{ id: "basic", label: "Basic" }, { id: "morph", label: "Morph" }, { id: "fm", label: "FM" }] as { id: OscillatorMode; label: string }[]}>
              {(option) => <button
                class="rounded border px-2 py-1 text-[10px] transition-colors"
                classList={{
                  "border-(--color-accent) bg-(--color-accent)/20 text-(--color-accent-bright)": mode() === option.id,
                  "border-(--color-border) text-(--color-text-muted) hover:bg-(--color-panel-hi)": mode() !== option.id,
                }}
                aria-label={`Use ${option.label} synthesis`}
                aria-pressed={mode() === option.id}
                onClick={() => props.onChange?.(withOscillatorMode(props.expression, option.id))}
              >{option.label}</button>}
            </For>
          </div>
        </Show>
        <div class="flex gap-2" classList={{ "flex-col": props.wide, "flex-wrap": !props.wide }}>
        <Show when={osc()}>
          {(o) => (
            <figure class="bg-(--color-bg) border border-(--color-border) rounded p-1.5">
              <svg width="44" height="46" viewBox="0 0 44 30" class="block mx-auto" role="img" aria-label={`waveform: ${o()}`}>
                <line x1="2" y1="15" x2="42" y2="15" stroke="var(--color-border)" stroke-width="0.5" />
                <path d={waveformPath(o(), 44, 30, 3)} fill="none" stroke="var(--color-accent-bright)" stroke-width="1.5" />
              </svg>
              <Show when={props.onChange} fallback={
                <figcaption class="text-[10px] text-(--color-text-muted) uppercase tracking-wider text-center mt-0.5">{o()}</figcaption>
              }>
                <div class="flex gap-0.5 mt-1 justify-center">
                  <For each={BASIC_WAVES}>
                    {(w) => (
                      <button
                        class="toggle flex min-w-9 flex-col items-center rounded-sm px-1 py-0.5"
                        aria-label={`Use ${w} waveform`}
                        aria-pressed={o() === w}
                        title={`${w} waveform`}
                        onClick={() => props.onChange?.(withBasicWaveChoice(props.expression, w))}
                      >
                        <svg width="16" height="10" viewBox="0 0 16 10" class="block">
                          <path
                            d={waveformPath(w, 16, 10, 1)}
                            fill="none"
                            stroke="currentColor"
                            stroke-width="1"
                          />
                        </svg>
                        <span class="text-[10px] capitalize">{w}</span>
                      </button>
                    )}
                  </For>
                </div>
                <Show when={!fm()}>
                  <button
                    class="mt-1 w-full text-[10px] uppercase tracking-wider text-(--color-text-muted) hover:text-(--color-accent-bright) border border-(--color-border) hover:border-(--color-accent) rounded px-1 py-0.5 transition-colors"
                    title="Load a WAV as a custom wavetable (Serum-style single-cycle frames)"
                    onClick={() => void loadWavetable()}
                  >
                    Load wavetable…
                  </button>
                </Show>
              </Show>
            </figure>
          )}
        </Show>
        <Show when={fm()}>
          {(shape) => <figure class="min-w-44 bg-(--color-bg) border border-(--color-border) rounded p-2 text-[10px] text-(--color-text-muted)">
            <figcaption class="mb-2 text-center uppercase tracking-wider">FM modulation</figcaption>
            <label class="mb-2 flex items-center gap-2">
              <span class="w-12">Ratio</span>
              <input type="range" min={ratioMin(shape().ratio)} max={ratioMax(shape().ratio)} step="0.01" value={shape().ratio}
                class="min-w-0 flex-1 accent-(--color-accent-bright)" aria-label="FM ratio"
                disabled={!props.onChange}
                onInput={(event) => props.onChange?.(withFmShape(props.expression, { ratio: event.currentTarget.valueAsNumber }))} />
              {/* Click the number to type one. It is held to the slider's range. */}
              <MixValueField label="FM ratio value" class="w-14 text-[10px]" value={shape().ratio}
                disabled={!props.onChange}
                format={(value) => value.toFixed(2)}
                parse={(text) => typedInRange(text, ratioMin(shape().ratio), ratioMax(shape().ratio))}
                onCommit={(ratio) => props.onChange?.(withFmShape(props.expression, { ratio }))} />
            </label>
            <label class="flex items-center gap-2">
              <span class="w-12">Depth</span>
              <input type="range" min="0" max={depthMax(shape().depth)} step="1" value={shape().depth}
                class="min-w-0 flex-1 accent-(--color-accent-bright)" aria-label="FM depth in Hz"
                disabled={!props.onChange}
                onInput={(event) => props.onChange?.(withFmShape(props.expression, { depth: event.currentTarget.valueAsNumber }))} />
              <MixValueField label="FM depth value" class="w-14 text-[10px]" value={shape().depth}
                disabled={!props.onChange}
                format={(value) => `${Math.round(value)} Hz`}
                parse={(text) => typedInRange(text, 0, depthMax(shape().depth))}
                onCommit={(depth) => props.onChange?.(withFmShape(props.expression, { depth }))} />
            </label>
          </figure>}
        </Show>
        <Show when={morph()}>
          {(m) => {
            const mx = () => 2 + m().morph * (W - 4);
            return (
              <figure class="bg-(--color-bg) border border-(--color-border) rounded p-1.5">
                <svg
                  width={W}
                  height={H}
                  viewBox={`0 0 ${W} ${H}`}
                  class="block"
                  classList={{ "cursor-ew-resize touch-none": !!props.onChange }}
                  role="img"
                  aria-label={`wavetable morph: ${morphLabel(m().morph)} (${m().morph.toFixed(2)})${m().modulated ? ", swept by a modulator" : ""}`}
                  on:pointerdown={(e: PointerEvent & { currentTarget: SVGSVGElement }) => {
                    if (!props.onChange) return;
                    e.preventDefault();
                    e.currentTarget.setPointerCapture(e.pointerId);
                    dragMorph(e, e.currentTarget);
                  }}
                  on:pointermove={(e: PointerEvent & { currentTarget: SVGSVGElement }) => {
                    if (props.onChange && e.currentTarget.hasPointerCapture(e.pointerId)) dragMorph(e, e.currentTarget);
                  }}
                  on:dblclick={() => props.onChange?.(withMorph(props.expression, 0))}
                >
                  <line x1="2" y1={H / 2} x2={W - 2} y2={H / 2} stroke="var(--color-border)" stroke-width="0.5" />
                  {/* frame tick marks: sine · tri · saw · square */}
                  <For each={MORPH_FRAMES}>
                    {(_f, i) => {
                      const fx = () => 2 + (i() / (MORPH_FRAMES.length - 1)) * (W - 4);
                      return <line x1={fx()} y1={H - 4} x2={fx()} y2={H - 2} stroke="var(--color-border-strong)" stroke-width="1" />;
                    }}
                  </For>
                  <path d={morphWaveformPath(m().morph, W, H, 3)} fill="none" stroke="var(--color-accent-bright)" stroke-width="1.5" />
                  <Show when={props.onChange}>
                    <line x1={mx()} y1="2" x2={mx()} y2={H - 2} stroke="var(--color-accent)" stroke-width="1" stroke-dasharray="2 2" stroke-opacity="0.6" />
                    <circle cx={mx()} cy="5" r="3" fill="var(--color-accent-bright)" stroke="var(--color-bg)" stroke-width="1" />
                  </Show>
                </svg>
                <figcaption class="text-[10px] text-(--color-text-muted) tracking-wide text-center mt-0.5 tabular">
                  <span class="uppercase">morph</span> ·{" "}
                  <Show when={m().isFile} fallback={<>{morphLabel(m().morph)} · </>}>
                    <span class="text-(--color-accent-bright)" title={m().path ?? ""}>{fileName(m().path)}</span> ·{" "}
                  </Show>
                  {m().morph.toFixed(2)}
                  <Show when={m().modulated}> · <span class="text-(--color-accent-bright)">mod</span></Show>
                </figcaption>
                <Show when={props.onChange}>
                  <input type="range" min="0" max="1" step="0.01" value={m().morph}
                    class="mt-1 block w-full accent-(--color-accent-bright)" aria-label="Wavetable morph position"
                    onInput={(event) => props.onChange?.(withMorph(props.expression, event.currentTarget.valueAsNumber))} />
                </Show>
                {/* Custom-wavetable file: allow replacing the WAV in place. The
                    morph preview approximates the timbre with the built-in bank
                    (the browser can't read the file's frames); the engine plays
                    the real frames. */}
                <Show when={props.onChange && m().isFile}>
                  <button
                    class="mt-1 w-full text-[10px] uppercase tracking-wider text-(--color-text-muted) hover:text-(--color-accent-bright) border border-(--color-border) hover:border-(--color-accent) rounded px-1 py-0.5 transition-colors"
                    title="Replace the wavetable WAV"
                    onClick={() => void loadWavetable()}
                  >
                    Replace wavetable…
                  </button>
                </Show>
                {/* Envelope/velocity depth: how far the note sweeps the morph
                    position (sprint 570). Only for morph_env / morph_vel. */}
                <Show when={props.onChange && m().depth != null}>
                  <label class="flex items-center gap-1 mt-1 text-[10px] text-(--color-text-muted) uppercase tracking-wide">
                    <span>{m().srcFn === "morph_vel" ? "vel" : "env"}</span>
                    <input
                      type="range"
                      min="0"
                      max="1"
                      step="0.01"
                      class="flex-1 accent-(--color-accent-bright)"
                      value={Math.max(0, Math.min(1, m().depth ?? 0))}
                      aria-label={`${m().srcFn === "morph_vel" ? "velocity" : "envelope"} morph depth: ${(m().depth ?? 0).toFixed(2)}`}
                      on:input={(e) =>
                        props.onChange?.(withMorphDepth(props.expression, e.currentTarget.valueAsNumber))
                      }
                    />
                    <span class="tabular">{(m().depth ?? 0).toFixed(2)}</span>
                  </label>
                </Show>
              </figure>
            );
          }}
        </Show>
        <Show when={blend()}>
          {(b) => <BlendFigure blend={b()} first={osc() ?? "saw"} wide={!!props.wide}
            onChange={props.onChange ? (next) => props.onChange?.(next ? withBlend(props.expression, next) : withoutBlend(props.expression)) : undefined} />}
        </Show>
        <Show when={env()}>
          {(e) => {
            return (
              <figure class="bg-(--color-bg) border border-(--color-border) rounded p-1.5" classList={{ "w-full": props.wide, "min-w-56": !!props.onChange && !props.wide }}>
                <svg
                  width={props.wide ? undefined : W}
                  height={props.wide ? undefined : H}
                  viewBox={`0 0 ${W} ${H}`}
                  class="block"
                  classList={{ "w-full h-auto": props.wide }}
                  role="img"
                  aria-label={`amplitude envelope: attack ${secs(e().attack)}, decay ${secs(e().decay)}, sustain ${e().sustain.toFixed(2)}, release ${secs(e().release)}`}
                >
                  <line x1="2" y1={H - 2} x2={W - 2} y2={H - 2} stroke="var(--color-border-strong)" stroke-width="1" />
                  <path
                    d={`${envelopePath(e(), W, H)} L 2 ${H - 2} Z`}
                    fill="var(--color-accent)"
                    fill-opacity="0.12"
                    stroke="none"
                  />
                  <path d={envelopePath(e(), W, H)} fill="none" stroke="var(--color-accent-bright)" stroke-width="1.5" />
                  <Show when={props.onChange}>
                    {(() => {
                      const pts = () => envelopePoints(e(), W, H);
                      const relMid = () => {
                        const p = pts();
                        return { x: (p.holdEnd.x + p.end.x) / 2, y: (p.holdEnd.y + p.end.y) / 2 };
                      };
                      const handle = (kind: EnvHandle, pt: () => { x: number; y: number }, cursor: string, title: string) => (
                        <g>
                          <circle
                            cx={pt().x}
                            cy={pt().y}
                            r="9"
                            fill="transparent"
                            class={`touch-none ${cursor}`}
                            data-envelope-handle={kind}
                            on:pointerenter={() => setHovered(kind)}
                            on:pointerleave={() => setHovered((now) => (now === kind ? null : now))}
                            on:pointerdown={(ev: PointerEvent & { currentTarget: Element }) => startEnv(kind, ev)}
                            on:pointermove={moveEnv}
                            on:pointerup={endEnv}
                            on:dblclick={() => resetEnv(kind)}
                          >
                            <title>{title}</title>
                          </circle>
                          <circle cx={pt().x} cy={pt().y} r="3.5" fill="var(--color-accent-bright)" stroke="var(--color-bg)" stroke-width="1" pointer-events="none" />
                        </g>
                      );
                      const labelAt = (kind: "a" | "ds" | "r") => (kind === "a" ? pts().peak : kind === "ds" ? pts().sustain : relMid());
                      return (
                        <>
                          <Show when={hovered() ?? (envDrag()?.kind ?? null)}>
                            {(kind) => {
                              const at = () => labelAt(kind());
                              const text = () => envelopeHandleLabel(kind(), e());
                              const anchor = () => (at().x > W * 0.6 ? "end" : at().x < W * 0.25 ? "start" : "middle");
                              return (
                                <text x={at().x} y={Math.max(9, at().y - 7)} text-anchor={anchor()} font-size={props.wide ? "9" : "7"}
                                  fill="var(--color-text)" stroke="var(--color-bg)" stroke-width="2.5" style={{ "paint-order": "stroke" }} pointer-events="none">
                                  {text()}
                                </text>
                              );
                            }}
                          </Show>
                          {handle("a", () => pts().peak, "cursor-ew-resize", "drag: attack · shift = fine · dbl-click resets")}
                          {handle("ds", () => pts().sustain, "cursor-move", "drag: decay (x) · sustain (y) · dbl-click resets")}
                          {handle("r", relMid, "cursor-ew-resize", "drag: release · shift = fine · dbl-click resets")}
                        </>
                      );
                    })()}
                  </Show>
                </svg>
                <Show when={props.onChange} fallback={
                  <figcaption class="text-[10px] text-(--color-text-muted) tracking-wide text-center mt-0.5 tabular">
                    A {secs(e().attack)} · D {secs(e().decay)} · S {e().sustain.toFixed(2)} · R {secs(e().release)}
                  </figcaption>
                }>
                  <figcaption class="sr-only">Amplitude envelope</figcaption>
                  <div class="mt-1.5 flex flex-col gap-1">
                    <For each={["attack", "decay", "sustain", "release"] as EnvelopeKey[]}>
                      {(key) => {
                        const field = ENVELOPE_FIELDS[key];
                        return (
                          <ParameterControl label={field.name} value={envelopeFieldValue(e(), key)} min={field.min} max={field.max} step={field.step}
                            unit={field.unit} scale={field.scale}
                            onInput={(value) => props.onChange?.(withEnvelopeField(props.expression, e(), key, value))}
                            onReset={() => props.onChange?.(withEnvelopeField(props.expression, e(), key, field.default))} />
                        );
                      }}
                    </For>
                  </div>
                </Show>
              </figure>
            );
          }}
        </Show>

        <Show when={filter()}>
          {(f) => {
            const cx = () => freqToX(f().cutoff, W);
            const peak = () => filterPeakCutoff(f());
            const range = () => filterRangePath(f(), W, H);
            const depthField = () => filterDepthField(f());
            return (
              <figure class="bg-(--color-bg) border border-(--color-border) rounded p-1.5" classList={{ "w-full": props.wide, "min-w-56": !!props.onChange && !props.wide }}>
                <svg
                  width={props.wide ? undefined : W}
                  height={props.wide ? undefined : H}
                  viewBox={`0 0 ${W} ${H}`}
                  class="block"
                  classList={{ "cursor-ew-resize touch-none": !!props.onChange, "w-full h-auto": props.wide }}
                  role="img"
                  aria-label={`${f().kind} response, cutoff ${hz(f().cutoff)}, resonance ${(f().res ?? 0).toFixed(2)}${peak() == null ? "" : `, opens to ${hz(peak()!)} ${f().envTracking ? "at the envelope's peak" : "at full velocity"}`}`}
                  on:pointerdown={props.onChange ? filterDrag.onPointerDown : undefined}
                  on:pointermove={props.onChange ? filterDrag.onPointerMove : undefined}
                  on:pointerup={props.onChange ? filterDrag.onPointerUp : undefined}
                  on:pointercancel={props.onChange ? filterDrag.onPointerUp : undefined}
                  on:dblclick={() => setFilter(1000, 0.3)}
                >
                  {/* 0 dB reference line (dbMin -36, dbMax 18 → 0 dB at this y) */}
                  <line
                    x1="2"
                    y1={H - 2 - (36 / 54) * (H - 4)}
                    x2={W - 2}
                    y2={H - 2 - (36 / 54) * (H - 4)}
                    stroke="var(--color-border)"
                    stroke-width="1"
                  />
                  <line x1={cx()} y1="2" x2={cx()} y2={H - 2} stroke="var(--color-accent)" stroke-width="1" stroke-dasharray="2 2" stroke-opacity="0.6" />
                  <path
                    d={`${filterResponsePath(f(), W, H)} L ${W - 2} ${H - 2} L 2 ${H - 2} Z`}
                    fill="var(--color-accent)"
                    fill-opacity="0.1"
                    stroke="none"
                  />
                  <Show when={range()}>
                    {(outline) => <path d={outline()} data-filter-range fill="var(--color-accent-bright)" fill-opacity="0.18" stroke="none" />}
                  </Show>
                  <Show when={peak() != null && range()}>
                    <path d={filterResponsePath({ ...f(), cutoff: peak()! }, W, H)} data-filter-peak fill="none"
                      stroke="var(--color-accent-bright)" stroke-width="1" stroke-dasharray="3 2" stroke-opacity="0.8" />
                    <line x1={freqToX(peak()!, W)} y1="2" x2={freqToX(peak()!, W)} y2={H - 2} stroke="var(--color-accent-bright)" stroke-width="1" stroke-dasharray="1 2" stroke-opacity="0.5" />
                  </Show>
                  <path d={filterResponsePath(f(), W, H)} fill="none" stroke="var(--color-accent-bright)" stroke-width="1.5" />
                  <Show when={props.onChange}>
                    <circle cx={cx()} cy="5" r={props.wide ? 4 : 3} fill="var(--color-accent-bright)" stroke="var(--color-bg)" stroke-width="1"
                      data-filter-handle on:pointerenter={() => setFilterHover(true)} on:pointerleave={() => setFilterHover(false)} />
                    <Show when={filterHover()}>
                      <text x={cx()} y={props.wide ? 20 : 15} text-anchor={cx() > W * 0.6 ? "end" : cx() < W * 0.25 ? "start" : "middle"} font-size={props.wide ? "9" : "7"}
                        fill="var(--color-text)" stroke="var(--color-bg)" stroke-width="2.5" style={{ "paint-order": "stroke" }} pointer-events="none">
                        Cutoff {hz(f().cutoff)} · resonance {(f().res ?? 0).toFixed(2)}
                      </text>
                    </Show>
                  </Show>
                </svg>
                <figcaption class="text-[10px] text-(--color-text-muted) tracking-wide text-center mt-0.5 tabular">
                  <span class="uppercase">{f().kind}</span> · {hz(f().cutoff)}<Show when={peak() != null && range()}> → {hz(peak()!)}</Show> · res {(f().res ?? 0).toFixed(2)}
                </figcaption>
                <Show when={props.onChange}>
                  <div class="mt-1.5 flex flex-col gap-1">
                    <ParameterControl label={FILTER_FIELDS.cutoff.name} value={Math.round(f().cutoff)} min={FILTER_FIELDS.cutoff.min} max={FILTER_FIELDS.cutoff.max}
                      step={FILTER_FIELDS.cutoff.step} unit={FILTER_FIELDS.cutoff.unit} scale={FILTER_FIELDS.cutoff.scale}
                      onInput={(value) => setFilter(value, f().res ?? 0)} onReset={() => setFilter(FILTER_FIELDS.cutoff.default, f().res ?? 0)} />
                    <ParameterControl label={FILTER_FIELDS.resonance.name} value={Math.round((f().res ?? 0) * 100) / 100} min={FILTER_FIELDS.resonance.min} max={FILTER_FIELDS.resonance.max}
                      step={FILTER_FIELDS.resonance.step} scale={FILTER_FIELDS.resonance.scale}
                      onInput={(value) => setFilter(f().cutoff, value)} onReset={() => setFilter(f().cutoff, FILTER_FIELDS.resonance.default)} />
                  </div>
                </Show>
                <Show when={props.onChange && f().kind === "lpf"}>
                  {(() => {
                    const mode = (): "fixed" | "vel" | "env" =>
                      f().velTracking ? "vel" : f().envTracking ? "env" : "fixed";
                    const opt = (m: "fixed" | "vel" | "env", label: string, title: string) => (
                      <button
                        class="toggle flex-1 rounded-sm py-0.5 text-[10px] uppercase tracking-wider"
                        aria-pressed={mode() === m}
                        title={title}
                        onClick={() => props.onChange?.(withFilterMode(props.expression, m))}
                      >
                        {label}
                      </button>
                    );
                    return (
                      <div class="mt-1 flex gap-0.5" title="how the cutoff moves">
                        {opt("fixed", "fix", "fixed cutoff")}
                        {opt("vel", "vel", "velocity opens the cutoff — harder notes brighter (lpf_vel)")}
                        {opt("env", "env", "the amp envelope sweeps the cutoff — plucky / breathing (lpf_env)")}
                      </div>
                    );
                  })()}
                </Show>
                <Show when={props.onChange && depthField()}>
                  {(field) => (
                    <div class="mt-1" title={f().envTracking
                      ? "How far the envelope moves the cutoff at its peak. Below zero, the envelope closes the filter."
                      : "How far a note at full velocity moves the cutoff. Below zero, harder notes are darker."}>
                      <ParameterControl label={field().name} value={Math.round(f().velDepth ?? 0)} min={field().min} max={field().max}
                        step={field().step} unit={field().unit} scale={field().scale}
                        onInput={(value) => props.onChange?.(withFilterDepth(props.expression, value))}
                        onReset={() => props.onChange?.(withFilterDepth(props.expression, field().default))} />
                    </div>
                  )}
                </Show>
                <Show when={props.onChange}>
                  <label
                    class="flex items-center gap-1 mt-1 text-[10px] text-(--color-text-muted) uppercase tracking-wide"
                    title="Keyboard tracking: at 100%, the cutoff doubles for each octave above the root note"
                  >
                    <span>key</span>
                    <input
                      type="range"
                      min="0"
                      max="1"
                      step="0.01"
                      class="flex-1 accent-(--color-accent-bright)"
                      value={Math.max(0, Math.min(1, f().keyTracking ?? 0))}
                      aria-label={`Filter keyboard tracking: ${Math.round((f().keyTracking ?? 0) * 100)}%`}
                      on:input={(e) =>
                        props.onChange?.(
                          withFilterKeyTracking(props.expression, e.currentTarget.valueAsNumber),
                        )
                      }
                    />
                    <span class="w-7 text-right tabular">{Math.round((f().keyTracking ?? 0) * 100)}%</span>
                  </label>
                </Show>
              </figure>
            );
          }}
        </Show>
        <Show when={drum()}>
          {(voice) => (
            <figure class="min-w-56 flex-1 rounded border border-(--color-border) bg-(--color-bg) p-2" aria-label={voice().label}>
              <figcaption class="mb-1.5 text-[10px] uppercase tracking-wider text-(--color-text-muted)">{voice().label}</figcaption>
              <Show when={voice().setting} fallback={<p class="text-[11px] text-(--color-text-dim)">Each drum plays its own voice. The kit has no settings.</p>}>
                {(setting) => (
                  <Show when={voice().value != null} fallback={<p class="text-[11px] text-(--color-text-dim)">The {setting().name} is set by code. Edit it as code.</p>}>
                    <ParameterControl label={setting().name} value={voice().value!} min={setting().min} max={setting().max} step={setting().step} unit={setting().unit}
                      onInput={(value) => props.onChange?.(withDrumVoiceSetting(props.expression, value))}
                      onReset={() => props.onChange?.(withDrumVoiceSetting(props.expression, setting().default))} />
                  </Show>
                )}
              </Show>
            </figure>
          )}
        </Show>
        <Show when={lfo()}>
          {(l) => <LfoFigure lfo={l()} wide={!!props.wide} hasFilter={hasFilterStage()}
            onChange={props.onChange ? (next) => props.onChange?.(next ? withLfo(props.expression, next) : withoutLfo(props.expression)) : undefined} />}
        </Show>
        <Show when={sourceCalls().length > 0 && !drum() && voicing()}>
          {(v) => <VoicesFigure voicing={v()} wide={!!props.wide}
            onChange={props.onChange ? (next) => props.onChange?.(withVoicing(props.expression, next)) : undefined} />}
        </Show>
        <Show when={custom().length > 0}>
          <figure class="min-w-0 rounded border border-(--color-border) bg-(--color-bg) p-2" classList={{ "w-full": props.wide, "min-w-56": !props.wide }} aria-label="Custom">
            <figcaption class="mb-1 text-[10px] uppercase tracking-wider text-(--color-text-muted)">Custom</figcaption>
            <p class="mb-1 text-[10px] text-(--color-text-dim)">These parts play as written. Edit them as code.</p>
            <For each={custom()}>
              {(text) => <code class="mb-0.5 block break-all rounded bg-(--color-panel-hi) px-1.5 py-1 font-mono text-[10px] text-(--color-text)">{text}</code>}
            </For>
          </figure>
        </Show>
        <Show when={props.onChange && (mode() || morph()) && !hasBlendStage()}>
          <button class="self-start rounded border border-(--color-border) px-2 py-1 text-[10px] text-(--color-text-dim) hover:bg-(--color-panel-hi)" onClick={() => props.onChange?.(withDefaultBlend(props.expression))}>
            Add second oscillator
          </button>
        </Show>
        <Show when={props.onChange && sourceCalls().length > 0 && !hasLfoStage() && !drum()}>
          <button class="self-start rounded border border-(--color-border) px-2 py-1 text-[10px] text-(--color-text-dim) hover:bg-(--color-panel-hi)" onClick={() => props.onChange?.(withDefaultLfo(props.expression))}>
            Add LFO
          </button>
        </Show>
        <Show when={props.onChange && sourceCalls().length > 0 && !hasEnvelopeStage() && !drum()}>
          <button class="self-start rounded border border-(--color-border) px-2 py-1 text-[10px] text-(--color-text-dim) hover:bg-(--color-panel-hi)" onClick={() => props.onChange?.(withDefaultEnvelope(props.expression))}>
            Add envelope
          </button>
        </Show>
        <Show when={props.onChange && sourceCalls().length > 0 && !hasFilterStage() && !drum()}>
          <button class="self-start rounded border border-(--color-border) px-2 py-1 text-[10px] text-(--color-text-dim) hover:bg-(--color-panel-hi)" onClick={() => props.onChange?.(withDefaultFilter(props.expression))}>
            Add filter
          </button>
        </Show>
        </div>
      </div>
    </Show>
  );
}

/** The note length `note` (`1/8`, `2/1`) in whole notes. */
function wholeNotes(note: string): number {
  const [num, den] = note.split("/").map(Number);
  return (num ?? 1) / (den ?? 1);
}

/** The sound's LFO: a picture of its wave, its rate, its shape, and how far
 *  it moves the pitch, the filter and the level. */
function LfoFigure(props: { lfo: Lfo; wide: boolean; hasFilter: boolean; onChange?: (lfo: Lfo | null) => void }): JSX.Element {
  // Fixed for the life of the figure, as in SynthShape.
  const W = untrack(() => (props.wide ? 288 : 132));
  const H = untrack(() => (props.wide ? 48 : 30));
  const set = (change: Partial<Lfo>) => props.onChange?.({ ...props.lfo, ...change });
  // The picture spans one second, or one bar when the rate follows the
  // tempo. A cycle longer than a bar gets as many bars as it takes.
  const view = () => {
    const rate = props.lfo.rate;
    if ("hz" in rate) return { cycles: rate.hz, span: "1 second" };
    const bars = Math.max(1, wholeNotes(rate.note));
    return { cycles: bars / wholeNotes(rate.note), span: bars === 1 ? "1 bar" : `${bars} bars` };
  };
  const synced = () => "note" in props.lfo.rate;
  const syncIndex = () => {
    const rate = props.lfo.rate;
    return "note" in rate ? LFO_SYNC_LENGTHS.indexOf(rate.note as (typeof LFO_SYNC_LENGTHS)[number]) : -1;
  };
  const f = LFO_FIELDS;
  const toggle = "toggle flex-1 rounded-sm py-0.5 text-[10px]";
  return (
    <figure class="min-w-0 rounded border border-(--color-border) bg-(--color-bg) p-1.5" classList={{ "w-full": props.wide, "min-w-56": !props.wide }} aria-label="LFO">
      <div class="mb-1 flex items-center justify-between">
        <figcaption class="text-[10px] uppercase tracking-wider text-(--color-text-muted)">LFO</figcaption>
        <Show when={props.onChange}>
          <button class="rounded px-1 text-[10px] text-(--color-text-dim) hover:bg-(--color-panel-hi)" aria-label="Remove the LFO" title="Remove the LFO" onClick={() => props.onChange?.(null)}>Remove</button>
        </Show>
      </div>
      <svg width={props.wide ? undefined : W} height={props.wide ? undefined : H} viewBox={`0 0 ${W} ${H}`} class="block" classList={{ "w-full h-auto": props.wide }}
        role="img" aria-label={`LFO wave: ${props.lfo.shape}, ${Math.round(view().cycles * 100) / 100} cycles in ${view().span}`}>
        <line x1="2" y1={H / 2} x2={W - 2} y2={H / 2} stroke="var(--color-border)" stroke-width="0.5" />
        <path d={lfoWavePath(props.lfo.shape, view().cycles, W, H, 3)} fill="none" stroke="var(--color-accent-bright)" stroke-width="1.25" />
      </svg>
      <div class="mt-0.5 text-center text-[10px] tabular text-(--color-text-muted)">{view().span}</div>
      <Show when={props.onChange}>
        <div class="mt-1.5 flex flex-col gap-1">
          <div class="flex gap-0.5" role="group" aria-label="Rate in">
            <button class={toggle} aria-pressed={!synced()} aria-label="Rate in Hz" title="A rate in Hz"
              onClick={() => { if (synced()) set({ rate: { hz: f.rate.default } }); }}>Hz</button>
            <button class={toggle} aria-pressed={synced()} aria-label="Sync the rate to the tempo" title="One cycle per note length, at the song's tempo"
              onClick={() => { if (!synced()) set({ rate: { note: "1/8" } }); }}>Sync</button>
          </div>
          <Show when={synced()} fallback={
            <ParameterControl label={f.rate.name} value={"hz" in props.lfo.rate ? props.lfo.rate.hz : f.rate.default} min={f.rate.min} max={f.rate.max} step={f.rate.step}
              unit={f.rate.unit} scale={f.rate.scale}
              onInput={(hz) => set({ rate: { hz } })} onReset={() => set({ rate: { hz: f.rate.default } })} />
          }>
            <ParameterControl label={f.rate.name} value={syncIndex()} min={0} max={LFO_SYNC_LENGTHS.length - 1} step={1}
              choices={LFO_SYNC_LENGTHS.map((note, i) => ({ value: i, label: note }))}
              onInput={(i) => set({ rate: { note: LFO_SYNC_LENGTHS[i] ?? "1/8" } })} />
          </Show>
          <div class="flex gap-0.5" role="group" aria-label="LFO shape">
            <For each={LFO_SHAPES}>
              {(shape) => (
                <button class="toggle flex min-w-0 flex-1 flex-col items-center rounded-sm px-0.5 py-0.5" aria-pressed={props.lfo.shape === shape}
                  aria-label={`${shape.charAt(0).toUpperCase()}${shape.slice(1)} LFO`} title={`${shape} wave`} onClick={() => set({ shape })}>
                  <svg width="16" height="10" viewBox="0 0 16 10" class="block"><path d={lfoWavePath(shape, 1, 16, 10, 1)} fill="none" stroke="currentColor" stroke-width="1" /></svg>
                  <span class="text-[10px] capitalize">{shape}</span>
                </button>
              )}
            </For>
          </div>
          <div title="How far the LFO moves the pitch, in semitones each way">
            <ParameterControl label={f.pitch.name} value={props.lfo.pitch} min={f.pitch.min} max={f.pitch.max} step={f.pitch.step} unit={f.pitch.unit}
              onInput={(pitch) => set({ pitch })} onReset={() => set({ pitch: 0 })} />
          </div>
          <Show when={props.hasFilter || props.lfo.cutoff !== 0}>
            <div title="How far the LFO moves the filter's cutoff, in octaves each way">
              <ParameterControl label={f.cutoff.name} value={props.lfo.cutoff} min={f.cutoff.min} max={f.cutoff.max} step={f.cutoff.step} unit={f.cutoff.unit}
                onInput={(cutoff) => set({ cutoff })} onReset={() => set({ cutoff: 0 })} />
            </div>
          </Show>
          <div title="How deep the LFO dips the level">
            <ParameterControl label={f.level.name} value={Math.round(props.lfo.level * 100)} min={f.level.min} max={f.level.max} step={f.level.step} unit={f.level.unit}
              onInput={(percent) => set({ level: percent / 100 })} onReset={() => set({ level: 0 })} />
          </div>
          <label class="flex items-center gap-1.5 text-[10px] text-(--color-text-muted)"
            title="On: every note starts the LFO from the start of its cycle, as a pluck wants. Off: the LFO runs with the song, as a pad wants.">
            <input type="checkbox" checked={props.lfo.retrigger} class="accent-(--color-accent-bright)"
              onChange={(e) => set({ retrigger: e.currentTarget.checked })} />
            Restart on each note
          </label>
        </div>
      </Show>
    </figure>
  );
}

/** The sound's second oscillator, sub and noise: a picture of the summed
 *  wave, the second wave, its pitch, and the three levels. */
function BlendFigure(props: { blend: Blend; first: BasicWave; wide: boolean; onChange?: (blend: Blend | null) => void }): JSX.Element {
  // Fixed for the life of the figure, as in SynthShape.
  const W = untrack(() => (props.wide ? 288 : 132));
  const H = untrack(() => (props.wide ? 56 : 34));
  const set = (change: Partial<Blend>) => props.onChange?.({ ...props.blend, ...change });
  const f = BLEND_FIELDS;
  const interval = () => {
    const st = props.blend.semitones + props.blend.cents / 100;
    if (st === 0) return "at the same pitch";
    const n = Math.round(Math.abs(st) * 100) / 100;
    return `${n} semitone${n === 1 ? "" : "s"} ${st > 0 ? "up" : "down"}`;
  };
  const percent = (key: "mix" | "sub" | "noise") => (
    <ParameterControl label={f[key].name} value={Math.round(props.blend[key] * 100)} min={f[key].min} max={f[key].max} step={f[key].step} unit={f[key].unit}
      onInput={(v) => set({ [key]: v / 100 })} onReset={() => set({ [key]: f[key].default / 100 })} />
  );
  return (
    <figure class="min-w-0 rounded border border-(--color-border) bg-(--color-bg) p-1.5" classList={{ "w-full": props.wide, "min-w-56": !props.wide }} aria-label="Second oscillator">
      <div class="mb-1 flex items-center justify-between">
        <figcaption class="text-[10px] uppercase tracking-wider text-(--color-text-muted)">Second oscillator</figcaption>
        <Show when={props.onChange}>
          <button class="rounded px-1 text-[10px] text-(--color-text-dim) hover:bg-(--color-panel-hi)" aria-label="Remove the second oscillator" title="Remove the second oscillator, the sub and the noise" onClick={() => props.onChange?.(null)}>Remove</button>
        </Show>
      </div>
      <svg width={props.wide ? undefined : W} height={props.wide ? undefined : H} viewBox={`0 0 ${W} ${H}`} class="block" classList={{ "w-full h-auto": props.wide }}
        role="img" aria-label={`summed wave: ${props.first} and ${props.blend.wave} ${interval()}, mix ${Math.round(props.blend.mix * 100)}%, sub ${Math.round(props.blend.sub * 100)}%, noise ${Math.round(props.blend.noise * 100)}%`}>
        <line x1="2" y1={H / 2} x2={W - 2} y2={H / 2} stroke="var(--color-border)" stroke-width="0.5" />
        <line x1="2" y1="2" x2={W - 2} y2="2" stroke="var(--color-border)" stroke-width="0.5" stroke-dasharray="2 3" />
        <line x1="2" y1={H - 2} x2={W - 2} y2={H - 2} stroke="var(--color-border)" stroke-width="0.5" stroke-dasharray="2 3" />
        <path d={blendWavePath(props.first, props.blend, W, H, 2)} fill="none" stroke="var(--color-accent-bright)" stroke-width="1.25" />
      </svg>
      <Show when={props.onChange}>
        <div class="mt-1.5 flex flex-col gap-1">
          <div class="flex gap-0.5" role="group" aria-label="Second oscillator wave">
            <For each={BASIC_WAVES}>
              {(w) => (
                <button class="toggle flex min-w-0 flex-1 flex-col items-center rounded-sm px-0.5 py-0.5" aria-pressed={props.blend.wave === w}
                  aria-label={`Second oscillator: ${w}`} title={`${w} wave`} onClick={() => set({ wave: w })}>
                  <svg width="16" height="10" viewBox="0 0 16 10" class="block"><path d={waveformPath(w, 16, 10, 1)} fill="none" stroke="currentColor" stroke-width="1" /></svg>
                  <span class="text-[10px] capitalize">{w}</span>
                </button>
              )}
            </For>
          </div>
          <div title="How far the second oscillator sits from the note, in semitones">
            <ParameterControl label={f.semitones.name} value={props.blend.semitones} min={f.semitones.min} max={f.semitones.max} step={f.semitones.step} unit={f.semitones.unit}
              onInput={(semitones) => set({ semitones })} onReset={() => set({ semitones: 0 })} />
          </div>
          <div title="A fine detune of the second oscillator, in cents (hundredths of a semitone)">
            <ParameterControl label={f.cents.name} value={props.blend.cents} min={f.cents.min} max={f.cents.max} step={f.cents.step} unit={f.cents.unit}
              onInput={(cents) => set({ cents })} onReset={() => set({ cents: 0 })} />
          </div>
          <div title="0% plays the first oscillator alone, 100% the second alone">{percent("mix")}</div>
          <div title="A sine one octave below the note">{percent("sub")}</div>
          <div title="White noise, for breath and grit">{percent("noise")}</div>
        </div>
      </Show>
    </figure>
  );
}

const MODE_LABEL: Record<Voicing["mode"], { label: string; title: string }> = {
  poly: { label: "Poly", title: "Every note plays on a voice of its own" },
  mono: { label: "Mono", title: "One note at a time. A new note cuts the old one and starts the envelope again" },
  legato: { label: "Legato", title: "One note at a time. A note that starts while the old one is held takes over its envelope, with no new attack" },
};

/** How the sound plays its notes: Poly, Mono or Legato, the glide between
 *  notes, and unison copies of each note with a picture of where they sit
 *  in pitch and across the stereo field. */
function VoicesFigure(props: { voicing: Voicing; wide: boolean; onChange?: (voicing: Voicing) => void }): JSX.Element {
  // Fixed for the life of the figure, as in SynthShape.
  const W = untrack(() => (props.wide ? 288 : 132));
  const H = untrack(() => (props.wide ? 48 : 34));
  const set = (change: Partial<Voicing>) => props.onChange?.({ ...props.voicing, ...change });
  const f = VOICE_FIELDS;
  const toggle = "toggle flex-1 rounded-sm py-0.5 text-[10px]";
  const copies = () => unisonCopies(props.voicing);
  // The picture's pitch axis reaches a little past the outermost copies.
  const reach = () => Math.max(1, props.voicing.detune) * 1.25;
  const x = (pan: number) => W / 2 + pan * (W / 2 - 10);
  const y = (cents: number) => H / 2 - (cents / reach()) * (H / 2 - 4);
  const describe = () =>
    `${props.voicing.unison} copies, ${props.voicing.detune} cents to the outermost each way, spread ${Math.round(props.voicing.spread * 100)}%`;
  return (
    <figure class="min-w-0 rounded border border-(--color-border) bg-(--color-bg) p-1.5" classList={{ "w-full": props.wide, "min-w-56": !props.wide }} aria-label="Voices">
      <figcaption class="mb-1 text-[10px] uppercase tracking-wider text-(--color-text-muted)">Voices</figcaption>
      <Show when={props.voicing.unison > 1}>
        <svg width={props.wide ? undefined : W} height={props.wide ? undefined : H} viewBox={`0 0 ${W} ${H}`} class="mb-1 block" classList={{ "w-full h-auto": props.wide }}
          role="img" aria-label={`Unison: ${describe()}`}>
          <line x1="8" y1={H / 2} x2={W - 8} y2={H / 2} stroke="var(--color-border)" stroke-width="0.5" stroke-dasharray="2 3" />
          <line x1={W / 2} y1="2" x2={W / 2} y2={H - 2} stroke="var(--color-border)" stroke-width="0.5" />
          <text x="1" y={H / 2 + 3} font-size="8" fill="var(--color-text-muted)">L</text>
          <text x={W - 6} y={H / 2 + 3} font-size="8" fill="var(--color-text-muted)">R</text>
          <For each={copies()}>
            {(copy) => <line x1={x(copy.pan) - 5} y1={y(copy.cents)} x2={x(copy.pan) + 5} y2={y(copy.cents)} stroke="var(--color-accent-bright)" stroke-width="2.5" stroke-linecap="round" />}
          </For>
        </svg>
      </Show>
      <Show when={props.onChange} fallback={<p class="text-[11px] text-(--color-text-dim)">{MODE_LABEL[props.voicing.mode].label}</p>}>
        <div class="flex flex-col gap-1">
          <div class="flex gap-0.5" role="group" aria-label="Voice mode">
            <For each={VOICE_MODES}>
              {(mode) => (
                <button class={toggle} aria-pressed={props.voicing.mode === mode} title={MODE_LABEL[mode].title} onClick={() => set({ mode })}>
                  {MODE_LABEL[mode].label}
                </button>
              )}
            </For>
          </div>
          <div title="How long the pitch takes to slide from the last note to a new one. 0 is no glide">
            <ParameterControl label={f.glide.name} value={Math.round(props.voicing.glide * 1000)} min={f.glide.min} max={f.glide.max} step={f.glide.step} unit={f.glide.unit}
              onInput={(ms) => set({ glide: ms / 1000 })} onReset={() => set({ glide: 0, legatoGlide: false })} />
          </div>
          <label class="flex items-center gap-1.5 text-[10px]" classList={{ "text-(--color-text-muted)": props.voicing.glide > 0, "text-(--color-text-dim)": props.voicing.glide === 0 }}
            title="On: the pitch slides only to a note that starts while another is held. Off: it slides to every note">
            <input type="checkbox" checked={props.voicing.legatoGlide} disabled={props.voicing.glide === 0} class="accent-(--color-accent-bright)"
              onChange={(e) => set({ legatoGlide: e.currentTarget.checked })} />
            Only on overlapping notes
          </label>
          <div title="How many copies of each note play, detuned and spread across the stereo field">
            <ParameterControl label={f.unison.name} value={props.voicing.unison} min={f.unison.min} max={f.unison.max} step={f.unison.step}
              onInput={(unison) => set(props.voicing.unison === 1 && unison > 1 && props.voicing.detune === 0
                ? { unison, detune: f.detune.default, spread: f.spread.default / 100 }
                : { unison })}
              onReset={() => set({ unison: 1 })} />
          </div>
          <Show when={props.voicing.unison > 1}>
            <div title="How far the outermost copies are from the note, in cents each way">
              <ParameterControl label={f.detune.name} value={props.voicing.detune} min={f.detune.min} max={f.detune.max} step={f.detune.step} unit={f.detune.unit}
                onInput={(detune) => set({ detune })} onReset={() => set({ detune: f.detune.default })} />
            </div>
            <div title="How far the copies sit toward the sides. 0% puts them all in the middle">
              <ParameterControl label={f.spread.name} value={Math.round(props.voicing.spread * 100)} min={f.spread.min} max={f.spread.max} step={f.spread.step} unit={f.spread.unit}
                onInput={(percent) => set({ spread: percent / 100 })} onReset={() => set({ spread: f.spread.default / 100 })} />
            </div>
          </Show>
          <div title="How far each copy wanders off its tuning over time, slowly and unevenly, the way a player's pitch never holds still. In cents. The same in every playback">
            <ParameterControl label={f.drift.name} value={props.voicing.drift} min={f.drift.min} max={f.drift.max} step={f.drift.step} unit={f.drift.unit}
              onInput={(drift) => set({ drift })} onReset={() => set({ drift: 0 })} />
          </div>
        </div>
      </Show>
    </figure>
  );
}
