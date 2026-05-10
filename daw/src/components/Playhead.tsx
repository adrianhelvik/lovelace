import type { JSX } from "solid-js";

interface Props {
  positionBeats: number;
  pixelsPerBeat: number;
  /** Animate between position updates for smoothness at 30Hz. */
  smooth?: boolean;
}

export default function Playhead(props: Props): JSX.Element {
  return (
    <div
      class="absolute top-0 bottom-0 pointer-events-none z-20"
      style={{
        transform: `translateX(${props.positionBeats * props.pixelsPerBeat}px)`,
        transition: props.smooth ? "transform 33ms linear" : "none",
        "will-change": "transform",
      }}
    >
      <div class="w-px h-full bg-(--color-play) shadow-[0_0_8px_rgba(74,222,128,0.5)]" />
      <div class="absolute -top-1 -left-1.5 w-3 h-3 rounded-sm bg-(--color-play) shadow-[0_0_8px_rgba(74,222,128,0.6)]" />
    </div>
  );
}
