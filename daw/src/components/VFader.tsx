import type { JSX } from "solid-js";
import { openContextMenu } from "../contextMenu";
import { mixControlMenu } from "../mixControlMenu";
import { formatGainDb, gainToDb } from "../units";

/** The top of a mixer fader as linear gain, about +3.5 dB. The track-header
 *  sliders and the master slider use the same top. */
export const VOL_MAX = 1.5;

/** Fader keyboard steps in dB. One decibel is about the smallest level change
 *  a listener notices in a mix. Shift gives a fine step for matching two levels.
 *  Page Up and Page Down move 6 dB, which halves or doubles the amplitude. */
const FADER_STEP_DB = 1;
const FADER_FINE_STEP_DB = 0.1;
const FADER_PAGE_STEP_DB = 6;
/** The quietest level the step keys reach. One more step down is silence. */
const FADER_FLOOR_DB = -60;

/** `gain` moved by `steps` steps of `stepDb`, snapped to that step's grid so
 *  repeated presses land on round values such as 0 dB. */
function stepGain(gain: number, steps: number, stepDb: number, max: number): number {
  const db = gainToDb(gain);
  if (db < FADER_FLOOR_DB) return steps > 0 ? 10 ** (FADER_FLOOR_DB / 20) : 0;
  const grid = db / stepDb;
  const index = steps > 0 ? Math.floor(grid + 1e-6) + steps : Math.ceil(grid - 1e-6) + steps;
  const next = index * stepDb;
  if (next < FADER_FLOOR_DB) return 0;
  return Math.min(max, 10 ** (next / 20));
}

/** A vertical fader: a thin track with a draggable thumb and a unity tick.
 *  Custom-drawn (rather than `<input type=range>`) so it renders identically
 *  in WebView and the dev browser, and so the unity mark is easy.
 *  Double-click resets it to unity. Right-click opens a menu to reset it,
 *  type a value, or open its curve. While a curve sets the volume, a click
 *  opens the curve instead of moving the thumb. */
export default function VFader(props: {
  value: number;
  max: number;
  unity: number;
  color: string;
  /** Accessible name, such as "Bass volume". */
  label: string;
  /** Whose volume it is, as the user knows it: "Bass", "Master". */
  owner?: string;
  /** True when a curve sets the volume while the song plays. */
  automated?: boolean;
  /** Show the volume curve, or start one. */
  onAutomate?: () => void;
  onChange: (v: number) => void;
}): JSX.Element {
  let ref: HTMLDivElement | undefined;
  let dragging = false;
  const frac = () => Math.max(0, Math.min(1, props.value / props.max));
  /** The new gain for a key, or null when the fader does not use that key. */
  const gainForKey = (e: KeyboardEvent): number | null => {
    if (e.metaKey || e.ctrlKey || e.altKey) return null;
    const step = e.shiftKey ? FADER_FINE_STEP_DB : FADER_STEP_DB;
    switch (e.key) {
      case "ArrowUp":
      case "ArrowRight":
        return stepGain(props.value, 1, step, props.max);
      case "ArrowDown":
      case "ArrowLeft":
        return stepGain(props.value, -1, step, props.max);
      case "PageUp":
        return stepGain(props.value, 1, FADER_PAGE_STEP_DB, props.max);
      case "PageDown":
        return stepGain(props.value, -1, FADER_PAGE_STEP_DB, props.max);
      case "Home":
        return 0;
      case "End":
        return props.max;
      default:
        return null;
    }
  };
  const setFromY = (clientY: number) => {
    if (!ref) return;
    const r = ref.getBoundingClientRect();
    const f = Math.max(0, Math.min(1, 1 - (clientY - r.top) / r.height));
    props.onChange(f * props.max);
  };
  return (
    <div
      ref={ref}
      class="relative w-1.5 h-full rounded-full bg-(--color-bg) border border-(--color-border) cursor-pointer mx-auto focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-(--color-accent)"
      role="slider"
      tabIndex={0}
      aria-label={props.label}
      aria-orientation="vertical"
      aria-valuemin={0}
      aria-valuemax={props.max}
      aria-valuenow={props.value}
      aria-valuetext={formatGainDb(props.value)}
      onKeyDown={(e) => {
        const next = gainForKey(e);
        if (next == null) return;
        e.preventDefault();
        e.stopPropagation();
        props.onChange(next);
      }}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.preventDefault();
        (e.currentTarget as HTMLElement).focus();
        if (props.automated && props.onAutomate) {
          props.onAutomate();
          return;
        }
        dragging = true;
        (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
        setFromY(e.clientY);
      }}
      onPointerMove={(e) => {
        if (dragging) setFromY(e.clientY);
      }}
      onPointerUp={() => {
        dragging = false;
      }}
      onPointerCancel={() => {
        dragging = false;
      }}
      onDblClick={() => { if (!props.automated) props.onChange(props.unity); }}
      onContextMenu={(e) => openContextMenu(e, mixControlMenu({
        kind: "volume",
        owner: props.owner ?? props.label.replace(/ (volume|level)$/, ""),
        value: props.value,
        max: props.max,
        automated: props.automated,
        onChange: props.onChange,
        onAutomate: props.onAutomate,
      }))}
      title={props.automated
        ? `A curve sets this volume.${props.onAutomate ? " Click to show it." : ""}`
        : `${formatGainDb(props.value)}. Double-click for 0 dB. Right-click for more.`}
    >
      <div
        class="absolute left-0 right-0 bottom-0 rounded-full pointer-events-none"
        style={{ height: `${frac() * 100}%`, "background-color": props.color }}
      />
      <div
        class="absolute left-1/2 w-3.5 h-px bg-(--color-text-muted)/60 -translate-x-1/2 pointer-events-none"
        style={{ bottom: `${(props.unity / props.max) * 100}%` }}
      />
      <div
        class="absolute left-1/2 w-5 h-3 rounded-sm bg-(--color-text) shadow-[0_1px_2px_rgba(0,0,0,0.5)] -translate-x-1/2 pointer-events-none"
        style={{ bottom: `calc(${frac() * 100}% - 6px)` }}
      />
    </div>
  );
}
