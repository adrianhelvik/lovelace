import { Show, createEffect, createSignal, on, onCleanup, type JSX } from "solid-js";
import { loopFromTypedBars, loopLabel } from "../loopBars";
import { closeOnEscape } from "../escapeDismiss";
import type { PlayState } from "../types";
import UiIcon from "./UiIcon";

interface Props {
  compact?: boolean;
  state: PlayState;
  positionBeats: number;
  totalBeats: number;
  beatsPerBar: number;
  bpm: number;
  loopRegion: [number, number] | null;
  metronomeVolume: number;
  followPlayhead: boolean;
  automationWrite: boolean;
  swing: number;
  onSetLoop: (startBeat: number, endBeat: number) => void;
  onClearLoop: () => void;
  onChangeMetronomeVolume: (volume: number) => void;
  onToggleFollowPlayhead: () => void;
  onToggleAutomationWrite: () => void;
  onChangeSwing: (next: number) => void;
  onChangeBpm: (next: number) => void;
  /** Open the Audio settings. Without it the button is left out. */
  onOpenAudioSettings?: () => void;
}

const actionButton =
  "min-h-8 px-2.5 py-1 rounded border border-(--color-border) bg-(--color-panel) text-[11px] font-mono text-(--color-text-dim) hover:bg-(--color-panel-hi) hover:text-(--color-text) hover:border-(--color-border-strong) disabled:opacity-40 disabled:cursor-default transition-colors";
const toggleButton = "toggle min-h-8 px-2.5 py-1 rounded border border-(--color-border) text-[11px] font-mono";

function clampBpm(next: number): number {
  return Math.max(20, Math.min(300, Math.round(next * 10) / 10));
}

export default function TransportOptionsPopover(props: Props): JSX.Element {
  const [open, setOpen] = createSignal(false);
  let popoverRef: HTMLDivElement | undefined;
  let tapTimes: number[] = [];

  function dismissOnOutsideClick(event: PointerEvent) {
    if (!open()) return;
    if (popoverRef && event.target instanceof Node && popoverRef.contains(event.target)) return;
    setOpen(false);
  }

  // eslint-disable-next-line solid/reactivity -- closeOnEscape calls this accessor inside its own createEffect
  closeOnEscape(() => setOpen(false), open);

  window.addEventListener("pointerdown", dismissOnOutsideClick, true);
  onCleanup(() => window.removeEventListener("pointerdown", dismissOnOutsideClick, true));

  /** The loop's first and last bar as the fields show them, counted from 1. */
  const loopBars = () => {
    const region = props.loopRegion;
    if (!region) return { first: "", last: "" };
    const first = Math.floor(region[0] / props.beatsPerBar + 1e-9) + 1;
    return { first: String(first), last: String(Math.max(first, Math.ceil(region[1] / props.beatsPerBar - 1e-9))) };
  };
  const [startText, setStartText] = createSignal(loopBars().first);
  const [endText, setEndText] = createSignal(loopBars().last);
  const [loopError, setLoopError] = createSignal<string | null>(null);
  createEffect(on(() => [props.loopRegion?.[0], props.loopRegion?.[1], props.beatsPerBar], () => {
    setStartText(loopBars().first);
    setEndText(loopBars().last);
  }, { defer: true }));
  function applyTypedLoop() {
    if (startText() === loopBars().first && endText() === loopBars().last) return;
    const typed = loopFromTypedBars(startText(), endText(), props.beatsPerBar);
    if ("error" in typed) { setLoopError(typed.error); return; }
    setLoopError(null);
    props.onSetLoop(typed.loop[0], typed.loop[1]);
  }

  function setCurrentBarLoop() {
    const start = Math.floor(props.positionBeats / props.beatsPerBar) * props.beatsPerBar;
    props.onSetLoop(start, start + props.beatsPerBar);
  }

  function setSongLoop() {
    if (props.totalBeats > 0) props.onSetLoop(0, props.totalBeats);
  }

  function nudgeLoop(direction: -1 | 1) {
    if (!props.loopRegion) return;
    const distance = direction < 0
      ? Math.max(-props.beatsPerBar, -props.loopRegion[0])
      : props.beatsPerBar;
    props.onSetLoop(props.loopRegion[0] + distance, props.loopRegion[1] + distance);
  }

  function resizeLoop(factor: 0.5 | 2) {
    if (!props.loopRegion) return;
    const [start, end] = props.loopRegion;
    const length = Math.max(0.25, (end - start) * factor);
    props.onSetLoop(start, start + length);
  }

  function snapLoop() {
    if (!props.loopRegion) return;
    const start = Math.floor(props.loopRegion[0] / props.beatsPerBar) * props.beatsPerBar;
    const end = Math.max(
      start + props.beatsPerBar,
      Math.ceil(props.loopRegion[1] / props.beatsPerBar) * props.beatsPerBar,
    );
    props.onSetLoop(start, end);
  }

  function tapTempo() {
    const now = performance.now();
    const lastTap = tapTimes[tapTimes.length - 1];
    if (lastTap !== undefined && now - lastTap > 2000) tapTimes = [];
    tapTimes.push(now);
    if (tapTimes.length > 5) tapTimes.shift();
    const [firstTap] = tapTimes;
    const latestTap = tapTimes[tapTimes.length - 1];
    if (tapTimes.length < 2 || firstTap === undefined || latestTap === undefined) return;

    const totalInterval = latestTap - firstTap;
    const next = Math.round(60000 / (totalInterval / (tapTimes.length - 1)));
    if (next >= 20 && next <= 300) props.onChangeBpm(next);
  }

  // Automation write has its own chip in the transport bar, so the dot only
  // marks the playhead not being followed.
  const followOff = () => !props.followPlayhead;

  return (
    <div class="relative" ref={popoverRef}>
      <button
        class={props.compact
          ? "relative grid h-7 w-7 place-items-center rounded-md text-(--color-text-muted) transition-colors hover:bg-(--color-panel)/70 hover:text-(--color-text) focus-visible:outline focus-visible:outline-2 focus-visible:outline-(--color-accent)"
          : "transport-button gap-1.5"}
        classList={{
          "transport-button-active": open(),
        }}
        onClick={() => setOpen((current) => !current)}
        aria-label="transport options"
        aria-expanded={open()}
        title={followOff() ? "Loop, timing, playback and automation options. The playhead is not followed." : "Loop, timing, playback and automation options"}
      >
        <Show when={followOff() && !props.compact}>
          <span class="w-1.5 h-1.5 rounded-full bg-(--color-accent-bright)" aria-hidden="true" />
        </Show>
        <Show when={props.compact} fallback={<><span>Options</span><span aria-hidden="true" class="text-[9px] text-(--color-text-muted)">▾</span></>}>
          <UiIcon name="settings" size={16} />
          <Show when={followOff()}><span class="absolute right-0.5 top-0.5 h-1.5 w-1.5 rounded-full bg-(--color-accent-bright)" aria-hidden="true" /></Show>
        </Show>
      </button>

      <Show when={open()}>
        <div class="absolute left-0 top-full z-50 mt-1 w-[340px] rounded-lg border border-(--color-border-strong) bg-(--color-surface) p-3 text-xs shadow-2xl max-[520px]:fixed max-[520px]:left-2 max-[520px]:right-2 max-[520px]:top-[76px] max-[520px]:mt-1 max-[520px]:w-auto">
          <section aria-labelledby="loop-options-heading">
            <div class="flex items-baseline justify-between gap-3">
              <h2 id="loop-options-heading" class="text-[10px] uppercase tracking-wider text-(--color-text-muted)">
                Loop region
              </h2>
              <Show when={props.loopRegion}>
                {(region) => (
                  <span class="font-mono tabular text-[11px] text-(--color-text-dim)">
                    {loopLabel(region(), props.beatsPerBar)}
                  </span>
                )}
              </Show>
            </div>
            <div class="mt-1.5 flex items-center gap-2 text-[11px] text-(--color-text-dim)">
              <label class="flex items-center gap-1.5">
                From bar
                <input type="text" inputmode="numeric" aria-label="Loop start bar" placeholder="5"
                  class="w-12 rounded border bg-(--color-bg) px-1.5 py-0.5 text-right font-mono tabular text-(--color-text) outline-none focus:border-(--color-accent)"
                  classList={{ "border-(--color-danger)": loopError() != null, "border-(--color-border)": loopError() == null }}
                  value={startText()} onInput={(e) => { setStartText(e.currentTarget.value); setLoopError(null); }}
                  onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); applyTypedLoop(); } }} onChange={applyTypedLoop} />
              </label>
              <label class="flex items-center gap-1.5">
                to bar
                <input type="text" inputmode="numeric" aria-label="Loop end bar" placeholder="8"
                  class="w-12 rounded border bg-(--color-bg) px-1.5 py-0.5 text-right font-mono tabular text-(--color-text) outline-none focus:border-(--color-accent)"
                  classList={{ "border-(--color-danger)": loopError() != null, "border-(--color-border)": loopError() == null }}
                  value={endText()} onInput={(e) => { setEndText(e.currentTarget.value); setLoopError(null); }}
                  onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); applyTypedLoop(); } }} onChange={applyTypedLoop} />
              </label>
            </div>
            <Show when={loopError()}>
              {(message) => <p class="mt-1 text-[11px] text-(--color-danger)" role="alert">{message()}</p>}
            </Show>
            <div class="mt-1.5 grid grid-cols-4 gap-1.5">
              <button class={actionButton} onClick={setCurrentBarLoop}>This bar</button>
              <button class={actionButton} onClick={setSongLoop} disabled={props.totalBeats <= 0}>Whole song</button>
              <button class={actionButton} onClick={() => nudgeLoop(-1)} disabled={!props.loopRegion}>← bar</button>
              <button class={actionButton} onClick={() => nudgeLoop(1)} disabled={!props.loopRegion}>bar →</button>
              <button class={actionButton} onClick={() => resizeLoop(0.5)} disabled={!props.loopRegion}>Half</button>
              <button class={actionButton} onClick={() => resizeLoop(2)} disabled={!props.loopRegion}>Double</button>
              <button class={actionButton} onClick={snapLoop} disabled={!props.loopRegion}>Snap</button>
              <button class={actionButton} onClick={() => props.onClearLoop()} disabled={!props.loopRegion}>Clear</button>
            </div>
          </section>

          <section class="mt-3 border-t border-(--color-border) pt-3" aria-labelledby="timing-options-heading">
            <div class="flex items-center justify-between gap-3">
              <h2 id="timing-options-heading" class="text-[10px] uppercase tracking-wider text-(--color-text-muted)">
                Timing
              </h2>
              <div class="flex items-center gap-1.5">
                <button class={actionButton} onClick={() => props.onChangeBpm(clampBpm(props.bpm - 1))} aria-label="decrease BPM">−1</button>
                <button class={actionButton} onClick={tapTempo}>Tap tempo</button>
                <button class={actionButton} onClick={() => props.onChangeBpm(clampBpm(props.bpm + 1))} aria-label="increase BPM">+1</button>
              </div>
            </div>
            <label class="mt-2 flex items-center gap-2 font-mono text-(--color-text-dim)">
              <span class="w-24">Metronome level</span>
              <input
                aria-label="metronome level"
                type="range"
                min="0"
                max="1"
                step="0.05"
                value={props.metronomeVolume}
                onInput={(event) => props.onChangeMetronomeVolume(Number(event.currentTarget.value))}
                onDblClick={() => props.onChangeMetronomeVolume(0.5)}
                class="min-w-0 flex-1 accent-(--color-accent)"
              />
              <span class="w-9 text-right tabular">{Math.round(props.metronomeVolume * 100)}%</span>
            </label>
            <label class="mt-2 flex items-center gap-2 font-mono text-(--color-text-dim)">
              <span class="w-24">Swing</span>
              <input
                aria-label="swing"
                type="range"
                min="0"
                max="1"
                step="0.01"
                value={props.swing}
                onInput={(event) => props.onChangeSwing(Number(event.currentTarget.value))}
                onDblClick={() => props.onChangeSwing(0)}
                class="min-w-0 flex-1 accent-(--color-accent)"
              />
              <span class="w-9 text-right tabular">{Math.round(props.swing * 100)}%</span>
            </label>
          </section>

          <section class="mt-3 border-t border-(--color-border) pt-3" aria-labelledby="playback-options-heading">
            <h2 id="playback-options-heading" class="text-[10px] uppercase tracking-wider text-(--color-text-muted)">
              Playback and capture
            </h2>
            <div class="mt-1.5 grid grid-cols-2 gap-2">
              <button
                class={`${toggleButton} justify-between flex items-center`}
                onClick={() => props.onToggleFollowPlayhead()}
                aria-pressed={props.followPlayhead}
              >
                Follow playhead <span aria-hidden="true">{props.followPlayhead ? "On" : "Off"}</span>
              </button>
              <button
                class={`${toggleButton} justify-between flex items-center`}
                data-tone="record"
                onClick={() => props.onToggleAutomationWrite()}
                aria-pressed={props.automationWrite}
              >
                Write automation <span aria-hidden="true">{props.automationWrite ? "Armed" : "Off"}</span>
              </button>
              <Show when={props.onOpenAudioSettings}>
                <button
                  class={`${actionButton} col-span-2`}
                  onClick={() => { setOpen(false); props.onOpenAudioSettings?.(); }}
                >
                  Audio settings…
                </button>
              </Show>
            </div>
          </section>
        </div>
      </Show>
    </div>
  );
}
