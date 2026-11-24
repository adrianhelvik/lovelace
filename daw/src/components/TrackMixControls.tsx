import { Show, onCleanup, type JSX } from "solid-js";
import { formatGainDb, formatPan } from "../units";
import { menuSeparator, openContextMenu } from "../contextMenu";
import { mixControlMenu } from "../mixControlMenu";
import { panAfterDrag } from "../panDrag";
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
  /** Opens the list of every value of the track a curve can set. */
  onOpenCurves?: (event: MouseEvent) => void;
  /** A curve sets some value of the track. */
  hasCurves?: boolean;
}

const MAX_VOLUME = 1.5;
const clamp = (value: number, min: number, max: number) => Math.max(min, Math.min(max, value));

/** A slider keeps its own keys from the track's shortcuts. Space and the
 *  keys with Cmd or Ctrl, such as undo, still reach the app. */
function keepSliderKeys(event: KeyboardEvent) {
  if (event.metaKey || event.ctrlKey || event.key === " ") return;
  event.stopPropagation();
}

/** A track's pan knob and volume fader, with their values. A drag moves a
 *  control from where it was. Double-click resets it. While a curve sets a
 *  control, a press opens the curve instead. Right-click resets, types a
 *  value, or opens a curve. */
export default function TrackMixControls(props: Props): JSX.Element {
  let stopDrag: (() => void) | undefined;
  onCleanup(() => stopDrag?.());

  /** Follows a drag from `event` on the whole window, so it keeps going
   *  outside the control. `apply` receives the distance moved. */
  function follow(event: PointerEvent, apply: (dx: number, dy: number, fine: boolean) => void) {
    const element = event.currentTarget as HTMLElement;
    const owner = element.ownerDocument.defaultView;
    if (!owner) return;
    event.preventDefault();
    event.stopPropagation();
    stopDrag?.();
    const { pointerId, clientX: startX, clientY: startY } = event;
    props.onBeginEdit?.();
    try { element.setPointerCapture?.(pointerId); } catch { /* window tracking still follows */ }
    const move = (next: PointerEvent) => {
      if (next.pointerId !== pointerId) return;
      next.preventDefault();
      apply(next.clientX - startX, next.clientY - startY, next.shiftKey);
    };
    const end = (next: PointerEvent) => { if (next.pointerId === pointerId) stopDrag?.(); };
    stopDrag = () => {
      owner.removeEventListener("pointermove", move, true);
      owner.removeEventListener("pointerup", end, true);
      owner.removeEventListener("pointercancel", end, true);
      try { if (element.hasPointerCapture?.(pointerId)) element.releasePointerCapture?.(pointerId); } catch { /* detached */ }
      stopDrag = undefined;
    };
    owner.addEventListener("pointermove", move, true);
    owner.addEventListener("pointerup", end, true);
    owner.addEventListener("pointercancel", end, true);
  }

  /* eslint-disable solid/reactivity -- these run from pointer and menu events: the drag and each menu item read the props as they are when they fire, not when the control was drawn */
  function pressPan(event: PointerEvent) {
    if (event.button !== 0) return;
    if (props.panAutomated) { event.stopPropagation(); props.onAutomate?.("pan"); return; }
    const start = props.pan;
    // Up or right turns the knob right.
    follow(event, (dx, dy, fine) => props.onChangePan(panAfterDrag(start, dx - dy, fine)));
  }

  function pressVolume(event: PointerEvent) {
    if (event.button !== 0) return;
    if (props.volumeAutomated) { event.stopPropagation(); props.onAutomate?.("volume"); return; }
    const start = props.volume;
    const width = Math.max(48, (event.currentTarget as HTMLElement).getBoundingClientRect().width);
    follow(event, (dx, _dy, fine) => props.onChangeVolume(clamp(start + (dx / width) * MAX_VOLUME / (fine ? 5 : 1), 0, MAX_VOLUME)));
  }

  function resetPan(event: MouseEvent) {
    event.stopPropagation();
    if (props.panAutomated) return;
    props.onBeginEdit?.();
    props.onChangePan(0);
  }

  function resetVolume(event: MouseEvent) {
    event.stopPropagation();
    if (props.volumeAutomated) return;
    props.onBeginEdit?.();
    props.onChangeVolume(1);
  }

  /** Right-click: reset, type, or open the curve of the volume and the pan. */
  function openMenu(event: MouseEvent) {
    const change = (apply: (value: number) => void) => (value: number) => { props.onBeginEdit?.(); apply(value); };
    openContextMenu(event, [
      ...mixControlMenu({ kind: "volume", owner: props.trackName, value: props.volume, max: MAX_VOLUME, automated: props.volumeAutomated,
        named: true, onChange: change(props.onChangeVolume), onAutomate: props.onAutomate ? () => props.onAutomate!("volume") : undefined }),
      menuSeparator,
      ...mixControlMenu({ kind: "pan", owner: props.trackName, value: props.pan, automated: props.panAutomated,
        named: true, onChange: change(props.onChangePan), onAutomate: props.onAutomate ? () => props.onAutomate!("pan") : undefined }),
    ]);
  }
  /* eslint-enable solid/reactivity */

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
        <Show when={p.automated || open()}><UiIcon name="automation" size={9} /></Show>
        <Show when={p.automated} fallback={<span class="truncate">{p.text}</span>}>
          <span class="truncate">curve</span>
        </Show>
      </button>
    );
  }

  // The knob's mark turns 135° each way from straight up.
  const panAngle = () => clamp(props.pan, -1, 1) * 135;
  const volumeShare = () => clamp(props.volume / MAX_VOLUME, 0, 1);
  const unityShare = 1 / MAX_VOLUME;

  return (
    <div class="flex h-6 min-w-0 flex-1 items-center gap-1.5" role="group" aria-label={`Volume and pan for ${props.trackName}`}
      onContextMenu={openMenu} onClick={(event) => event.stopPropagation()}>
      <div class="relative grid size-5 shrink-0 cursor-ns-resize touch-none place-items-center rounded-full border border-(--color-border-strong) bg-(--color-bg)"
        classList={{ "opacity-50 cursor-pointer": props.panAutomated }}
        data-control="pan"
        title={props.panAutomated ? "A curve sets the pan. Click to show it." : `Pan ${formatPan(props.pan)} · drag up or down · double-click to centre`}
        onPointerDown={pressPan} onDblClick={resetPan}>
        <span class="pointer-events-none absolute left-1/2 top-[2px] h-[7px] w-[2px] -translate-x-1/2 rounded-full bg-(--color-accent-bright)"
          style={{ transform: `translateX(-50%) rotate(${panAngle()}deg)`, "transform-origin": "50% 8px" }} />
        <input class="sr-only" type="range" min="-1" max="1" step="0.01" value={props.pan}
          disabled={props.panAutomated} aria-label={`${props.trackName} pan`} aria-valuetext={formatPan(props.pan)}
          onInput={(event) => { props.onBeginEdit?.(); props.onChangePan(Number(event.currentTarget.value)); }} onKeyDown={keepSliderKeys} />
      </div>
      <div class="relative h-4 min-w-10 flex-1 cursor-ew-resize touch-none overflow-hidden rounded-sm border border-(--color-border) bg-(--color-bg)"
        classList={{ "opacity-50 cursor-pointer": props.volumeAutomated }}
        data-control="volume"
        title={props.volumeAutomated ? "A curve sets the volume. Click to show it." : `Volume ${formatGainDb(props.volume)} · drag sideways · Shift for fine · double-click for 0 dB`}
        onPointerDown={pressVolume} onDblClick={resetVolume}>
        <span class="pointer-events-none absolute inset-y-0 left-0 bg-(--color-accent)/35" style={{ width: `${volumeShare() * 100}%` }} />
        <span class="pointer-events-none absolute inset-y-0 w-px bg-(--color-text-muted)/60" style={{ left: `${unityShare * 100}%` }} />
        <span class="pointer-events-none absolute inset-y-0 w-[2px] bg-(--color-accent-bright)" style={{ left: `calc(${volumeShare() * 100}% - 1px)` }} />
        <input class="sr-only" type="range" min="0" max={MAX_VOLUME} step="0.01" value={props.volume}
          disabled={props.volumeAutomated} aria-label={`${props.trackName} volume`} aria-valuetext={formatGainDb(props.volume)}
          onInput={(event) => { props.onBeginEdit?.(); props.onChangeVolume(Number(event.currentTarget.value)); }} onKeyDown={keepSliderKeys} />
      </div>
      <span class="flex w-14 shrink-0 flex-col items-stretch font-mono text-[10px] leading-3 tabular text-(--color-text-muted)">
        <Readout parameter="volume" automated={props.volumeAutomated} text={formatGainDb(props.volume)} curveText={props.volumeCurveText} />
        <Readout parameter="pan" automated={props.panAutomated} text={formatPan(props.pan)} curveText={props.panCurveText} />
      </span>
      <Show when={props.onOpenCurves}>
        <button class="grid size-5 shrink-0 place-items-center rounded text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text) aria-pressed:text-(--color-accent-bright)"
          classList={{ "text-(--color-accent)": props.hasCurves }}
          aria-label={`Automation for ${props.trackName}`} aria-pressed={props.automationView != null}
          title="Automation: draw how any knob of this track changes over the song"
          onClick={(event) => { event.stopPropagation(); props.onOpenCurves?.(event); }}>
          <UiIcon name="automation" size={13} />
        </button>
      </Show>
    </div>
  );
}
