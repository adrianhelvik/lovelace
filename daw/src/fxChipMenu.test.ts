// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { MenuItem } from "./contextMenu";
import { clearCopiedEffects } from "./effectCopy";
import { createDefaultEffect } from "./effects";
import { buildFxChipMenu } from "./fxChipMenu";

const items = (menu: Array<MenuItem | false>) => menu.flatMap((item) => (item && item.type === "item" ? [item] : []));

beforeEach(() => clearCopiedEffects());

describe("the fx chip's menu", () => {
  it("copies a strip's effects and pastes them on another strip", () => {
    const append = vi.fn<(effects: Array<{ kind: string }>) => void>();
    const from = buildFxChipMenu({ effects: [createDefaultEffect("lpf")], automationView: undefined, onSetAutomationView: () => {}, onOpenRack: () => {}, onAppendEffectChain: () => {} });
    items(from).find((item) => item.label === "Copy all effects")!.onSelect();
    const to = buildFxChipMenu({ effects: [], automationView: undefined, onSetAutomationView: () => {}, onOpenRack: () => {}, onAppendEffectChain: append });
    const paste = items(to).find((item) => item.label === "Paste effects")!;
    expect(paste.disabled).toBeFalsy();
    paste.onSelect();
    expect(append.mock.calls[0]![0].map((fx) => fx.kind)).toEqual(["lpf"]);
  });

  it("has no paste before anything is copied", () => {
    const menu = buildFxChipMenu({ effects: [], automationView: undefined, onSetAutomationView: () => {}, onOpenRack: () => {}, onAppendEffectChain: () => {} });
    expect(items(menu).find((item) => item.label === "Paste effects")!.disabled).toBe(true);
  });
});
