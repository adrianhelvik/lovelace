import type { JSX } from "solid-js";
import UiIcon from "./UiIcon";

/** The small button beside a volume or pan control that opens its curve.
 *  It fills with the accent colour while a curve sets the value. */
export default function CurveButton(props: {
  /** What the curve is for, as the user knows it: "Pad volume". */
  subject: string;
  automated: boolean;
  onClick: () => void;
  size?: "small" | "normal";
}): JSX.Element {
  return (
    <button
      class="grid shrink-0 place-items-center rounded transition-colors"
      classList={{
        "h-4 w-4": props.size === "small",
        "h-5 w-5": props.size !== "small",
        "bg-(--color-accent) text-(--color-on-accent)": props.automated,
        "text-(--color-text-muted) hover:bg-(--color-panel-hi) hover:text-(--color-text)": !props.automated,
      }}
      aria-label={props.automated ? `Show ${props.subject} curve` : `Automate ${props.subject}`}
      title={props.automated ? `A curve sets the ${props.subject}. Click to show it.` : `Draw a curve for the ${props.subject}`}
      onClick={(event) => { event.stopPropagation(); props.onClick(); }}
    >
      <UiIcon name="automation" size={props.size === "small" ? 10 : 12} />
    </button>
  );
}
