// @vitest-environment jsdom
import { createSignal } from "solid-js";
import { fireEvent, render, screen } from "@solidjs/testing-library";
import { describe, expect, it, vi } from "vitest";

import BrowserSidebar from "./components/BrowserSidebar";
import StartWorkspace from "./components/StartWorkspace";
import { appendInstrumentTrack } from "./sessionCreate";
import type { Session } from "./types";

const blank = (): Session => ({
  bpm: 120,
  time_signature: [4, 4],
  master_volume: 1,
  tracks: [],
});

describe("blank project to first instrument", () => {
  it("creates one focused destination and starter clip from the primary action", async () => {
    const [session, setSession] = createSignal(blank());
    const [selectedTrack, setSelectedTrack] = createSignal<number | null>(null);
    const [editingClip, setEditingClip] = createSignal<number | null>(null);
    const [browserOpen, setBrowserOpen] = createSignal(false);

    render(() => (
      <StartWorkspace
        onAddInstrument={() => {
          const added = appendInstrumentTrack(
            session(),
            "sine(@pitch) -> adsr(0.01, 0.1, 0.7, 0.2)",
          );
          setSession(added.session);
          setSelectedTrack(added.trackId);
          setEditingClip(added.clipId);
          setBrowserOpen(true);
        }}
        onAddSample={() => {}}
        onOpen={() => {}}
        onOpenDemo={() => {}}
      />
    ));

    await fireEvent.click(
      screen.getByRole("button", { name: /add an instrument/i }),
    );

    expect(session().tracks).toHaveLength(1);
    expect(session().tracks[0]?.clips).toEqual([
      { id: 1, start_bars: 0, length_bars: 1, notes: [] },
    ]);
    expect(selectedTrack()).toBe(1);
    expect(editingClip()).toBe(1);
    expect(browserOpen()).toBe(true);
  });

  it("never applies a browser choice to the first track without a target", async () => {
    const session = appendInstrumentTrack(
      blank(),
      "sine(@pitch) -> adsr(0.01, 0.1, 0.7, 0.2)",
    ).session;
    const [target, setTarget] = createSignal<number | null>(null);
    const apply = vi.fn();

    render(() => (
      <BrowserSidebar
        tracks={session.tracks}
        targetTrackId={target()}
        onChangeTarget={setTarget}
        onApplyPreset={apply}
        onAddEffect={() => {}}
        userPresets={[]}
        onRemoveUserPreset={() => {}}
        userEffectChains={[]}
        onAppendEffectChain={() => {}}
        onRemoveUserEffectChain={() => {}}
        favorites={new Set()}
        onToggleFavorite={() => {}}
        userPatterns={[]}
        onApplyPattern={() => {}}
        onRemoveUserPattern={() => {}}
        onOpenPatternManager={() => {}}
        onClose={() => {}}
        width={280}
        onResize={() => {}}
      />
    ));

    const preset = screen.getByRole("button", { name: /sub sine/i });
    expect((preset as HTMLButtonElement).disabled).toBe(true);
    await fireEvent.click(preset);
    expect(apply).not.toHaveBeenCalled();

    await fireEvent.change(screen.getByRole("combobox", { name: /apply to/i }), {
      target: { value: "1" },
    });
    expect(target()).toBe(1);

    await fireEvent.click(preset);
    expect(apply).toHaveBeenCalledTimes(1);
  });
});
