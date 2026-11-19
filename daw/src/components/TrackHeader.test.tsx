// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import { closeContextMenu, contextMenu } from "../contextMenu";
import type { Bus, Duck, Track } from "../types";
import TrackHeader from "./TrackHeader";

afterEach(() => { cleanup(); closeContextMenu(); });

const noop = () => {};

function renderHeader(track: Track, routing: { buses?: Bus[]; ducks?: Duck[]; onOpenBusEffects?: (busId: number) => void } = {}) {
  return render(() => (
    <TrackHeader
      track={track}
      index={0} isLast trackColor="#66d9b4" selected={false} selectedCount={0} height={100} width={207}
      recordArmed={false}
      onSelect={noop} onBulkRemove={noop} onBulkDuplicate={noop} onRename={noop} onChangeInstrument={noop}
      onToggleMute={noop} onToggleSolo={noop} onToggleSoloDefeat={noop} onToggleFxBypass={noop}
      onOpenLibrary={noop} onLoadSample={noop} onAddAudioClip={noop} onToggleRecordArm={noop} onOpenEffectRack={noop}
      onChangeVolume={noop} onChangePan={noop} onChangeTranspose={noop} onChangeColor={noop} onToggleCollapse={noop}
      onResize={noop} onToggleLock={noop} onToggleDrumView={noop} onMoveUp={noop} onMoveDown={noop} onDuplicate={noop}
      onInsertAbove={noop} onInsertBelow={noop} onIsolate={noop} onBounceTrack={noop} onRemove={noop}
      onGroup={noop} onRemoveFromGroup={noop} depth={0} onSetAutomationView={noop} bpm={120} onChangeDelay={noop}
      onChangeSwing={noop} sessionSwing={0} onDropInstrument={noop} onDropEffect={noop} onDropEffectChain={noop}
      onSaveAsPreset={noop} onSaveChainAsPreset={noop} userEffectChains={[]} onAppendEffectChain={noop} onResetTrack={noop}
      onSelectAllClipsOnTrack={noop} mutedClipCount={0} onUnmuteAllClipsOnTrack={noop} onClearAllClipsOnTrack={noop}
      onDuplicateAsTemplate={noop} trackNumber={1} onChangeNotes={noop} onChangeIcon={noop}
      buses={routing.buses} ducks={routing.ducks} onOpenBusEffects={routing.onOpenBusEffects}
    />
  ));
}

const padBus: Bus = {
  id: 2, name: "pad_bus", inputs: [3],
  effects: [{ kind: "lpf", params: [2400, 0.2] }, { kind: "chorus", params: [0.3, 5, 0.3] }, { kind: "reverb", params: [0.7, 0.26, 0.22] }],
};
const duck: Duck = { trigger: "kick_bus", target: "pad_bus", amount_db: -8 };

describe("track header bus chip", () => {
  it("shows the bus a track plays through, its effect count and its duck, and opens its effects", () => {
    const open = vi.fn();
    renderHeader({ id: 3, name: "Pad", instrument: "saw()", clips: [] }, { buses: [padBus], ducks: [duck], onOpenBusEffects: open });
    const chip = screen.getByRole("button", { name: "Open pad_bus effects" });
    expect(chip.textContent).toContain("pad_bus");
    expect(screen.getByRole("img", { name: "3 effects" })).not.toBeNull();
    expect(screen.getByRole("img", { name: "Ducked by kick_bus −8 dB" })).not.toBeNull();
    expect(chip.title).toBe([
      "This track plays through pad_bus.",
      "Effects on pad_bus: Low-pass filter, Chorus, Reverb.",
      "kick_bus ducks pad_bus by −8 dB when it plays.",
      "Click to open its effects.",
    ].join("\n"));
    fireEvent.click(chip);
    expect(open).toHaveBeenCalledWith(2);
  });

  it("counts a send as feeding the bus", () => {
    const sendOnly: Bus = { id: 4, name: "verb", inputs: [], effects: [] };
    renderHeader({ id: 6, name: "Lead", instrument: "saw()", clips: [], sends: [{ bus: "verb", gain_db: -6 }] },
      { buses: [sendOnly], ducks: [], onOpenBusEffects: vi.fn() });
    const chip = screen.getByRole("button", { name: "Open verb effects" });
    expect(chip.textContent).toBe("→verb");
  });

  it("keeps the chip in the single row of a collapsed track", () => {
    renderHeader({ id: 3, name: "Pad", instrument: "saw()", clips: [], collapsed: true },
      { buses: [padBus], ducks: [duck], onOpenBusEffects: vi.fn() });
    expect(screen.getByRole("button", { name: "Open pad_bus effects" })).not.toBeNull();
    expect(screen.getByRole("button", { name: "mute track Pad" })).not.toBeNull();
  });

  it("lists further buses in a menu", () => {
    const open = vi.fn();
    const verb: Bus = { id: 4, name: "verb", inputs: [], effects: [] };
    renderHeader({ id: 3, name: "Pad", instrument: "saw()", clips: [], sends: [{ bus: "verb" }] },
      { buses: [padBus, verb], ducks: [], onOpenBusEffects: open });
    fireEvent.click(screen.getByRole("button", { name: "Open the effects of another bus that Pad plays through" }));
    const item = contextMenu()!.items.find((entry) => entry.type === "item" && entry.label === "verb effects…");
    expect(item?.type).toBe("item");
    if (item?.type === "item") item.onSelect();
    expect(open).toHaveBeenCalledWith(4);
  });

  it("shows no chip on a track that feeds no bus", () => {
    renderHeader({ id: 5, name: "Lead", instrument: "saw()", clips: [] }, { buses: [padBus], ducks: [duck], onOpenBusEffects: vi.fn() });
    expect(document.querySelector("[data-bus-route]")).toBeNull();
  });
});
