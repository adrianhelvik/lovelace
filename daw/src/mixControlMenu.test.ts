import { afterEach, describe, expect, it, vi } from "vitest";
import { choiceDialog, closeChoiceDialog } from "./choiceDialog";
import type { MenuItem } from "./contextMenu";
import { curveRangeText, mixControlMenu, typedValueOf, valueFromTyped } from "./mixControlMenu";

afterEach(() => closeChoiceDialog());

const labels = (items: MenuItem[]) => items.map((item) => (item.type === "item" ? item.label : item.type));
const row = (items: MenuItem[], label: string) => {
  const found = items.find((item) => item.type === "item" && item.label === label);
  if (found?.type !== "item") throw new Error(`No row "${label}"`);
  return found;
};

describe("the right-click menu of a volume or pan control", () => {
  it("changes nothing by opening", () => {
    const onChange = vi.fn();
    mixControlMenu({ kind: "volume", owner: "Pad", value: 0.82, onChange });
    expect(onChange).not.toHaveBeenCalled();
  });

  it("offers a reset, a typed value and the curve for a volume", () => {
    const onChange = vi.fn();
    const onAutomate = vi.fn();
    const items = mixControlMenu({ kind: "volume", owner: "Pad", value: 0.82, onChange, onAutomate });
    expect(labels(items)).toEqual(["Reset to 0 dB", "Type a value…", "Automate volume"]);
    row(items, "Reset to 0 dB").onSelect();
    expect(onChange).toHaveBeenCalledWith(1);
    row(items, "Automate volume").onSelect();
    expect(onAutomate).toHaveBeenCalledOnce();
  });

  it("shows the curve, and sets no value, while a curve sets the pan", () => {
    const items = mixControlMenu({ kind: "pan", owner: "Pad", value: 0.3, automated: true, onChange: vi.fn(), onAutomate: vi.fn() });
    expect(labels(items)).toEqual(["Reset to centre", "Type a value…", "Show pan curve"]);
    expect(row(items, "Reset to centre").disabled).toBe(true);
    expect(row(items, "Type a value…").disabled).toBe(true);
  });

  it("sets a volume typed in decibels", async () => {
    const onChange = vi.fn();
    row(mixControlMenu({ kind: "volume", owner: "Pad", value: 1, max: 1.5, onChange }), "Type a value…").onSelect();
    expect(choiceDialog()?.request).toMatchObject({ kind: "number", title: "Pad volume", value: 0 });
    closeChoiceDialog(-6);
    await vi.waitFor(() => expect(onChange).toHaveBeenCalledOnce());
    expect(onChange.mock.calls[0]![0]).toBeCloseTo(0.501, 3);
  });
});

describe("typed values", () => {
  it("reads a volume in decibels and a pan in percent", () => {
    expect(typedValueOf({ kind: "volume", value: 0.5 })).toBe(-6);
    expect(typedValueOf({ kind: "volume", value: 0 })).toBe(-96);
    expect(typedValueOf({ kind: "pan", value: -0.25 })).toBe(-25);
  });

  it("keeps a typed value inside the control's range", () => {
    expect(valueFromTyped({ kind: "volume", max: 1.5 }, 12)).toBe(1.5);
    expect(valueFromTyped({ kind: "volume" }, -96)).toBe(0);
    expect(valueFromTyped({ kind: "pan" }, 140)).toBe(1);
  });
});

describe("the range of a curve, in words", () => {
  it("reads a volume fade-in from its quietest to its loudest point", () => {
    expect(curveRangeText("volume", [{ value: 0.55 }, { value: 0.82 }])).toBe("−5.2 to −1.7 dB");
  });

  it("reads a pan sweep from left to right", () => {
    expect(curveRangeText("pan", [{ value: 0.4 }, { value: -0.2 }])).toBe("L20 to R40");
  });

  it("has nothing to say for an empty curve", () => {
    expect(curveRangeText("volume", [])).toBeNull();
  });
});
