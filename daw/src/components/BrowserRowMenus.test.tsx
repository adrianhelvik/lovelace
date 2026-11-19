// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ComponentProps } from "solid-js";
import BrowserSidebar from "./BrowserSidebar";
import ChoiceDialogHost from "./ChoiceDialogHost";
import ContextMenuHost from "./ContextMenuHost";
import { closeContextMenu } from "../contextMenu";
import { USER_CATEGORY } from "../presets";

afterEach(() => { closeContextMenu(); cleanup(); });

const preset = { category: USER_CATEGORY, name: "Warm pad", description: "", expression: "sine(@pitch)" };
const pattern = {
  name: "Hook", length_bars: 1, saved_at: 1,
  notes: [{ pitch: 64, start_beats: 0, length_beats: 1, velocity: 0.8 }],
};
const chain = { name: "Wide Space", description: "A roomy send", chain: [{ kind: "reverb", params: [0.4] }] };

function renderShelf(overrides: Partial<ComponentProps<typeof BrowserSidebar>> = {}) {
  return render(() => <>
    <BrowserSidebar
      tracks={[]} targetTrackId={null} onChangeTarget={() => {}}
      onAuditionPreset={() => {}} onApplyPreset={() => {}}
      onAuditionEffects={() => {}} onApplyEffects={() => {}}
      onAuditionPattern={() => {}} onApplyPattern={() => {}}
      onStopBrowserAudition={() => {}} userPresets={[preset]} onRemoveUserPreset={() => {}}
      userEffectChains={[chain]} onRemoveUserEffectChain={() => {}}
      favorites={new Set()} onToggleFavorite={() => {}}
      userPatterns={[pattern]} onRemoveUserPattern={() => {}}
      onOpenPatternManager={() => {}} onClose={() => {}} width={240} onResize={() => {}}
      {...overrides}
    />
    <ContextMenuHost />
    <ChoiceDialogHost />
  </>);
}

function menuLabels() {
  return screen.getAllByRole("menuitem").map((item) => item.textContent?.trim());
}

async function removeThroughMenu(rowName: string, remove: ReturnType<typeof vi.fn>, dialogTitle: string) {
  await fireEvent.contextMenu(screen.getByRole("button", { name: rowName }));
  expect(menuLabels()).toEqual(["Remove"]);
  await fireEvent.click(screen.getByRole("menuitem", { name: "Remove" }));
  await screen.findByRole("dialog", { name: dialogTitle });
  expect(remove).not.toHaveBeenCalled();
  await fireEvent.click(screen.getByRole("button", { name: "Remove" }));
  expect(remove).toHaveBeenCalledWith(rowName);
}

describe("right-click menus on browser rows", () => {
  it("offers Favourite and Remove on a saved preset and runs both", async () => {
    const favourite = vi.fn();
    const remove = vi.fn();
    renderShelf({ onToggleFavorite: favourite, onRemoveUserPreset: remove });

    await fireEvent.contextMenu(screen.getAllByRole("button", { name: "Warm pad" })[0]!);
    expect(menuLabels()).toEqual(["Favourite", "Remove"]);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Favourite" }));
    expect(favourite).toHaveBeenCalledWith("Warm pad");

    await fireEvent.contextMenu(screen.getAllByRole("button", { name: "Warm pad" })[0]!);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Remove" }));
    await screen.findByRole("dialog", { name: 'Remove the preset "Warm pad"?' });
    await fireEvent.click(screen.getByRole("button", { name: "Remove" }));
    expect(remove).toHaveBeenCalledWith("Warm pad");
  });

  it("offers only Unfavourite on a built-in preset that is a favourite", async () => {
    const favourite = vi.fn();
    renderShelf({ favorites: new Set(["Sub Sine"]), onToggleFavorite: favourite });

    await fireEvent.contextMenu(screen.getAllByRole("button", { name: "Sub Sine" })[0]!);
    expect(menuLabels()).toEqual(["Unfavourite"]);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Unfavourite" }));
    expect(favourite).toHaveBeenCalledWith("Sub Sine");
  });

  it("offers Remove on a saved effect chain", async () => {
    const remove = vi.fn();
    renderShelf({ onRemoveUserEffectChain: remove });
    await fireEvent.click(screen.getByRole("tab", { name: "Effects" }));
    await removeThroughMenu("Wide Space", remove, 'Remove the effect chain "Wide Space"?');
  });

  it("offers Remove on a saved phrase", async () => {
    const remove = vi.fn();
    renderShelf({ onRemoveUserPattern: remove });
    await fireEvent.click(screen.getByRole("tab", { name: "Saved phrases" }));
    await removeThroughMenu("Hook", remove, 'Remove the saved phrase "Hook"?');
  });
});

describe("row buttons that show on hover", () => {
  function expectRevealedOnFocus(button: HTMLElement) {
    expect(button.className).toContain("focus-visible:opacity-100");
    expect(button.className).toContain("focus-visible:outline-2");
  }

  it("show while they have keyboard focus and carry a plain label", async () => {
    renderShelf();
    expectRevealedOnFocus(screen.getByRole("button", { name: "Favourite Warm pad" }));
    expectRevealedOnFocus(screen.getByRole("button", { name: "Remove preset Warm pad" }));

    await fireEvent.click(screen.getByRole("tab", { name: "Effects" }));
    expectRevealedOnFocus(screen.getByRole("button", { name: "Remove effect chain Wide Space" }));

    await fireEvent.click(screen.getByRole("tab", { name: "Saved phrases" }));
    expectRevealedOnFocus(screen.getByRole("button", { name: "Remove saved phrase Hook" }));
  });
});
