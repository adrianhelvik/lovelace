import { Show, onCleanup, type JSX } from "solid-js";
import { formatGainDb, formatPan } from "../units";
import { menuSeparator, openContextMenu } from "../contextMenu";
import { mixControlMenu } from "../mixControlMenu";
import UiIcon from "./UiIcon";

interface Props {
  trackName: string;
  volume: number;
  pan: number;
  volumeAutomated: boolean;
  panAutomated: boolean;
  /** The range a volume curve covers, such as "−5.2 to −1.7 dB". */
  volumeCurveText?: string | null;
  /** The range a pan curve covers, such as "L20 to R40". */
  panCurveText?: string | null;
  /** The automation lane open on the track, if any. Its readout shows pressed. */
  automationView?: string;
  onBeginEdit?: () => void;
  onAutomate?: (parameter: "volume" | "pan") => void;
  onChangeVolume: (value: number) => void;
  onChangePan: (value: number) => void;
}

const clamp = (value: number, min: number, max: number) => Math.max(min, Math.min(max, value));
/** Movement (px) after which a drag picks the axis it started along. */
const AXIS_LOCK_PX = 3;

/** A slider keeps its own keys from the track's shortcuts. Space and the
 *  keys with Cmd or Ctrl, such as undo, still reach the app. */
function keepSliderKeys(event: KeyboardEvent) {
  if (event.metaKey || event.ctrlKey || event.key === " ") return;
  event.stopPropagation();
}

export default function TrackMixPad(props: Props): JSX.Element {
  let padRef: HTMLDivElement | undefined;
  let stopDrag: (() => void) | undefined;
  const panText = () => formatPan(props.pan);
  const dotLeft = () => 4 + clamp((props.pan + 1) / 2, 0, 1) * 92;
  const dotTop = () => 8 + (1 - clamp(props.volume / 1.5, 0, 1)) * 84;

  function beginDrag(event: PointerEvent) {
    if (event.button !== 0 || (props.volumeAutomated && props.panAutomated) || !padRef) return;
    event.preventDefault();
    event.stopPropagation();
    stopDrag?.();
    const ownerWindow = padRef.ownerDocument.defaultView;
    if (!ownerWindow) return;
    const pointerId = event.pointerId;
    const startX = event.clientX;
    const startY = event.clientY;
    const startPan = props.pan;
    const startVolume = props.volume;
    const rect = padRef.getBoundingClientRect();
    const panTravel = Math.max(64, rect.width * 0.8);
    const volumeTravel = Math.max(32, rect.height * 1.65);
    props.onBeginEdit?.();
    try { padRef.setPointerCapture?.(pointerId); } catch { /* stable window tracking remains */ }
    // A drag changes pan or volume, whichever way it starts. Shift changes both.
    let axis: "pan" | "volume" | null = null;
    const move = (next: PointerEvent) => {
      if (next.pointerId !== pointerId) return;
      next.preventDefault();
      const dx = next.clientX - startX;
      const dy = next.clientY - startY;
      if (!next.shiftKey && axis === null) {
        if (Math.hypot(dx, dy) < AXIS_LOCK_PX) return;
        axis = Math.abs(dx) >= Math.abs(dy) ? "pan" : "volume";
      }
      const pans = next.shiftKey || axis === "pan" || props.volumeAutomated;
      const levels = next.shiftKey || axis === "volume" || props.panAutomated;
      if (pans && !props.panAutomated) props.onChangePan(clamp(startPan + dx * 2 / panTravel, -1, 1));
      if (levels && !props.volumeAutomated) props.onChangeVolume(clamp(startVolume - dy * 1.5 / volumeTravel, 0, 1.5));
    };
    const end = (next: PointerEvent) => { if (next.pointerId === pointerId) stopDrag?.(); };
    stopDrag = () => {
      ownerWindow.removeEventListener("pointermove", move, true);
      ownerWindow.removeEventListener("pointerup", end, true);
      ownerWindow.removeEventListener("pointercancel", end, true);
      ownerWindow.removeEventListener("blur", stopDrag!);
      try { if (padRef?.hasPointerCapture?.(pointerId)) padRef.releasePointerCapture?.(pointerId); } catch { /* detached pad */ }
      stopDrag = undefined;
    };
    ownerWindow.addEventListener("pointermove", move, true);
    ownerWindow.addEventListener("pointerup", end, true);
    ownerWindow.addEventListener("pointercancel", end, true);
    ownerWindow.addEventListener("blur", stopDrag);
  }

  function reset(event: MouseEvent) {
    event.preventDefault();
    event.stopPropagation();
    if (!props.panAutomated || !props.volumeAutomated) props.onBeginEdit?.();
    if (!props.panAutomated) props.onChangePan(0);
    if (!props.volumeAutomated) props.onChangeVolume(1);
  }

  onCleanup(() => stopDrag?.());

  /** Right-click: reset, type, or open the curve of the volume and the pan. */
  function openMenu(event: MouseEvent) {
    const change = (apply: (value: number) => void) => (value: number) => { props.onBeginEdit?.(); apply(value); };
    openContextMenu(event, [
      ...mixControlMenu({ kind: "volume", owner: props.trackName, value: props.volume, max: 1.5, automated: props.volumeAutomated,
        named: true, onChange: change(props.onChangeVolume), onAutomate: props.onAutomate ? () => props.onAutomate!("volume") : undefined }),
      menuSeparator,
      ...mixControlMenu({ kind: "pan", owner: props.trackName, value: props.pan, automated: props.panAutomated,
        named: true, onChange: change(props.onChangePan), onAutomate: props.onAutomate ? () => props.onAutomate!("pan") : undefined }),
    ]);
  }

  /** A readout that shows the value, or says that a curve sets it. A click
   *  shows or hides the curve on the track. */
  function Readout(p: { parameter: "volume" | "pan"; automated: boolean; text: string; curveText?: string | null }) {
    const open = () => props.automationView === p.parameter;
    return (
      <button class="flex h-3 cursor-pointer items-center justify-end gap-0.5 truncate text-right hover:text-(--color-text)"
        classList={{ "text-(--color-accent)": p.automated }}
        aria-label={`Draw ${p.parameter} automation for ${props.trackName}`} aria-pressed={open()}
        title={p.automated
          ? `A curve sets the ${p.parameter}${p.curveText ? `, ${p.curveText}` : ""}. Click to ${open() ? "hide" : "show"} it.`
          : `${open() ? "Hide" : "Show"} the ${p.parameter} curve · ${p.text}`}
        onClick={(event) => { event.stopPropagation(); props.onAutomate?.(p.parameter); }}>
        <UiIcon name="automation" size={9} class={p.automated || open() ? "" : "opacity-50"} />
        <Show when={p.automated} fallback={<span class="truncate underline decoration-dotted underline-offset-2">{p.text}</span>}>
          <span class="truncate">curve</span>
        </Show>
      </button>
    );
  }

  return (
    <div class="flex h-6 min-w-0 flex-1 items-center gap-1" role="group" aria-label={`Mix position for ${props.trackName}`}
      onContextMenu={openMenu}>
      <div ref={(element) => { padRef = element; }}
        class="group/mix relative h-5 min-w-12 flex-1 touch-none select-none overflow-hidden rounded-md border border-(--color-border) bg-(--color-bg)/40 cursor-grab active:cursor-grabbing focus-within:border-(--color-accent)/60"
        classList={{ "opacity-40 cursor-default": props.volumeAutomated && props.panAutomated }}
        title={props.volumeAutomated && props.panAutomated ? "Volume and pan are automated" : `${formatGainDb(props.volume)} · ${panText()} · drag sideways to pan, up or down for level · Shift-drag for both · double-click to reset`}
        onPointerDown={beginDrag} onDblClick={reset} onClick={(event) => event.stopPropagation()}>
        <span class="pointer-events-none absolute bottom-0 top-0 left-1/2 w-px bg-(--color-border)" />
        <span class="pointer-events-none absolute left-0 right-0 top-1/3 h-px bg-(--color-border)" />
        <span class="pointer-events-none absolute h-2 w-2 -translate-x-1/2 -translate-y-1/2 rounded-full border border-(--color-text-dim) bg-(--color-surface) shadow-sm transition-[left,top] duration-75"
          classList={{ "border-(--color-accent)": !props.volumeAutomated || !props.panAutomated }}
          style={{ left: `${dotLeft()}%`, top: `${dotTop()}%` }} />
        <input class="sr-only" type="range" min="0" max="1.5" step="0.01" value={props.volume}
          disabled={props.volumeAutomated} aria-label={`${props.trackName} volume`} aria-valuetext={formatGainDb(props.volume)}
          onInput={(event) => { props.onBeginEdit?.(); props.onChangeVolume(Number(event.currentTarget.value)); }} onKeyDown={keepSliderKeys} />
        <input class="sr-only" type="range" min="-1" max="1" step="0.01" value={props.pan}
          disabled={props.panAutomated} aria-label={`${props.trackName} pan`} aria-valuetext={panText()}
          onInput={(event) => { props.onBeginEdit?.(); props.onChangePan(Number(event.currentTarget.value)); }} onKeyDown={keepSliderKeys} />
      </div>
      <span class="flex w-16 shrink-0 flex-col items-stretch font-mono text-[10px] leading-3 tabular text-(--color-text-muted)">
        <Readout parameter="volume" automated={props.volumeAutomated} text={formatGainDb(props.volume)} curveText={props.volumeCurveText} />
        <Readout parameter="pan" automated={props.panAutomated} text={panText()} curveText={props.panCurveText} />
      </span>
    </div>
  );
}
