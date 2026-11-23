// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import { choiceDialog, closeChoiceDialog } from "../choiceDialog";
import { closeContextMenu, contextMenu, findMenuItem } from "../contextMenu";
import type { Bus, Duck, Track } from "../types";
import { parseKit } from "../kit";
import type { PadsOf } from "../trackDucks";
import TrackHeader from "./TrackHeader";

afterEach(() => { cleanup(); closeContextMenu(); });

const noop = () => {};

interface Routing {
  buses?: Bus[];
  ducks?: Duck[];
  onOpenBusEffects?: (busId: number) => void;
  tracks?: Track[];
  onAddDuck?: (triggerId: number, pad?: number) => void;
  padsOf?: PadsOf;
  onChangeDuck?: (index: number, patch: Partial<Duck>) => void;
  onRemoveDuck?: (index: number) => void;
}

function renderHeader(track: Track, routing: Routing = {}, handlers: { onRename?: (name: string) => void; onMoveToGroup?: (groupId: number) => void } = {}) {
  return render(() => (
    <TrackHeader
      track={track}
      index={0} isLast trackColor="#66d9b4" selected={false} selectedCount={0} height={100} width={207}
      recordArmed={false}
      onSelect={noop} onBulkRemove={noop} onBulkDuplicate={noop} onRename={handlers.onRename ?? noop} onChangeInstrument={noop}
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
      onMoveToGroup={handlers.onMoveToGroup}
      buses={routing.buses} ducks={routing.ducks} onOpenBusEffects={routing.onOpenBusEffects}
      tracks={routing.tracks} padsOf={routing.padsOf} onAddDuck={routing.onAddDuck} onChangeDuck={routing.onChangeDuck} onRemoveDuck={routing.onRemoveDuck}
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
    fireEvent.click(screen.getByRole("button", { name: "Open the effects of another bus that Pad feeds" }));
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

/** The clickable row of the open menu with `label`, in the menu or one of
 *  its submenus. */
function menuRow(label: string) {
  return findMenuItem(contextMenu()?.items ?? [], label);
}

/** The labels of the open menu's own rows, without the rows of its submenus. */
function topLabels() {
  return (contextMenu()?.items ?? []).flatMap((entry) =>
    entry.type === "item" || entry.type === "submenu" || entry.type === "swatches" ? [entry.label] : []);
}

describe("track actions menu", () => {
  const pad: Track = {
    id: 3, name: "Pad", instrument: "saw()", clips: [{ id: 1, start_bars: 0, length_bars: 4, notes: [] }],
    effects: [{ kind: "reverb", params: [0.5, 0.5, 0.3] }],
  };

  it("keeps the common actions in the menu and the rest in submenus", () => {
    renderHeader(pad);
    fireEvent.click(screen.getByRole("button", { name: "track actions for Pad" }));
    expect(topLabels()).toEqual([
      "Rename…", "Duplicate track", "Group track", "Move up", "Move down",
      "Mute", "Solo",
      "Colour", "More colours",
      "Sound", "Effects", "Clips", "Automation", "Timing and pitch", "More track options",
      "Remove track",
    ]);
    expect(menuRow("Edit sound…")).toBeDefined();
    expect(menuRow("Clear 1 clip")).toBeDefined();
    expect(menuRow("Set track delay…")).toBeDefined();
    expect(menuRow("Insert track above")).toBeDefined();
  });

  it("moves the track into a group from the menu", () => {
    const onMoveToGroup = vi.fn();
    const drums: Track = { id: 10, name: "Drums", instrument: "", clips: [], is_group: true };
    renderHeader(pad, { tracks: [drums, pad] }, { onMoveToGroup });
    fireEvent.click(screen.getByRole("button", { name: "track actions for Pad" }));
    menuRow("Drums")!.onSelect();
    expect(onMoveToGroup).toHaveBeenCalledWith(10);
  });

  it("renames the track from the menu", async () => {
    const onRename = vi.fn();
    renderHeader(pad, {}, { onRename });
    fireEvent.click(screen.getByRole("button", { name: "track actions for Pad" }));
    menuRow("Rename…")!.onSelect();
    expect(choiceDialog()?.request).toMatchObject({ kind: "text", value: "Pad" });
    closeChoiceDialog("Warm pad");
    await vi.waitFor(() => expect(onRename).toHaveBeenCalledWith("Warm pad"));
  });
});

describe("ducking a track from its header", () => {
  const kick: Track = { id: 1, name: "Kick", instrument: "kick()", clips: [] };
  const pad: Track = { id: 3, name: "Pad", instrument: "saw()", clips: [] };
  const folder: Track = { id: 9, name: "Drums", instrument: "", clips: [], is_group: true };

  it("picks the track that makes this one quieter from a second menu", () => {
    const onAddDuck = vi.fn();
    renderHeader(pad, { tracks: [kick, pad, folder], ducks: [], onAddDuck, onChangeDuck: vi.fn() });
    fireEvent.click(screen.getByRole("button", { name: "track actions for Pad" }));
    menuRow("Duck when another track plays…")!.onSelect();
    // The second menu lists the other tracks, not the track itself or a folder.
    expect(menuRow("Pad plays")).toBeUndefined();
    expect(menuRow("Drums plays")).toBeUndefined();
    menuRow("Kick plays")!.onSelect();
    expect(onAddDuck).toHaveBeenCalledWith(1);
  });

  describe("with a kit on another track", () => {
    const kitText = 'kit {\n  C2: pad("Kick", kick(0.72)),\n  F#2: pad("Closed hat", hat(0.035)),\n}';
    const drums: Track = { id: 4, name: "Drums", instrument: kitText, clips: [] };
    const padsOf: PadsOf = (t) => parseKit(t.instrument)?.pads ?? [];

    it("lists the kit's pads under its track and suggests the kick pad first", () => {
      const onAddDuck = vi.fn();
      renderHeader(pad, { tracks: [kick, drums, pad], ducks: [], onAddDuck, padsOf, onChangeDuck: vi.fn() });
      fireEvent.click(screen.getByRole("button", { name: "track actions for Pad" }));
      menuRow("Duck when another track plays…")!.onSelect();
      const rows = contextMenu()!.items.flatMap((item) => (item.type === "item" ? [item.label] : []));
      expect(rows).toEqual([
        "Pad gets quieter while…",
        "Drums ▸ Kick plays",
        "Kick plays",
        "Drums plays",
        "Drums ▸ Kick plays",
        "Drums ▸ Closed hat plays",
      ]);
      const suggested = contextMenu()!.items.find((item) => item.type === "item" && item.hint === "Suggested");
      expect(suggested && suggested.type === "item" && suggested.label).toBe("Drums ▸ Kick plays");
      menuRow("Drums ▸ Closed hat plays")!.onSelect();
      expect(onAddDuck).toHaveBeenCalledWith(4, 42);
    });

    it("picks the whole kit track as before", () => {
      const onAddDuck = vi.fn();
      renderHeader(pad, { tracks: [drums, pad], ducks: [], onAddDuck, padsOf, onChangeDuck: vi.fn() });
      fireEvent.click(screen.getByRole("button", { name: "track actions for Pad" }));
      menuRow("Duck when another track plays…")!.onSelect();
      menuRow("Drums plays")!.onSelect();
      expect(onAddDuck).toHaveBeenCalledWith(4);
    });

    it("offers no suggestion and no second duck once the kick pad ducks this track", () => {
      const ducks: Duck[] = [{ trigger: "t_4", trigger_pad: 36, target: "t_3", amount_db: -6 }];
      renderHeader(pad, { tracks: [drums, pad], ducks, onAddDuck: vi.fn(), padsOf, onChangeDuck: vi.fn() });
      fireEvent.click(screen.getByRole("button", { name: "track actions for Pad" }));
      menuRow("Duck when another track plays…")!.onSelect();
      expect(contextMenu()!.items.some((item) => item.type === "item" && item.hint === "Suggested")).toBe(false);
      expect(menuRow("Drums ▸ Kick plays")?.disabled).toBe(true);
      expect(menuRow("Drums plays")?.disabled).toBeFalsy();
    });

    it("shows a duck on the kick pad as a chip with the track and the pad", () => {
      const ducks: Duck[] = [{ trigger: "t_4", trigger_pad: 36, target: "t_3", amount_db: -6 }];
      renderHeader(pad, { tracks: [drums, pad], ducks, padsOf, onChangeDuck: vi.fn() });
      expect(screen.getByRole("button", { name: "ducked by Drums · Kick −6 dB. Open the duck settings." })).not.toBeNull();
    });
  });

  it("offers no second duck from a track that already ducks this one", () => {
    renderHeader(pad, { tracks: [kick, pad], ducks: [{ trigger: "t_1", target: "t_3", amount_db: -8 }], onAddDuck: vi.fn(), onChangeDuck: vi.fn() });
    fireEvent.click(screen.getByRole("button", { name: "track actions for Pad" }));
    menuRow("Duck when another track plays…")!.onSelect();
    expect(menuRow("Kick plays")?.disabled).toBe(true);
  });

  it("shows a duck that targets the track directly as a chip in words", () => {
    renderHeader(pad, { tracks: [kick, pad], ducks: [{ trigger: "t_1", target: "t_3", amount_db: -8 }], onChangeDuck: vi.fn() });
    const chip = screen.getByRole("button", { name: "ducked by Kick −8 dB. Open the duck settings." });
    // The duck icon stands for "ducked by" where the header has little room.
    expect(chip.textContent).toBe("Kick−8");
  });

  it("shows no duck chip on the track that triggers the duck", () => {
    renderHeader(kick, { tracks: [kick, pad], ducks: [{ trigger: "t_1", target: "t_3", amount_db: -8 }], onChangeDuck: vi.fn() });
    expect(document.querySelector("[data-track-duck]")).toBeNull();
  });

  it("sets the amount, attack and release, and removes the duck, from the chip's popover", () => {
    const onChangeDuck = vi.fn();
    const onRemoveDuck = vi.fn();
    const ducks: Duck[] = [
      { trigger: "kick_bus", target: "pad_bus", amount_db: -8 },
      { trigger: "t_1", target: "t_3", amount_db: -8, attack_ms: 5, release_ms: 150 },
    ];
    renderHeader(pad, { tracks: [kick, pad], ducks, onChangeDuck, onRemoveDuck });
    fireEvent.click(screen.getByRole("button", { name: /^ducked by Kick/ }));
    const popover = screen.getByRole("dialog", { name: "Duck from Kick" });
    expect(popover.textContent).toContain("While Kick plays, Pad gets quieter.");

    const amount = screen.getByRole("spinbutton", { name: "Amount of the duck from Kick, in dB" }) as HTMLInputElement;
    expect(amount.value).toBe("-8");
    amount.value = "-12";
    fireEvent.change(amount);
    expect(onChangeDuck).toHaveBeenLastCalledWith(1, { amount_db: -12 });

    const release = screen.getByRole("spinbutton", { name: "Release of the duck from Kick, in ms" }) as HTMLInputElement;
    release.value = "220";
    fireEvent.change(release);
    expect(onChangeDuck).toHaveBeenLastCalledWith(1, { release_ms: 220 });

    const attack = screen.getByRole("spinbutton", { name: "Attack of the duck from Kick, in ms" }) as HTMLInputElement;
    attack.value = "-3";
    fireEvent.change(attack);
    expect(onChangeDuck).not.toHaveBeenCalledWith(1, { attack_ms: -3 });

    fireEvent.click(screen.getByRole("button", { name: "Remove duck" }));
    expect(onRemoveDuck).toHaveBeenCalledWith(1);
    expect(screen.queryByRole("dialog", { name: "Duck from Kick" })).toBeNull();
  });
});
