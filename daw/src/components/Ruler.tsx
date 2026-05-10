import { For, Show, createSignal, type JSX } from "solid-js";

interface Props {
  totalBars: number;
  beatsPerBar: number;
  pixelsPerBeat: number;
  /** `[startBeat, endBeat]` of the loop region, or `null` if none is set. */
  loopRegion: [number, number] | null;
  loopEnabled: boolean;
  onSeekBeat: (beat: number) => void;
  /** Drag on the ruler set a new loop region (snapped to whole bars). */
  onSetLoop: (startBeat: number, endBeat: number) => void;
}

const DRAG_THRESHOLD_PX = 3;

export default function Ruler(props: Props): JSX.Element {
  const totalBeats = () => props.totalBars * props.beatsPerBar;
  const width = () => totalBeats() * props.pixelsPerBeat;
  const bars = () => Array.from({ length: props.totalBars + 1 }, (_, i) => i);

  // [startBeat, endBeat] preview while dragging out a loop region.
  const [preview, setPreview] = createSignal<[number, number] | null>(null);

  function onMouseDown(e: MouseEvent) {
    if (e.button !== 0) return;
    const el = e.currentTarget as HTMLDivElement;
    const rect = el.getBoundingClientRect();
    const downX = e.clientX - rect.left;
    const downBeat = Math.max(0, downX / props.pixelsPerBeat);
    const bpb = props.beatsPerBar;
    let dragged = false;

    const beatAt = (clientX: number) =>
      Math.max(0, (clientX - rect.left) / props.pixelsPerBeat);

    const snapRegion = (b: number): [number, number] => {
      const aBar = Math.min(Math.floor(downBeat / bpb), Math.floor(b / bpb));
      const bBar = Math.max(Math.ceil(downBeat / bpb), Math.ceil(b / bpb));
      return [aBar * bpb, bBar * bpb];
    };

    const onMove = (ev: MouseEvent) => {
      if (!dragged && Math.abs(ev.clientX - rect.left - downX) > DRAG_THRESHOLD_PX) {
        dragged = true;
      }
      if (dragged) setPreview(snapRegion(beatAt(ev.clientX)));
    };

    const onUp = (ev: MouseEvent) => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
      setPreview(null);
      if (dragged) {
        const [a, b] = snapRegion(beatAt(ev.clientX));
        if (b > a) props.onSetLoop(a, b);
      } else {
        props.onSeekBeat(downBeat);
      }
    };

    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  }

  const region = () => preview() ?? props.loopRegion;
  const regionActive = () => (preview() != null ? true : props.loopEnabled);

  return (
    <div
      class="relative h-8 bg-(--color-bg) border-b border-(--color-border) shrink-0 select-none cursor-text"
      style={{ width: `${width()}px`, "min-width": "100%" }}
      onMouseDown={onMouseDown}
      title="click to seek · drag to set loop region"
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

      <Show when={region()}>
        {(r) => (
          <div
            class="absolute bottom-0 h-2.5 pointer-events-none border-x-2"
            classList={{
              "bg-(--color-accent)/40 border-(--color-accent)": regionActive(),
              "bg-(--color-text-dim)/20 border-(--color-text-dim)": !regionActive(),
            }}
            style={{
              left: `${r()[0] * props.pixelsPerBeat}px`,
              width: `${(r()[1] - r()[0]) * props.pixelsPerBeat}px`,
            }}
          />
        )}
      </Show>
    </div>
  );
}
