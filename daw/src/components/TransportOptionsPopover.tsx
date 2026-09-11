import { Show, createSignal, onCleanup, type JSX } from "solid-js";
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
}

const actionButton =
  "min-h-8 px-2.5 py-1 rounded border border-(--color-border) bg-(--color-panel) text-[11px] font-mono text-(--color-text-dim) hover:bg-(--color-panel-hi) hover:text-(--color-text) hover:border-(--color-border-strong) disabled:opacity-40 disabled:cursor-default transition-colors";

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

  function dismissOnEscape(event: KeyboardEvent) {
    if (event.key === "Escape") setOpen(false);
  }

  window.addEventListener("pointerdown", dismissOnOutsideClick, true);
  window.addEventListener("keydown", dismissOnEscape, true);
  onCleanup(() => {
    window.removeEventListener("pointerdown", dismissOnOutsideClick, true);
    window.removeEventListener("keydown", dismissOnEscape, true);
  });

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
    if (tapTimes.length > 0 && now - tapTimes[tapTimes.length - 1]! > 2000) tapTimes = [];
    tapTimes.push(now);
    if (tapTimes.length > 5) tapTimes.shift();
    if (tapTimes.length < 2) return;

    let totalInterval = 0;
    for (let index = 1; index < tapTimes.length; index += 1) {
      totalInterval += tapTimes[index]! - tapTimes[index - 1]!;
    }
    const next = Math.round(60000 / (totalInterval / (tapTimes.length - 1)));
    if (next >= 20 && next <= 300) props.onChangeBpm(next);
  }

  const hasExceptionalState = () => props.automationWrite || !props.followPlayhead;

  return (
    <div class="relative" ref={popoverRef}>
      <button
        class={props.compact
          ? "relative grid h-7 w-7 place-items-center rounded-md text-(--color-text-muted) transition-colors hover:bg-(--color-panel)/70 hover:text-(--color-text) focus-visible:outline focus-visible:outline-2 focus-visible:outline-(--color-accent)"
          : "transport-button gap-1.5"}
        classList={{
          "transport-button-active": open(),
          "border-(--color-record) text-(--color-record)": props.automationWrite && !open(),
        }}
        onClick={() => setOpen((current) => !current)}
        aria-label="transport options"
        aria-expanded={open()}
        title="loop, timing, playback, and automation options"
      >
        <Show when={hasExceptionalState() && !props.compact}>
          <span
            class="w-1.5 h-1.5 rounded-full"
            classList={{
              "bg-(--color-record) animate-pulse": props.automationWrite && props.state === "playing",
              "bg-(--color-record)": props.automationWrite && props.state !== "playing",
              "bg-(--color-accent-bright)": !props.automationWrite,
            }}
          />
        </Show>
        <Show when={props.compact} fallback={<><span>Options</span><span aria-hidden="true" class="text-[9px] text-(--color-text-muted)">▾</span></>}>
          <UiIcon name="settings" size={16} />
          <Show when={hasExceptionalState()}><span class="absolute right-0.5 top-0.5 h-1.5 w-1.5 rounded-full bg-(--color-record)" aria-hidden="true" /></Show>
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
                  <span class="font-mono tabular text-[10px] text-(--color-text-muted)">
                    {(region()[1] - region()[0]).toFixed(2).replace(/\.00$/, "")} beats
                  </span>
                )}
              </Show>
            </div>
            <div class="mt-1.5 grid grid-cols-4 gap-1.5">
              <button class={actionButton} onClick={setCurrentBarLoop}>This bar</button>
              <button class={actionButton} onClick={setSongLoop} disabled={props.totalBeats <= 0}>Whole song</button>
              <button class={actionButton} onClick={() => nudgeLoop(-1)} disabled={!props.loopRegion}>← bar</button>
              <button class={actionButton} onClick={() => nudgeLoop(1)} disabled={!props.loopRegion}>bar →</button>
              <button class={actionButton} onClick={() => resizeLoop(0.5)} disabled={!props.loopRegion}>Half</button>
              <button class={actionButton} onClick={() => resizeLoop(2)} disabled={!props.loopRegion}>Double</button>
              <button class={actionButton} onClick={snapLoop} disabled={!props.loopRegion}>Snap</button>
              <button class={actionButton} onClick={props.onClearLoop} disabled={!props.loopRegion}>Clear</button>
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
                class={`${actionButton} justify-between flex items-center`}
                classList={{ "border-(--color-accent) text-(--color-accent-bright)": props.followPlayhead }}
                onClick={props.onToggleFollowPlayhead}
                aria-pressed={props.followPlayhead}
              >
                Follow playhead <span>{props.followPlayhead ? "On" : "Off"}</span>
              </button>
              <button
                class={`${actionButton} justify-between flex items-center`}
                classList={{ "border-(--color-record) text-(--color-record)": props.automationWrite }}
                onClick={props.onToggleAutomationWrite}
                aria-pressed={props.automationWrite}
              >
                Write automation <span>{props.automationWrite ? "Armed" : "Off"}</span>
              </button>
            </div>
          </section>
        </div>
      </Show>
    </div>
  );
}
