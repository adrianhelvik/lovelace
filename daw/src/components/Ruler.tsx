import { For, type JSX } from "solid-js";

interface Props {
  totalBars: number;
  beatsPerBar: number;
  pixelsPerBeat: number;
  onSeekBeat: (beat: number) => void;
}

export default function Ruler(props: Props): JSX.Element {
  const totalBeats = () => props.totalBars * props.beatsPerBar;
  const width = () => totalBeats() * props.pixelsPerBeat;
  const bars = () => Array.from({ length: props.totalBars + 1 }, (_, i) => i);

  function onClick(e: MouseEvent) {
    const rect = (e.currentTarget as HTMLDivElement).getBoundingClientRect();
    const x = e.clientX - rect.left;
    const beat = x / props.pixelsPerBeat;
    props.onSeekBeat(Math.max(0, beat));
  }

  return (
    <div
      class="relative h-8 bg-(--color-bg) border-b border-(--color-border) shrink-0 select-none"
      style={{ width: `${width()}px`, "min-width": "100%" }}
      onClick={onClick}
      title="click to seek"
    >
      <For each={bars()}>
        {(bar) => (
          <>
            <div
              class="absolute top-0 bottom-0 w-px bg-(--color-border-strong)"
              style={{ left: `${bar * props.beatsPerBar * props.pixelsPerBeat}px` }}
            />
            <span
              class="absolute top-1.5 text-[10px] text-(--color-text-muted) tabular px-1 leading-none pointer-events-none"
              style={{ left: `${bar * props.beatsPerBar * props.pixelsPerBeat + 4}px` }}
            >
              {bar + 1}
            </span>
          </>
        )}
      </For>
      <For each={Array.from({ length: totalBeats() }, (_, i) => i)}>
        {(beat) => (
          <div
            class="absolute bottom-0 h-1.5 w-px bg-(--color-border)"
            classList={{ hidden: beat % props.beatsPerBar === 0 }}
            style={{ left: `${beat * props.pixelsPerBeat}px` }}
          />
        )}
      </For>
    </div>
  );
}
