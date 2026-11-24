// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

import BrowserSidebar from "./BrowserSidebar";
import { INSTRUMENT_PRESETS } from "../presets";

afterEach(cleanup);
beforeEach(() => { invoke.mockReset(); });

function renderBrowser() {
  return render(() => <BrowserSidebar
    tracks={[]} targetTrackId={null} onChangeTarget={() => {}}
    onAuditionPreset={() => {}} onApplyPreset={() => {}}
    onAuditionEffects={() => {}} onApplyEffects={() => {}}
    onStopBrowserAudition={() => {}} userPresets={[{ name: "Secret", category: "User", description: "private", expression: "sine(@pitch)" }]} onRemoveUserPreset={() => {}}
    userEffectChains={[]} onRemoveUserEffectChain={() => {}}
    favorites={new Set()} onToggleFavorite={() => {}}
    userPatterns={[]} onAuditionPattern={() => {}} onApplyPattern={() => {}} onRemoveUserPattern={() => {}}
    onOpenPatternManager={() => {}} onClose={() => {}} width={260} onResize={() => {}}
  />);
}

describe("optional semantic sound search", () => {
  it("keeps local search only when native capability is unavailable", async () => {
    invoke.mockResolvedValue(false);
    renderBrowser();
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("sound_search_available"));
    expect(screen.queryByRole("button", { name: "Find sounds that match a description" })).toBeNull();
    fireEvent.input(screen.getByRole("searchbox"), { target: { value: "sub sine" } });
    expect(screen.getByRole("button", { name: "Sub Sine" })).toBeTruthy();
    expect(invoke).toHaveBeenCalledTimes(1);
  });

  it("treats a capability invocation failure as unavailable", async () => {
    invoke.mockRejectedValue(new Error("no key"));
    renderBrowser();
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("sound_search_available"));
    expect(screen.queryByRole("button", { name: "Find sounds that match a description" })).toBeNull();
  });

  it("requests only built-in metadata explicitly and preserves returned ranking", async () => {
    invoke.mockImplementation((command: string) => command === "sound_search_available"
      ? Promise.resolve(true)
      : Promise.resolve(["preset:1", "preset:0", "preset:1", "invalid"]));
    const view = renderBrowser();
    await screen.findByRole("button", { name: "Find sounds that match a description" });
    fireEvent.input(screen.getByRole("searchbox"), { target: { value: "soft cinematic pluck" } });
    expect(invoke).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "Find sounds that match a description" }));
    await screen.findByText("Suggested sounds");
    const call = invoke.mock.calls.find(([command]) => command === "search_sounds")! as [string, { query: string; candidates: Array<{ name: string }> }];
    expect(call[1].query).toBe("soft cinematic pluck");
    expect(call[1].candidates).toHaveLength(INSTRUMENT_PRESETS.length);
    expect(call[1].candidates.some((candidate) => candidate.name === "Secret")).toBe(false);
    const suggestions = view.container.querySelector("section")!;
    const names = [...suggestions.querySelectorAll<HTMLButtonElement>("[data-browser-audition]")].map((button) => button.textContent?.trim());
    expect(names).toEqual([INSTRUMENT_PRESETS[1]!.name, INSTRUMENT_PRESETS[0]!.name]);
  });

  it("ignores stale results and leaves failures inline without blocking local search", async () => {
    let resolve!: (ids: string[]) => void;
    invoke.mockImplementation((command: string) => command === "sound_search_available"
      ? Promise.resolve(true)
      : new Promise<string[]>((done) => { resolve = done; }));
    renderBrowser();
    await screen.findByRole("button", { name: "Find sounds that match a description" });
    fireEvent.input(screen.getByRole("searchbox"), { target: { value: "first idea" } });
    fireEvent.click(screen.getByRole("button", { name: "Find sounds that match a description" }));
    fireEvent.input(screen.getByRole("searchbox"), { target: { value: "Sub Sine" } });
    resolve(["preset:0"]);
    await Promise.resolve();
    expect(screen.queryByText("Suggested sounds")).toBeNull();
    expect(screen.getByRole("button", { name: "Sub Sine" })).toBeTruthy();

    invoke.mockImplementationOnce(() => { throw new Error("offline"); });
    fireEvent.click(screen.getByRole("button", { name: "Find sounds that match a description" }));
    expect(await screen.findByText("Suggestions unavailable. Local search still works.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Sub Sine" })).toBeTruthy();
  });
});
