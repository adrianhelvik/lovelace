// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";
import BrowserSidebar from "./BrowserSidebar";
import { INSTRUMENT_PRESETS } from "../presets";
import type { Track } from "../types";

afterEach(cleanup);

const lead: Track = { id: 7, name: "Lead", instrument: "sine(@pitch)", clips: [] };

function renderBrowser(options: { tracks?: Track[]; target?: number | null } = {}) {
  const [target, setTarget] = createSignal<number | null>(options.target ?? null);
  const standalone = vi.fn();
  const createPhrase = vi.fn();
  const trackAudition = vi.fn();
  const apply = vi.fn();
  const stop = vi.fn();
  const view = render(() => <BrowserSidebar
    tracks={options.tracks ?? []} targetTrackId={target()} onChangeTarget={setTarget}
    onAuditionPreset={trackAudition} onApplyPreset={apply}
    onAuditionStandalonePreset={standalone} onCreatePhraseFromPreset={createPhrase}
    onAuditionEffects={() => {}} onApplyEffects={() => {}}
    onStopBrowserAudition={stop} userPresets={[]} onRemoveUserPreset={() => {}}
    userEffectChains={[]} onRemoveUserEffectChain={() => {}}
    favorites={new Set()} onToggleFavorite={() => {}}
    userPatterns={[]} onAuditionPattern={() => {}} onApplyPattern={() => {}}
    onRemoveUserPattern={() => {}} onOpenPatternManager={() => {}}
    onClose={() => {}} width={260} onResize={() => {}}
  />);
  return { ...view, target, standalone, createPhrase, trackAudition, apply, stop };
}

describe("standalone Browser sound audition", () => {
  it("previews without changing canonical state and creates only on accept", async () => {
    const view = renderBrowser();
    const preset = INSTRUMENT_PRESETS.find((item) => item.name === "Sub Sine")!;
    expect((screen.getByRole("combobox", { name: "Apply to track" }) as HTMLSelectElement).value).toBe("");
    expect(screen.getByRole("option", { name: "New phrase" })).toBeTruthy();

    await fireEvent.click(screen.getByRole("button", { name: preset.name }));
    expect(view.standalone).toHaveBeenCalledWith(preset.expression, preset.name);
    expect(view.trackAudition).not.toHaveBeenCalled();
    expect(view.apply).not.toHaveBeenCalled();
    expect(screen.getByText("New phrase")).toBeTruthy();

    await fireEvent.click(screen.getByRole("button", { name: "Create phrase" }));
    expect(view.stop).toHaveBeenCalledOnce();
    expect(view.createPhrase).toHaveBeenCalledWith(preset.expression, preset.name);
    expect(view.apply).not.toHaveBeenCalled();
  });

  it("supports keyboard preview and acceptance", async () => {
    const view = renderBrowser();
    const sound = screen.getByRole("button", { name: "Sub Sine" });
    await fireEvent.keyDown(sound, { key: "Enter" });
    expect(view.standalone).toHaveBeenCalledOnce();
    await fireEvent.keyDown(sound, { key: "Enter" });
    expect(view.createPhrase).toHaveBeenCalledOnce();
  });

  it("stops a standalone preview before changing to a track target", async () => {
    const view = renderBrowser({ tracks: [lead] });
    await fireEvent.click(screen.getByRole("button", { name: "Sub Sine" }));
    expect(view.standalone).toHaveBeenCalledOnce();

    await fireEvent.change(screen.getByRole("combobox", { name: "Apply to track" }), {
      target: { value: String(lead.id) },
    });
    expect(view.target()).toBe(lead.id);
    expect(view.stop).toHaveBeenCalledOnce();
    expect(screen.queryByRole("button", { name: "Create phrase" })).toBeNull();

    await fireEvent.click(screen.getByRole("button", { name: "Sub Sine" }));
    expect(view.trackAudition).toHaveBeenCalledWith(lead.id, expect.any(String));
  });
});
