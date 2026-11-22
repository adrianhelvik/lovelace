import { For, Index, Show, type JSX } from "solid-js";

import type { Note } from "../types";
import { stepsOf } from "../stepRow";
import { midiToName } from "./PianoKeys";
import Playhead from "./Playhead";

const LABEL_WIDTH = 96;
const RULER_HEIGHT = 28;
const ROW_HEIGHT = 56;

interface Props {
  /** The drum's name, like "Synth Kick". */
  name: string;
  /** The row the drum's hits are written on. */
  pitch: number;
  notes: readonly Note[];
  totalBeats: number;
  beatsPerBar: number;
  gridDenom: number;
  pixelsPerBeat: number;
  color: string;
  playheadBeats: number;
  isPlaying: boolean;
  onToggle: (stepIndex: number) => void;
  onShowKeys: () => void;
}

/** One drum sound as a row of grid steps. A click on a step adds or removes a
 *  hit. */
export default function DrumStepRow(props: Props): JSX.Element {
  const steps = () => stepsOf(props.notes, props.pitch, props.totalBeats, props.gridDenom);
  const stepWidth = () => props.pixelsPerBeat / Math.max(1, props.gridDenom);
  const width = () => props.totalBeats * props.pixelsPerBeat;
  const bars = () => Array.from({ length: Math.ceil(props.totalBeats / props.beatsPerBar) }, (_, i) => i);
  const isBeat = (startBeats: number) => Math.abs(startBeats - Math.round(startBeats)) < 1e-6;
  const isBar = (startBeats: number) => isBeat(startBeats) && Math.round(startBeats) % props.beatsPerBar === 0;
  const lit = (startBeats: number) =>
    props.isPlaying && props.playheadBeats >= startBeats && props.playheadBeats < startBeats + stepWidth() / props.pixelsPerBeat;

  return (
    <div class="flex-1 min-h-0 flex overflow-hidden">
      <div class="flex flex-col shrink-0 border-r border-(--color-border)" style={{ width: `${LABEL_WIDTH}px` }}>
        <div class="shrink-0 border-b border-(--color-border) bg-(--color-surface)" style={{ height: `${RULER_HEIGHT}px` }} />
        <div class="flex flex-col justify-center gap-0.5 px-1.5" style={{ height: `${ROW_HEIGHT}px` }}>
          <span class="truncate text-[11px] font-medium text-(--color-text)" title={props.name}>{props.name}</span>
          <span class="font-mono text-[10px] text-(--color-text-muted)">{midiToName(props.pitch)}</span>
        </div>
        <button
          type="button"
          class="mx-1.5 mt-1 rounded border border-(--color-border) px-1 py-0.5 text-[10px] text-(--color-text-muted) hover:bg-(--color-hover) hover:text-(--color-text)"
          title="Show the piano keys, to write this sound on other rows"
          onClick={() => props.onShowKeys()}
        >
          Show keys
        </button>
      </div>
      <div class="flex-1 overflow-auto relative">
        <div class="sticky top-0 z-10 relative border-b border-(--color-border) bg-(--color-surface)" style={{ height: `${RULER_HEIGHT}px`, width: `${width()}px` }}>
          <For each={bars()}>
            {(bar) => (
              <span
                class="absolute top-1.5 px-1 text-[10px] leading-none text-(--color-text-muted) tabular border-l border-(--color-border-strong)"
                style={{ left: `${bar * props.beatsPerBar * props.pixelsPerBeat}px` }}
              >
                {bar + 1}
              </span>
            )}
          </For>
        </div>
        <div
          role="group"
          aria-label={`${props.name} steps`}
          class="relative flex"
          style={{ width: `${width()}px`, height: `${ROW_HEIGHT}px` }}
        >
          <Index each={steps()}>
            {(step) => (
              <button
                type="button"
                aria-label={`Step ${step().index + 1}`}
                aria-pressed={step().on}
                title={step().on ? "Click to remove the hit" : "Click to add a hit"}
                class="h-full shrink-0 p-[2px]"
                classList={{
                  "border-l border-(--color-border-strong)": isBar(step().startBeats),
                  "border-l border-(--color-border)": !isBar(step().startBeats) && isBeat(step().startBeats),
                  "border-l border-(--color-border)/30": !isBeat(step().startBeats),
                }}
                style={{ width: `${stepWidth()}px` }}
                onClick={() => props.onToggle(step().index)}
              >
                <span
                  class="block h-full w-full rounded-sm transition-colors"
                  classList={{
                    "bg-(--color-surface) hover:bg-(--color-hover)": !step().on,
                    "brightness-150": step().on && lit(step().startBeats),
                  }}
                  style={step().on ? { "background-color": props.color } : undefined}
                />
              </button>
            )}
          </Index>
          <Show when={props.playheadBeats >= -1e-6 && props.playheadBeats <= props.totalBeats + 1e-6}>
            <Playhead
              positionBeats={Math.max(0, Math.min(props.totalBeats, props.playheadBeats))}
              pixelsPerBeat={props.pixelsPerBeat}
              smooth={props.isPlaying}
              head={false}
            />
          </Show>
        </div>
        <p class="px-2 pt-2 text-[11px] text-(--color-text-muted)">Click a step to add or remove a hit.</p>
      </div>
    </div>
  );
}
