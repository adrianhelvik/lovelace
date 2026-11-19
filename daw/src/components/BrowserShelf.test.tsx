// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import BrowserSidebar from "./BrowserSidebar";
import ChoiceDialogHost from "./ChoiceDialogHost";
import PatternManager from "./PatternManager";
import InstrumentLibrary from "./InstrumentLibrary";
import { INSTRUMENT_PRESETS, USER_CATEGORY } from "../presets";
import type { ComponentProps } from "solid-js";

afterEach(() => { cleanup(); vi.restoreAllMocks(); });

const pattern = {
  name: "Hook", length_bars: 1, saved_at: 1,
  notes: [{ pitch: 64, start_beats: 0, length_beats: 1, velocity: 0.8 }],
};
const chain = { name: "Wide Space", description: "A roomy send", chain: [{ kind: "reverb", params: [0.4] }] };

function renderShelf(overrides: Partial<ComponentProps<typeof BrowserSidebar>> = {}) {
  const audition = vi.fn();
  const apply = vi.fn();
  const view = render(() => <BrowserSidebar
    tracks={[]} targetTrackId={null} onChangeTarget={() => {}}
    onAuditionPreset={audition} onApplyPreset={apply}
    onAuditionEffects={audition} onApplyEffects={apply}
    onAuditionPattern={audition} onApplyPattern={apply}
    onStopBrowserAudition={() => {}} userPresets={[]} onRemoveUserPreset={() => {}}
    userEffectChains={[chain]} onRemoveUserEffectChain={() => {}}
    favorites={new Set()} onToggleFavorite={() => {}}
    userPatterns={[pattern]} onRemoveUserPattern={() => {}}
    onOpenPatternManager={() => {}} onClose={() => {}} width={240} onResize={() => {}}
    {...overrides}
  />);
  return { ...view, audition, apply };
}

describe("compact sound shelf", () => {
  it("keeps all four drag payloads available before selecting a destination", async () => {
    const view = renderShelf();
    const transfer = { setData: vi.fn(), effectAllowed: "none" };
    const sound = view.getByRole("button", { name: "Sub Sine" }) as HTMLButtonElement;
    expect(sound.disabled).toBe(false);
    await fireEvent.click(sound);
    await fireEvent.dragStart(sound, { dataTransfer: transfer });
    expect(transfer.setData).toHaveBeenCalledWith("application/x-lovelace-instrument",
      INSTRUMENT_PRESETS.find((preset) => preset.name === "Sub Sine")!.expression);
    expect(transfer.effectAllowed).toBe("copy");

    await fireEvent.click(view.getByRole("tab", { name: "Effects" }));
    const effect = view.getByRole("button", { name: "Low-pass filter" });
    await fireEvent.click(effect);
    await fireEvent.dragStart(effect, { dataTransfer: transfer });
    expect(transfer.setData).toHaveBeenCalledWith("application/x-lovelace-effect", "lpf");
    const savedChain = view.getByRole("button", { name: "Wide Space" });
    await fireEvent.dragStart(savedChain, { dataTransfer: transfer });
    expect(transfer.setData).toHaveBeenCalledWith("application/x-lovelace-effect-chain", JSON.stringify(chain.chain));

    await fireEvent.click(view.getByRole("tab", { name: "Saved phrases" }));
    const savedPattern = view.getByRole("button", { name: "Hook" });
    await fireEvent.click(savedPattern);
    await fireEvent.dragStart(savedPattern, { dataTransfer: transfer });
    expect(transfer.setData).toHaveBeenCalledWith("application/x-lovelace-pattern", JSON.stringify(pattern));
    expect(view.audition).not.toHaveBeenCalled();
    expect(view.apply).not.toHaveBeenCalled();
  });

  it("uses keyboard-accessible icon tabs and keeps descriptions out of rows", async () => {
    const view = renderShelf();
    const tab = view.getByRole("tab", { name: "Instruments" });
    expect(tab.textContent).toBe("");
    const sound = view.getByRole("button", { name: "Sub Sine" });
    const description = INSTRUMENT_PRESETS.find((preset) => preset.name === "Sub Sine")!.description;
    expect(sound.title).toBe(description);
    expect(view.queryByText(description)).toBeNull();
    await fireEvent.keyDown(tab, { key: "ArrowRight" });
    expect(document.activeElement).toBe(view.getByRole("tab", { name: "Effects" }));
    expect(view.getByRole("searchbox", { name: "Search effects" })).not.toBeNull();
    expect(view.queryByText("Rolls off high frequencies above the cutoff.")).toBeNull();
  });

  it("lets instrument-library drags pass through the sheet to the canvas", async () => {
    let frame: FrameRequestCallback | undefined;
    vi.spyOn(window, "requestAnimationFrame").mockImplementation((callback) => { frame = callback; return 1; });
    const close = vi.fn();
    const select = vi.fn();
    const view = render(() => <InstrumentLibrary
      currentExpression="sine(@pitch)" trackName="Lead" trackColor="#52c6a8"
      onSelect={select} onTweakInstrument={() => {}} onClose={close}
    />);
    const sound = view.getByRole("button", { name: "Sub Sine" });
    const transfer = { setData: vi.fn(), effectAllowed: "none", dropEffect: "copy" };
    await fireEvent.dragStart(sound, { dataTransfer: transfer });
    frame?.(0);
    expect(view.getByRole("dialog").classList.contains("pointer-events-none")).toBe(true);
    expect(select).not.toHaveBeenCalled();
    expect(transfer.setData).toHaveBeenCalledWith("application/x-lovelace-instrument",
      INSTRUMENT_PRESETS.find((preset) => preset.name === "Sub Sine")!.expression);
    await fireEvent.dragEnd(sound, { dataTransfer: transfer });
    expect(close).toHaveBeenCalledOnce();
  });
});

describe("removing a saved library item", () => {
  const preset = { category: USER_CATEGORY, name: "Warm pad", description: "", expression: "sine(@pitch)" };

  async function removeThroughDialog(open: () => Promise<void>, removeTitle: string, title: string, remove: ReturnType<typeof vi.fn>, name: string) {
    const nativeConfirm = vi.fn(() => { throw new Error("window.confirm must not be used"); });
    vi.stubGlobal("confirm", nativeConfirm);
    try {
      render(() => <ChoiceDialogHost />);
      await open();
      await fireEvent.click(screen.getAllByTitle(removeTitle)[0]!);
      const dialog = await screen.findByRole("dialog", { name: title });
      expect(remove).not.toHaveBeenCalled();
      await fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
      expect(remove).not.toHaveBeenCalled();
      expect(dialog.isConnected).toBe(false);

      await fireEvent.click(screen.getAllByTitle(removeTitle)[0]!);
      await fireEvent.click(await screen.findByRole("button", { name: "Remove" }));
      expect(remove).toHaveBeenCalledWith(name);
      expect(nativeConfirm).not.toHaveBeenCalled();
    } finally {
      vi.unstubAllGlobals();
    }
  }

  it("asks in the app before it removes a saved instrument preset", async () => {
    const remove = vi.fn();
    renderShelf({ userPresets: [preset], onRemoveUserPreset: remove });
    await removeThroughDialog(async () => {}, "remove user preset", 'Remove the preset "Warm pad"?', remove, "Warm pad");
  });

  it("asks in the app before it removes a saved effect chain", async () => {
    const remove = vi.fn();
    const view = renderShelf({ onRemoveUserEffectChain: remove });
    await removeThroughDialog(async () => { await fireEvent.click(view.getByRole("tab", { name: "Effects" })); },
      "remove user chain", 'Remove the effect chain "Wide Space"?', remove, "Wide Space");
  });

  it("asks in the app before it removes a saved phrase", async () => {
    const remove = vi.fn();
    const view = renderShelf({ onRemoveUserPattern: remove });
    await removeThroughDialog(async () => { await fireEvent.click(view.getByRole("tab", { name: "Saved phrases" })); },
      "Remove saved phrase", 'Remove the saved phrase "Hook"?', remove, "Hook");
  });

  it("asks in the app before the saved phrase manager deletes a phrase", async () => {
    const nativeConfirm = vi.fn(() => { throw new Error("window.confirm must not be used"); });
    vi.stubGlobal("confirm", nativeConfirm);
    const remove = vi.fn();
    const close = vi.fn();
    try {
      render(() => <>
        <PatternManager patterns={[pattern]} onClose={close} onRename={() => {}} onRemove={remove} onApply={() => {}} />
        <ChoiceDialogHost />
      </>);
      await fireEvent.click(screen.getByRole("button", { name: "Delete" }));
      await screen.findByRole("dialog", { name: 'Delete the saved phrase "Hook"?' });
      const deleteButtons = screen.getAllByRole("button", { name: "Delete" });
      const confirmButton = deleteButtons[deleteButtons.length - 1]!;
      expect(remove).not.toHaveBeenCalled();
      await fireEvent.click(confirmButton);
      expect(remove).toHaveBeenCalledWith("Hook");
      expect(close).not.toHaveBeenCalled();
      expect(nativeConfirm).not.toHaveBeenCalled();
    } finally {
      vi.unstubAllGlobals();
    }
  });
});
