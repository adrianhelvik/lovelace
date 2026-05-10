import { For, type JSX } from "solid-js";

const PITCH_CLASSES = [
  "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
] as const;

export function midiToName(midi: number): string {
  const octave = Math.floor(midi / 12) - 1;
  const pc = ((midi % 12) + 12) % 12;
  return `${PITCH_CLASSES[pc]}${octave}`;
}

export function isBlackKey(midi: number): boolean {
  const pc = ((midi % 12) + 12) % 12;
  return [1, 3, 6, 8, 10].includes(pc);
}

interface Props {
  minPitch: number;
  maxPitch: number;
  rowHeight: number;
  width: number;
  highlightedPitch?: number | null;
}

export default function PianoKeys(props: Props): JSX.Element {
  const pitches = () => {
    const arr: number[] = [];
    for (let p = props.maxPitch; p >= props.minPitch; p--) arr.push(p);
    return arr;
  };

  return (
    <div
      class="shrink-0 sticky left-0 z-10 bg-(--color-surface) border-r border-(--color-border-strong)"
      style={{ width: `${props.width}px` }}
    >
      <For each={pitches()}>
        {(p) => {
          const black = isBlackKey(p);
          const isC = p % 12 === 0;
          const highlighted = props.highlightedPitch === p;
          return (
            <div
              class="flex items-center justify-end px-2 border-b border-(--color-border) text-[10px] font-mono select-none"
              classList={{
                "bg-(--color-bg)": !black,
                "bg-(--color-panel)": black,
                "text-(--color-text-dim)": !black && !highlighted,
                "text-(--color-text-muted)": black && !highlighted,
                "text-(--color-accent)": highlighted,
                "border-b-(--color-border-strong)": isC,
              }}
              style={{ height: `${props.rowHeight}px` }}
            >
              <span classList={{ "font-semibold": isC }}>{midiToName(p)}</span>
            </div>
          );
        }}
      </For>
    </div>
  );
}
