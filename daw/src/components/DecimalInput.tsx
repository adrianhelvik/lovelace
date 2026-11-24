import { splitProps, type JSX } from "solid-js";
import { formatDecimal, parseDecimal } from "../units";

type Props = Omit<JSX.InputHTMLAttributes<HTMLInputElement>, "type" | "value"> & {
  value: number | string | null | undefined;
};

/** Calls a Solid event prop, which is a function or a `[handler, data]` pair. */
function call(handler: unknown, event: Event) {
  if (typeof handler === "function") (handler as (event: Event) => void)(event);
  else if (Array.isArray(handler)) (handler as [(data: unknown, event: Event) => void, unknown])[0](handler[1], event);
}

/** A number field that always writes decimals with a point.
 *
 *  A native `type="number"` field shows the system locale ("0,3" on a
 *  Norwegian Mac), while every readout in the app shows "0.3". This field is
 *  plain text: a typed comma becomes a point before any handler reads it, and
 *  the arrow keys step by `step` within `min` and `max`. */
export default function DecimalInput(props: Props): JSX.Element {
  const [local, rest] = splitProps(props, ["value", "onInput", "onKeyDown", "min", "max", "step"]);
  const shown = () => typeof local.value === "number"
    ? (Number.isFinite(local.value) ? formatDecimal(local.value, 6) : "")
    : (local.value ?? "");
  const bound = (value: string | number | undefined, fallback: number) => {
    const n = typeof value === "number" ? value : parseDecimal(value ?? "");
    return Number.isFinite(n) ? n : fallback;
  };

  return <input {...rest} type="text" inputMode="decimal" role="spinbutton"
    aria-valuemin={local.min} aria-valuemax={local.max}
    aria-valuenow={typeof local.value === "number" && Number.isFinite(local.value) ? local.value : undefined}
    value={shown()}
    onInput={(event) => {
      const field = event.currentTarget;
      if (field.value.includes(",")) {
        const caret = field.selectionStart;
        field.value = field.value.replace(/,/g, ".");
        if (caret != null) field.setSelectionRange(caret, caret);
      }
      call(local.onInput, event);
    }}
    onKeyDown={(event) => {
      call(local.onKeyDown, event);
      if (event.defaultPrevented || (event.key !== "ArrowUp" && event.key !== "ArrowDown")) return;
      event.preventDefault();
      const field = event.currentTarget;
      const step = bound(local.step, 1) || 1;
      const current = parseDecimal(field.value);
      const next = Math.min(bound(local.max, Infinity), Math.max(bound(local.min, -Infinity),
        (Number.isFinite(current) ? current : 0) + (event.key === "ArrowUp" ? 1 : -1) * step * (event.shiftKey ? 10 : 1)));
      field.value = formatDecimal(next, 6);
      field.dispatchEvent(new Event("input", { bubbles: true }));
      field.dispatchEvent(new Event("change", { bubbles: true }));
    }} />;
}
