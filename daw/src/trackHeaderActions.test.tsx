// @vitest-environment jsdom
import { fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup } from "@solidjs/testing-library";

import TrackHeader from "./components/TrackHeader";

afterEach(cleanup);

function renderHeader(track: Partial<Parameters<typeof TrackHeader>[0]["track"]>, extra: { recordArmed?: boolean; height?: number } = {}) {
  const noop = () => {};
  const calls = { mute: vi.fn(), solo: vi.fn(), arm: vi.fn() };
  render(() => (
    <TrackHeader
      track={{ id: 1, name: "Lead", instrument: "sine(@pitch)", clips: [], ...track }}
      index={0} isLast trackColor="#66d9b4" selected={false} selectedCount={0} height={extra.height ?? 100} width={208}
      recordArmed={extra.recordArmed ?? false}
      onSelect={noop} onBulkRemove={noop} onBulkDuplicate={noop} onRename={noop} onChangeInstrument={noop}
      onToggleMute={calls.mute} onToggleSolo={calls.solo} onToggleSoloDefeat={noop} onToggleFxBypass={noop}
      onOpenLibrary={noop} onLoadSample={noop} onAddAudioClip={noop} onToggleRecordArm={calls.arm} onOpenEffectRack={noop}
      onChangeVolume={noop} onChangePan={noop} onChangeTranspose={noop} onChangeColor={noop} onToggleCollapse={noop}
      onResize={noop} onToggleLock={noop} onToggleDrumView={noop} onMoveUp={noop} onMoveDown={noop} onDuplicate={noop}
      onInsertAbove={noop} onInsertBelow={noop} onIsolate={noop} onBounceTrack={noop} onRemove={noop}
      onGroup={noop} onRemoveFromGroup={noop} depth={0} onSetAutomationView={noop} bpm={120} onChangeDelay={noop}
      onChangeSwing={noop} sessionSwing={0} onDropInstrument={noop} onDropEffect={noop} onDropEffectChain={noop}
      onSaveAsPreset={noop} onSaveChainAsPreset={noop} userEffectChains={[]} onAppendEffectChain={noop} onResetTrack={noop}
      onSelectAllClipsOnTrack={noop} mutedClipCount={0} onUnmuteAllClipsOnTrack={noop} onClearAllClipsOnTrack={noop}
      onDuplicateAsTemplate={noop} trackNumber={1} onChangeNotes={noop} onChangeIcon={noop}
    />
  ));
  return calls;
}

describe("a collapsed track", () => {
  it("shows mute and solo in its single row", async () => {
    const calls = renderHeader({ collapsed: true }, { height: 28 });
    const row = screen.getByRole("button", { name: "track actions for Lead" }).parentElement!;
    const mute = screen.getByRole("button", { name: "mute track Lead" });
    const solo = screen.getByRole("button", { name: "solo track Lead" });
    expect(row.contains(mute)).toBe(true);
    expect(row.contains(solo)).toBe(true);
    await fireEvent.click(mute);
    await fireEvent.click(solo, { altKey: true });
    expect(calls.mute).toHaveBeenCalledOnce();
    expect(calls.solo).toHaveBeenCalledWith(true);
  });

  it("drops the clipped second row, so nothing hidden takes keyboard focus", () => {
    renderHeader({ collapsed: true }, { height: 28 });
    expect(screen.queryByRole("button", { name: /instrument for Lead/ })).toBeNull();
  });

  it("shows the record arm only while the track is armed", () => {
    renderHeader({ collapsed: true }, { height: 28 });
    expect(screen.queryByRole("button", { name: /track Lead for recording/ })).toBeNull();
    cleanup();
    renderHeader({ collapsed: true }, { height: 28, recordArmed: true });
    const row = screen.getByRole("button", { name: "track actions for Lead" }).parentElement!;
    expect(row.contains(screen.getByRole("button", { name: "Disarm track Lead for recording" }))).toBe(true);
  });
});

describe("track audibility controls", () => {
  it("preserves Alt-click as the exclusive-solo gesture", async () => {
    const onToggleSolo = vi.fn();
    const noop = () => {};

    render(() => (
      <TrackHeader
        track={{ id: 1, name: "Lead", instrument: "sine(@pitch)", clips: [] }}
        index={0} isLast trackColor="#66d9b4" selected={false} selectedCount={0} height={100} width={240}
        recordArmed={false}
        onSelect={noop} onBulkRemove={noop} onBulkDuplicate={noop} onRename={noop} onChangeInstrument={noop}
        onToggleMute={noop} onToggleSolo={onToggleSolo} onToggleSoloDefeat={noop} onToggleFxBypass={noop}
        onOpenLibrary={noop} onLoadSample={noop} onAddAudioClip={noop} onToggleRecordArm={noop} onOpenEffectRack={noop}
        onChangeVolume={noop} onChangePan={noop} onChangeTranspose={noop} onChangeColor={noop} onToggleCollapse={noop}
        onResize={noop} onToggleLock={noop} onToggleDrumView={noop} onMoveUp={noop} onMoveDown={noop} onDuplicate={noop}
        onInsertAbove={noop} onInsertBelow={noop} onIsolate={noop} onBounceTrack={noop} onRemove={noop}
        onGroup={noop} onRemoveFromGroup={noop} depth={0} onSetAutomationView={noop} bpm={120} onChangeDelay={noop}
        onChangeSwing={noop} sessionSwing={0} onDropInstrument={noop} onDropEffect={noop} onDropEffectChain={noop}
        onSaveAsPreset={noop} onSaveChainAsPreset={noop} userEffectChains={[]} onAppendEffectChain={noop} onResetTrack={noop}
        onSelectAllClipsOnTrack={noop} mutedClipCount={0} onUnmuteAllClipsOnTrack={noop} onClearAllClipsOnTrack={noop}
        onDuplicateAsTemplate={noop} trackNumber={1} onChangeNotes={noop} onChangeIcon={noop}
      />
    ));

    await fireEvent.click(screen.getByRole("button", { name: "solo track Lead" }), {
      altKey: true,
    });

    expect(onToggleSolo).toHaveBeenCalledWith(true);
  });
});
