import type { JSX } from "solid-js";
import { panAfterDrag, panAfterKey, panLabel } from "../panDrag";

interface PanSliderProps {
  value: number;
  label: string;
  /** Dims the slider while an automation curve sets the pan. */
  automated?: boolean;
  /** Colours the knob red while automation is being written. */
  writing?: boolean;
  onChange: (pan: number) => void;
}

/** A pan slider for a narrow mixer strip. A drag moves the pan from where it
 *  was, by the distance dragged, so the narrow width does not make it jump.
 *  Shift makes it finer. Double-click or right-click centres it. */
export default function PanSlider(props: PanSliderProps): JSX.Element {
  function start(event: PointerEvent) {
    if (event.button !== 0) return;
    event.preventDefault();
    (event.currentTarget as HTMLElement).focus();
    const owner = (event.currentTarget as HTMLElement).ownerDocument.defaultView!;
    const startX = event.clientX;
    const startPan = props.value;
    const move = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      const pan = panAfterDrag(startPan, next.clientX - startX, next.shiftKey);
      if (pan !== props.value) props.onChange(pan);
    };
    const end = (next: PointerEvent) => {
      if (next.pointerId !== event.pointerId) return;
      move(next);
      owner.removeEventListener("pointermove", move);
      owner.removeEventListener("pointerup", end);
      owner.removeEventListener("pointercancel", end);
    };
    owner.addEventListener("pointermove", move);
    owner.addEventListener("pointerup", end);
    owner.addEventListener("pointercancel", end);
  }
  const knob = () => `${(props.value + 1) * 50}%`;
  return (
    <div
      role="slider"
      tabIndex={0}
      aria-label={props.label}
      aria-valuemin={-1}
      aria-valuemax={1}
      aria-valuenow={props.value}
      aria-valuetext={panLabel(props.value)}
      title={props.automated ? "Automated. Edit the curve on the lane." : "Drag sideways. Shift for fine steps. Double-click to centre."}
      class="relative h-3 w-full cursor-ew-resize touch-none rounded focus-visible:outline focus-visible:outline-2 focus-visible:outline-(--color-accent)"
      classList={{ "opacity-40": props.automated }}
      onPointerDown={start}
      onDblClick={() => props.onChange(0)}
      onContextMenu={(event) => { event.preventDefault(); props.onChange(0); }}
      onKeyDown={(event) => {
        const pan = panAfterKey(props.value, event.key);
        if (pan == null) return;
        event.preventDefault();
        props.onChange(pan);
      }}
    >
      <span class="absolute inset-x-0 top-1/2 h-px -translate-y-1/2 bg-(--color-border-strong)" />
      <span class="absolute top-1/2 h-2 w-px -translate-y-1/2 bg-(--color-text-muted)" style={{ left: "50%" }} />
      <span class="absolute top-1/2 h-1 -translate-y-1/2" classList={{ "bg-(--color-record)": props.writing, "bg-(--color-accent)": !props.writing }}
        style={{ left: props.value < 0 ? knob() : "50%", right: props.value > 0 ? `${100 - (props.value + 1) * 50}%` : "50%" }} />
      <span class="absolute top-1/2 h-2.5 w-1.5 -translate-x-1/2 -translate-y-1/2 rounded-sm" classList={{ "bg-(--color-record)": props.writing, "bg-(--color-text)": !props.writing }} style={{ left: knob() }} />
    </div>
  );
}
