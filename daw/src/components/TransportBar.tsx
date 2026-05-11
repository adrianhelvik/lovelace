import { Show, createSignal, type JSX } from "solid-js";
import { formatBBT } from "../transport";
import type { PlayState } from "../types";
import Meter from "./Meter";

const TIME_SIGS: Array<[number, number]> = [
  [2, 4],
  [3, 4],
  [4, 4],
  [5, 4],
  [6, 8],
  [7, 8],
  [9, 8],
  [12, 8],
];

interface Props {
  state: PlayState;
  positionBeats: number;
  totalBeats: number;
  beatsPerBar: number;
  bpm: number;
  timeSignature: [number, number];
  loopEnabled: boolean;
  loopRegion: [number, number] | null;
  metronomeEnabled: boolean;
  masterVolume: number;
  /** Global swing/shuffle amount, 0..1. */
  swing: number;
  /** Master output peak (linear) for the L/R channels. */
  level: { l: number; r: number };
  onPlayPause: () => void;
  onStop: () => void;
  onToggleLoop: () => void;
  onClearLoop: () => void;
  onToggleMetronome: () => void;
  onChangeMasterVolume: (next: number) => void;
  onChangeSwing: (next: number) => void;
  onChangeBpm: (next: number) => void;
  onChangeTimeSignature: (next: [number, number]) => void;
}

export default function TransportBar(props: Props): JSX.Element {
  const isPlaying = () => props.state === "playing";
  const [bpmEditing, setBpmEditing] = createSignal(false);
  const [bpmDraft, setBpmDraft] = createSignal("");
  const [tsOpen, setTsOpen] = createSignal(false);

  function startBpmEdit() {
    setBpmDraft(String(props.bpm));
    setBpmEditing(true);
  }
  function commitBpm() {
    const n = Number(bpmDraft());
    if (Number.isFinite(n) && n >= 20 && n <= 300) props.onChangeBpm(n);
    setBpmEditing(false);
  }
  function cancelBpm() {
    setBpmEditing(false);
  }

  const loopLabel = () => {
    const r = props.loopRegion;
    if (!r) return "Loop";
    const startBar = r[0] / props.beatsPerBar + 1;
    const endBar = r[1] / props.beatsPerBar;
    return startBar === endBar ? `Loop ${startBar}` : `Loop ${startBar}–${endBar}`;
  };

  return (
    <section class="flex items-center gap-3 px-5 py-2 bg-(--color-surface) border-b border-(--color-border) shrink-0">
      <div class="flex items-center gap-1.5">
        <button
          class="transport-button"
          classList={{ "transport-button-active": isPlaying() }}
          onClick={props.onPlayPause}
          title={isPlaying() ? "Pause (Space)" : "Play (Space)"}
        >
          {isPlaying() ? "Pause" : "Play"}
        </button>
        <button
          class="transport-button"
          onClick={props.onStop}
          title="Stop"
        >
          Stop
        </button>
        <div class="flex items-center">
          <button
            class="transport-button"
            classList={{
              "transport-button-active": props.loopEnabled,
              "opacity-50 cursor-default": props.loopRegion == null,
            }}
            onClick={props.onToggleLoop}
            disabled={props.loopRegion == null}
            title={
              props.loopRegion == null
                ? "drag on the ruler to set a loop region"
                : props.loopEnabled
                  ? "Looping on — click to disable (L)"
                  : "Looping off — click to enable (L)"
            }
          >
            {loopLabel()}
          </button>
          <Show when={props.loopRegion != null}>
            <button
              class="px-1.5 py-1 ml-0.5 rounded text-xs text-(--color-text-dim) hover:bg-(--color-panel-hi) hover:text-(--color-text) leading-none"
              onClick={props.onClearLoop}
              title="clear loop region"
            >
              ✕
            </button>
          </Show>
        </div>
        <button
          class="transport-button"
          classList={{ "transport-button-active": props.metronomeEnabled }}
          onClick={props.onToggleMetronome}
          title={
            props.metronomeEnabled
              ? "Metronome on — click to disable"
              : "Metronome off — click to enable"
          }
        >
          Metro
        </button>
      </div>

      <div class="flex items-center gap-2 ml-2">
        <div class="px-3 py-1.5 rounded bg-(--color-bg) border border-(--color-border) tabular text-sm font-mono leading-none">
          <span class="text-(--color-text)">
            {formatBBT(props.positionBeats, props.beatsPerBar)}
          </span>
          <span class="text-(--color-text-muted) mx-1.5">/</span>
          <span class="text-(--color-text-dim)">
            {formatBBT(props.totalBeats, props.beatsPerBar)}
          </span>
        </div>

        <div class="flex items-center gap-1 ml-1">
          <Show
            when={!bpmEditing()}
            fallback={
              <input
                class="w-14 px-1.5 py-0.5 text-xs font-mono tabular bg-(--color-bg) border border-(--color-accent) rounded outline-none text-(--color-text)"
                type="number"
                min="20"
                max="300"
                step="0.5"
                autofocus
                value={bpmDraft()}
                onInput={(e) => setBpmDraft(e.currentTarget.value)}
                onBlur={commitBpm}
                onKeyDown={(e) => {
                  if (e.key === "Enter") commitBpm();
                  if (e.key === "Escape") cancelBpm();
                  e.stopPropagation();
                }}
              />
            }
          >
            <button
              class="px-1.5 py-1 rounded text-xs font-mono tabular text-(--color-text-dim) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
              onClick={startBpmEdit}
              title="click to edit tempo"
            >
              {props.bpm.toFixed(props.bpm % 1 === 0 ? 0 : 1)}{" "}
              <span class="text-[10px]">BPM</span>
            </button>
          </Show>
          <div class="relative">
            <button
              class="px-1.5 py-1 rounded text-xs font-mono tabular text-(--color-text-dim) hover:bg-(--color-panel-hi) hover:text-(--color-text)"
              onClick={() => setTsOpen((o) => !o)}
              title="time signature"
            >
              {props.timeSignature[0]}/{props.timeSignature[1]}
            </button>
            <Show when={tsOpen()}>
              <div
                class="absolute top-full left-0 mt-1 z-50 bg-(--color-surface) border border-(--color-border-strong) rounded shadow-lg py-1 min-w-[5rem]"
                onMouseLeave={() => setTsOpen(false)}
              >
                {TIME_SIGS.map(([n, d]) => (
                  <button
                    class="w-full px-3 py-1 text-left text-xs font-mono hover:bg-(--color-panel-hi)"
                    classList={{
                      "text-(--color-accent) font-semibold":
                        n === props.timeSignature[0] &&
                        d === props.timeSignature[1],
                    }}
                    onClick={() => {
                      props.onChangeTimeSignature([n, d]);
                      setTsOpen(false);
                    }}
                  >
                    {n}/{d}
                  </button>
                ))}
              </div>
            </Show>
          </div>
          <div
            class="flex items-center gap-1.5 ml-1 font-mono text-(--color-text-muted) tabular"
            title={`swing ${Math.round(props.swing * 100)}% — delays off-beat 8ths (double-click to reset)`}
          >
            <span class="text-[10px] uppercase tracking-wider">Swing</span>
            <input
              type="range"
              min="0"
              max="1"
              step="0.01"
              value={props.swing}
              onInput={(e) => props.onChangeSwing(Number(e.currentTarget.value))}
              onDblClick={() => props.onChangeSwing(0)}
              class="w-16 h-1 accent-(--color-accent)"
            />
            <span class="w-7 text-right">{Math.round(props.swing * 100)}%</span>
          </div>
        </div>
      </div>

      <div class="ml-auto flex items-center gap-3 text-xs">
        <Meter l={props.level.l} r={props.level.r} />
        <div
          class="flex items-center gap-1.5 font-mono text-(--color-text-muted) tabular"
          title={`master volume ${props.masterVolume.toFixed(2)} (double-click to reset)`}
        >
          <span class="text-[10px] uppercase tracking-wider">Master</span>
          <input
            type="range"
            min="0"
            max="1.5"
            step="0.01"
            value={props.masterVolume}
            onInput={(e) => props.onChangeMasterVolume(Number(e.currentTarget.value))}
            onDblClick={() => props.onChangeMasterVolume(1.0)}
            class="w-24 h-1 accent-(--color-accent)"
          />
          <span class="w-8 text-right">{props.masterVolume.toFixed(2)}</span>
        </div>
        <span class="w-px h-4 bg-(--color-border)" />
        <Show when={isPlaying()}>
          <span class="inline-block w-1.5 h-1.5 rounded-full bg-(--color-play) animate-pulse" />
        </Show>
        <span class="text-(--color-text-muted) uppercase tracking-wider">
          {props.state}
        </span>
      </div>
    </section>
  );
}
