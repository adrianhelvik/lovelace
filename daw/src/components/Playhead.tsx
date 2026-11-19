import { Show, type JSX } from "solid-js";

interface Props {
  positionBeats: number;
  pixelsPerBeat: number;
  /** Animate between position updates for smoothness at 30Hz. */
  smooth?: boolean;
  /** Draw the square head at the top. Default true. */
  head?: boolean;
}

export default function Playhead(props: Props): JSX.Element {
  return (
    <div
      class="absolute top-0 bottom-0 pointer-events-none"
      style={{
        transform: `translateX(${props.positionBeats * props.pixelsPerBeat}px)`,
        transition: props.smooth ? "transform 33ms linear" : "none",
        "will-change": "transform",
      }}
    >
      <div data-playhead-line class="w-px h-full bg-(--color-play) shadow-[0_0_8px_rgba(74,222,128,0.5)]" />
      <Show when={props.head ?? true}>
        <div data-playhead-head class="absolute -top-1 -left-1.5 w-3 h-3 rounded-sm bg-(--color-play) shadow-[0_0_8px_rgba(74,222,128,0.6)]" />
      </Show>
    </div>
  );
}
