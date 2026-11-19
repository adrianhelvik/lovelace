// @vitest-environment jsdom
import { fireEvent, render, screen } from "@solidjs/testing-library";
import { describe, expect, it, vi } from "vitest";

import TrackHeader from "./components/TrackHeader";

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
