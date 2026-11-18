// @vitest-environment jsdom
import { createSignal } from "solid-js";
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";

import BrowserSidebar from "./components/BrowserSidebar";
import StartWorkspace from "./components/StartWorkspace";
import {
  appendAudioTrack,
  appendDrumTrack,
  appendInstrumentTrack,
  startInstrumentSketch,
} from "./sessionCreate";
import type { Session } from "./types";

afterEach(cleanup);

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
    const [loopRegion, setLoopRegion] = createSignal<[number, number] | null>(
      null,
    );

    render(() => (
      <StartWorkspace
        onAddInstrument={() => {
          const added = startInstrumentSketch(
            session(),
            "sine(@pitch) -> adsr(0.01, 0.1, 0.7, 0.2)",
          );
          setSession(added.session);
          setSelectedTrack(added.trackId);
          setEditingClip(added.clipId);
          setBrowserOpen(true);
          setLoopRegion(added.loopRegion);
        }}
        onAddSample={() => {}}
        onAddDrums={() => {}}
        onAddAudio={() => {}}
        onOpenDsl={() => {}}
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
    expect(loopRegion()).toEqual([0, 4]);
  });

  it("builds honest drum and audio destinations without setup prompts", () => {
    const drum = appendDrumTrack(blank(), 2.5);
    expect(drum.session.tracks[0]).toMatchObject({
      name: "Drums 1",
      instrument: "drum_kit()",
      drum_view: true,
      icon: "🥁",
    });
    expect(drum.session.tracks[0]!.clips[0]).toMatchObject({
      start_bars: 2.5,
      length_bars: 1,
    });

    const audio = appendAudioTrack(drum.session);
    expect(audio.session.tracks[1]).toMatchObject({
      id: 2,
      name: "Audio 1",
      instrument: "sine(@pitch) -> volume(0)",
      clips: [],
      icon: "●",
    });
  });

  it("dispatches each blank-project intent directly", async () => {
    const addDrums = vi.fn();
    const addAudio = vi.fn();
    const openDsl = vi.fn();
    const view = render(() => (
      <StartWorkspace
        onAddInstrument={() => {}}
        onAddSample={() => {}}
        onAddDrums={addDrums}
        onAddAudio={addAudio}
        onOpenDsl={openDsl}
        onOpen={() => {}}
        onOpenDemo={() => {}}
      />
    ));

    await fireEvent.click(view.getByRole("button", { name: /program drums/i }));
    await fireEvent.click(view.getByRole("button", { name: /record audio/i }));
    await fireEvent.click(view.getByRole("button", { name: /write lovelace/i }));

    expect(addDrums).toHaveBeenCalledOnce();
    expect(addAudio).toHaveBeenCalledOnce();
    expect(openDsl).toHaveBeenCalledOnce();
  });

  it("never applies a browser choice to the first track without a target", async () => {
    const session = appendInstrumentTrack(
      blank(),
      "sine(@pitch) -> adsr(0.01, 0.1, 0.7, 0.2)",
    ).session;
    const [target, setTarget] = createSignal<number | null>(null);
    const audition = vi.fn();
    const apply = vi.fn();
    const stopAudition = vi.fn();

    render(() => (
      <BrowserSidebar
        tracks={session.tracks}
        targetTrackId={target()}
        onChangeTarget={setTarget}
        onAuditionPreset={audition}
        onApplyPreset={apply}
        onAuditionEffects={() => {}}
        onAuditionPattern={() => {}}
        onApplyEffects={() => {}}
        onStopBrowserAudition={stopAudition}
        userPresets={[]}
        onRemoveUserPreset={() => {}}
        userEffectChains={[]}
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

    const preset = screen.getByRole("button", { name: /^sub sine$/i });
    expect((preset as HTMLButtonElement).disabled).toBe(false);
    expect(preset.draggable).toBe(true);
    await fireEvent.click(preset);
    expect(audition).not.toHaveBeenCalled();
    expect(apply).not.toHaveBeenCalled();

    await fireEvent.change(screen.getByRole("combobox", { name: /apply to/i }), {
      target: { value: "1" },
    });
    expect(target()).toBe(1);

    await fireEvent.click(preset);
    expect(audition).toHaveBeenCalledTimes(1);
    expect(apply).not.toHaveBeenCalled();
    expect(screen.getByRole("status").textContent).toContain(
      "Previewing Sub Sine on Sine 1",
    );

    await fireEvent.click(screen.getByRole("button", { name: /use sound/i }));
    expect(apply).toHaveBeenCalledTimes(1);
    expect(stopAudition).toHaveBeenCalledTimes(1);

    await fireEvent.click(preset);
    await fireEvent.keyDown(preset, { key: "Escape" });
    expect(apply).toHaveBeenCalledTimes(1);
    expect(stopAudition).toHaveBeenCalledTimes(2);
    expect(screen.queryByRole("status")).toBeNull();

    const search = screen.getByRole("searchbox", { name: "Search instruments" });
    await fireEvent.input(search, { target: { value: "sub sine" } });
    await fireEvent.keyDown(search, { key: "ArrowDown" });
    expect(document.activeElement).toBe(preset);
    expect(audition).toHaveBeenCalledTimes(3);
    await fireEvent.keyDown(preset, { key: "Enter" });
    expect(apply).toHaveBeenCalledTimes(2);
  });

  it("auditions effects before one commit and keeps patterns on the selected destination", async () => {
    const session = appendInstrumentTrack(blank(), "sine(@pitch)").session;
    const auditionEffects = vi.fn();
    const auditionPattern = vi.fn();
    const applyEffects = vi.fn();
    const applyPattern = vi.fn();
    const managePatterns = vi.fn();
    const pattern = {
      name: "Hook",
      notes: [
        {
          pitch: 64,
          start_beats: 0,
          length_beats: 1,
          velocity: 0.8,
        },
      ],
      length_bars: 1,
      saved_at: 1,
    };

    const view = render(() => (
      <BrowserSidebar
        tracks={session.tracks}
        targetTrackId={1}
        onChangeTarget={() => {}}
        onAuditionPreset={() => {}}
        onApplyPreset={() => {}}
        onAuditionEffects={auditionEffects}
        onAuditionPattern={auditionPattern}
        onApplyEffects={applyEffects}
        onStopBrowserAudition={() => {}}
        userPresets={[]}
        onRemoveUserPreset={() => {}}
        userEffectChains={[
          {
            name: "Wide Space",
            description: "A roomy send",
            chain: [{ kind: "reverb", params: [0.4] }],
          },
        ]}
        onRemoveUserEffectChain={() => {}}
        favorites={new Set()}
        onToggleFavorite={() => {}}
        userPatterns={[pattern]}
        onApplyPattern={applyPattern}
        onRemoveUserPattern={() => {}}
        onOpenPatternManager={managePatterns}
        onClose={() => {}}
        width={280}
        onResize={() => {}}
      />
    ));

    await fireEvent.click(view.getByRole("tab", { name: "Effects" }));
    const effectSearch = view.getByRole("searchbox", { name: "Search effects" });
    await fireEvent.input(effectSearch, { target: { value: "wide" } });
    await fireEvent.keyDown(effectSearch, { key: "ArrowDown" });
    expect(document.activeElement).toBe(
      view.getByRole("button", { name: /wide space/i }),
    );
    expect(auditionEffects).toHaveBeenCalledWith(1, [
      { kind: "reverb", params: [0.4] },
    ]);
    expect(applyEffects).not.toHaveBeenCalled();
    await fireEvent.click(view.getByRole("button", { name: "Add chain" }));
    expect(applyEffects).toHaveBeenCalledWith(1, [
      { kind: "reverb", params: [0.4] },
    ]);
    await fireEvent.input(effectSearch, { target: { value: "" } });

    const lowPass = view.getByRole("button", { name: /low-pass filter/i });
    await fireEvent.click(lowPass);
    expect(auditionEffects).toHaveBeenCalledWith(1, [
      { kind: "lpf", params: [2000, 0.4] },
    ]);
    expect(applyEffects).toHaveBeenCalledTimes(1);
    await fireEvent.keyDown(lowPass, { key: "Enter" });
    expect(applyEffects).toHaveBeenLastCalledWith(1, [
      { kind: "lpf", params: [2000, 0.4] },
    ]);

    const highPass = view.getByRole("button", { name: /high-pass filter/i });
    await fireEvent.click(highPass);
    await fireEvent.keyDown(highPass, { key: "Escape" });
    expect(applyEffects).toHaveBeenCalledTimes(2);
    expect(view.queryByRole("button", { name: "Add effect" })).toBeNull();

    await fireEvent.click(view.getByRole("tab", { name: "Saved phrases" }));
    expect(view.getByRole("searchbox", { name: "Search patterns" })).not.toBeNull();
    await fireEvent.click(view.getByRole("button", { name: /hook/i }));
    expect(auditionPattern).toHaveBeenCalledWith(1, pattern);
    expect(applyPattern).not.toHaveBeenCalled();
    expect(view.getByRole("status").textContent).toContain(
      "Previewing Hook on Sine 1",
    );
    await fireEvent.click(view.getByRole("button", { name: "Use phrase" }));
    expect(applyPattern).toHaveBeenCalledWith(pattern);
    await fireEvent.click(
      view.getByRole("button", { name: /manage saved phrases/i }),
    );
    expect(managePatterns).toHaveBeenCalledOnce();
  });

  it("auditions effects through the first real audio region", async () => {
    const audioSession: Session = {
      ...blank(),
      tracks: [
        {
          id: 1,
          name: "Vocal take",
          instrument: "sine(@pitch)",
          clips: [
            {
              id: 1,
              start_bars: 0,
              length_bars: 1,
              notes: [],
              audio: 'file("vocal.wav")',
            },
          ],
        },
      ],
    };
    const auditionPreset = vi.fn();
    const auditionEffects = vi.fn();
    const auditionPattern = vi.fn();
    const applyEffects = vi.fn();
    const view = render(() => (
      <BrowserSidebar
        tracks={audioSession.tracks}
        targetTrackId={1}
        onChangeTarget={() => {}}
        onAuditionPreset={auditionPreset}
        onApplyPreset={() => {}}
        onAuditionEffects={auditionEffects}
        onAuditionPattern={auditionPattern}
        onApplyEffects={applyEffects}
        onStopBrowserAudition={() => {}}
        userPresets={[]}
        onRemoveUserPreset={() => {}}
        userEffectChains={[]}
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

    const sound = view.getByRole("button", { name: /^sub sine$/i });
    expect(sound.draggable).toBe(true);
    await fireEvent.click(sound);
    expect(auditionPreset).not.toHaveBeenCalled();

    await fireEvent.click(view.getByRole("tab", { name: "Saved phrases" }));
    expect(view.getByText("No saved phrases")).not.toBeNull();
    expect(auditionPattern).not.toHaveBeenCalled();

    await fireEvent.click(view.getByRole("tab", { name: "Effects" }));
    await fireEvent.click(
      view.getByRole("button", { name: /low-pass filter/i }),
    );
    expect(auditionEffects).toHaveBeenCalledWith(1, [
      { kind: "lpf", params: [2000, 0.4] },
    ]);
    expect(view.getByRole("status").textContent).toContain(
      "Previewing first audio clip with Low-pass filter on Vocal take",
    );
    expect(applyEffects).not.toHaveBeenCalled();
    await fireEvent.click(view.getByRole("button", { name: "Add effect" }));
    expect(applyEffects).toHaveBeenCalledOnce();
  });
});

describe("drag a sound into a blank canvas", () => {
  it("creates the instrument sketch using the dropped sound", async () => {
    const [session, setSession] = createSignal(blank());
    render(() => <StartWorkspace
      onAddInstrument={() => {}} onAddSample={() => {}} onAddDrums={() => {}}
      onAddAudio={() => {}} onOpenDsl={() => {}} onOpen={() => {}} onOpenDemo={() => {}}
      onDropInstrument={(expression) => setSession(startInstrumentSketch(session(), expression).session)}
    />);
    const canvas = screen.getByRole("region", { name: "Start workspace" });
    const expression = "saw(@pitch) -> lpf(800)";
    await fireEvent.drop(canvas, { dataTransfer: { getData: (type: string) => type === "application/x-lovelace-instrument" ? expression : "" } });
    expect(session().tracks).toHaveLength(1);
    expect(session().tracks[0]!.instrument).toBe(expression);
    expect(session().tracks[0]!.clips).toHaveLength(1);
  });
});
