import { enterNumber } from "./choiceDialog";
import { menuItem, type MenuItem } from "./contextMenu";
import { formatGainDb, formatPan, gainToDb } from "./units";

/** A volume or pan control that a right-click menu acts on. */
export interface MixControl {
  kind: "volume" | "pan";
  /** Whose control it is, as the user knows it: "Pad", "Master", "verb". */
  owner: string;
  /** Linear gain for volume, −1 (left) to 1 (right) for pan. */
  value: number;
  /** The highest gain the control reaches. Volume only. */
  max?: number;
  /** True when a curve sets the value while the song plays. */
  automated?: boolean;
  /** Set a new value. A reset or a typed value calls it once. */
  onChange: (value: number) => void;
  /** Show the control's curve, or start one. Without it the menu has no
   *  curve row. */
  onAutomate?: () => void;
  /** Name the control in each row, for a menu that holds both volume and
   *  pan: "Type a volume…" instead of "Type a value…". */
  named?: boolean;
}

/** The volume a control resets to: unity gain, 0 dB. */
const UNITY = 1;
/** The quietest volume a typed value reaches. Lower is silence. */
const FLOOR_DB = -96;

/** Linear gain for `db`, with anything at or below the floor as silence. */
export function gainForDb(db: number): number {
  return db <= FLOOR_DB ? 0 : 10 ** (db / 20);
}

/** The value a control shows in its typed-value field: decibels rounded to a
 *  tenth for volume, a percentage from −100 (left) to 100 (right) for pan. */
export function typedValueOf(control: Pick<MixControl, "kind" | "value">): number {
  if (control.kind === "pan") return Math.round(control.value * 100);
  const db = gainToDb(control.value);
  return db === -Infinity ? FLOOR_DB : Math.round(db * 10) / 10;
}

/** The control value for a typed `value`: decibels for volume, a percentage
 *  for pan. */
export function valueFromTyped(control: Pick<MixControl, "kind" | "max">, value: number): number {
  if (control.kind === "pan") return Math.max(-1, Math.min(1, value / 100));
  return Math.min(control.max ?? Infinity, gainForDb(value));
}

/** Ask for a value in words the control shows, and set it. */
async function typeValue(control: MixControl): Promise<void> {
  const volume = control.kind === "volume";
  const maxDb = control.max != null ? Math.floor(gainToDb(control.max) * 10) / 10 : undefined;
  const next = await enterNumber({
    title: `${control.owner} ${control.kind}`,
    label: volume ? "Volume in dB" : "Pan, from −100 (left) to 100 (right)",
    value: typedValueOf(control),
    min: volume ? FLOOR_DB : -100,
    max: volume ? maxDb : 100,
    step: volume ? 0.1 : 1,
    submitLabel: "Set",
  });
  if (next == null) return;
  control.onChange(valueFromTyped(control, next));
}

/** The rows of a volume or pan control's right-click menu. Opening the menu
 *  changes nothing. Each row says what it does. */
export function mixControlMenu(control: MixControl): MenuItem[] {
  const volume = control.kind === "volume";
  const name = volume ? "volume" : "pan";
  const resetValue = volume ? UNITY : 0;
  const current = volume ? formatGainDb(control.value) : formatPan(control.value);
  const curveHint = control.automated ? "a curve sets it" : undefined;
  return [
    menuItem(volume ? (control.named ? "Reset volume to 0 dB" : "Reset to 0 dB") : (control.named ? "Reset pan to centre" : "Reset to centre"), () => control.onChange(resetValue), {
      disabled: control.value === resetValue || control.automated,
      hint: curveHint,
    }),
    menuItem(control.named ? `Type a ${name}…` : "Type a value…", () => { void typeValue(control); }, {
      disabled: control.automated,
      hint: curveHint ?? current,
    }),
    ...(control.onAutomate
      ? [menuItem(control.automated ? `Show ${name} curve` : `Automate ${name}`, () => control.onAutomate!())]
      : []),
  ];
}

/** How a curve's values read, for a control that a curve sets: "−5.2 to
 *  −1.7 dB" or "L20 to R40". Null for fewer than two points. */
export function curveRangeText(kind: "volume" | "pan", points: readonly { value: number }[] | undefined): string | null {
  if (!points || points.length < 2) return null;
  const values = points.map((point) => point.value);
  const low = Math.min(...values);
  const high = Math.max(...values);
  if (kind === "pan") return low === high ? formatPan(low) : `${formatPan(low)} to ${formatPan(high)}`;
  if (low === high) return formatGainDb(low);
  return `${formatGainDb(low).replace(" dB", "")} to ${formatGainDb(high)}`;
}
