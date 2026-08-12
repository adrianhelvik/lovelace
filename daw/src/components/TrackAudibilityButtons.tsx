import type { JSX } from "solid-js";

interface Props {
  trackName: string;
  muted: boolean;
  solo: boolean;
  soloDefeat: boolean;
  collapsed: boolean;
  onToggleMute: () => void;
  onToggleSolo: (exclusive?: boolean) => void;
}

export default function TrackAudibilityButtons(props: Props): JSX.Element {
  return (
    <div
      class="flex gap-0.5 shrink-0 px-1"
      classList={{
        "flex-col justify-center": !props.collapsed,
        "items-center": props.collapsed,
      }}
    >
      <button
        class="text-[10px] w-7 h-7 rounded font-semibold border transition-colors"
        classList={{
          "bg-(--color-panel) hover:bg-(--color-panel-hi) text-(--color-text-dim) border-(--color-border)":
            !props.muted,
          "bg-red-700 hover:bg-red-600 text-red-50 border-red-500": props.muted,
        }}
        onClick={(event) => {
          event.stopPropagation();
          props.onToggleMute();
        }}
        title={props.muted ? "unmute" : "mute"}
        aria-label={props.muted ? `unmute track ${props.trackName}` : `mute track ${props.trackName}`}
        aria-pressed={props.muted}
      >
        M
      </button>
      <button
        class="text-[10px] w-7 h-7 rounded font-semibold border transition-colors"
        classList={{
          "bg-(--color-panel) hover:bg-(--color-panel-hi) text-(--color-text-dim) border-(--color-border)":
            !props.solo && !props.soloDefeat,
          "bg-(--color-accent) hover:bg-(--color-accent-bright) text-[#18130a] border-(--color-accent-bright)":
            props.solo,
          "bg-(--color-panel) text-(--color-text-muted) border-dashed border-(--color-text-muted)":
            props.soloDefeat && !props.solo,
        }}
        onClick={(event) => {
          event.stopPropagation();
          props.onToggleSolo(event.altKey);
        }}
        title={
          props.soloDefeat
            ? "solo defeat — track is exempt from the solo system (always audible)"
            : props.solo
              ? "unsolo (Alt-click = solo only this)"
              : "solo (Alt-click = solo only this)"
        }
        aria-label={
          props.soloDefeat
            ? `track ${props.trackName} solo defeat`
            : props.solo
              ? `unsolo track ${props.trackName}`
              : `solo track ${props.trackName}`
        }
        aria-pressed={props.solo}
      >
        {props.soloDefeat ? "S✕" : "S"}
      </button>
    </div>
  );
}
