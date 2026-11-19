// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { AutoPoint, Track } from "../types";
import Clip from "./Clip";
import EffectRack from "./EffectRack";
import GroupHeader from "./GroupHeader";
import MotionPanel from "./MotionPanel";
import TrackHeader from "./TrackHeader";

Element.prototype.scrollIntoView = vi.fn();

afterEach(cleanup);

describe("effect rack row buttons", () => {
  it("names the replace, reset, remove and automate buttons after the effect and parameter", () => {
    const automate = vi.fn();
    render(() => <EffectRack trackName="Lead" trackColor="#fff" effects={[{ kind: "lpf", params: [1000, 0.4] }]}
      onChangeParams={() => {}} onChangeChain={() => {}} onAutomateParam={automate} onClose={() => {}} />);

    for (const name of ["Replace Low-pass filter", "Reset Low-pass filter", "Remove Low-pass filter"]) {
      expect(screen.getByRole("button", { name })).not.toBeNull();
    }
    fireEvent.click(screen.getByRole("button", { name: "Automate cutoff" }));
    expect(automate).toHaveBeenCalledWith(0, 0);
  });

  it("says Show curve for a parameter that already has one", () => {
    const points: AutoPoint[] = [{ beat: 0, value: 200 }, { beat: 4, value: 4000 }];
    render(() => <EffectRack trackName="Lead" trackColor="#fff" effects={[{ kind: "lpf", params: [1000, 0.4], param_automation: { 0: points } }]}
      onChangeParams={() => {}} onChangeChain={() => {}} onAutomateParam={() => {}} onClose={() => {}} />);

    expect(screen.getByRole("button", { name: "Show cutoff curve" })).not.toBeNull();
  });
});

describe("track header status icons", () => {
  it("names the delay, sample, lock and notes marks instead of showing bare dots and emoji", () => {
    const noop = () => {};
    const track: Track = { id: 1, name: "Lead", instrument: 'file("kick.wav")', clips: [], locked: true, delay_beats: 0.5, notes: "Double the chorus" };
    render(() => (
      <TrackHeader
        track={track}
        index={0} isLast trackColor="#66d9b4" selected={false} selectedCount={0} height={100} width={240}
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
      />
    ));

    expect(screen.getByRole("img", { name: "Track delay 250 ms" })).not.toBeNull();
    expect(screen.getByRole("img", { name: "Sample kick.wav" })).not.toBeNull();
    expect(screen.getByRole("img", { name: "Track locked" })).not.toBeNull();
    expect(screen.getByRole("img", { name: "Track notes" })).not.toBeNull();
    expect(document.body.textContent).not.toMatch(/🔒|🎵/);
  });
});

describe("group header", () => {
  it("names its show and hide members button after the group", () => {
    const toggle = vi.fn();
    const noop = () => {};
    render(() => <GroupHeader track={{ id: 3, name: "Drums", instrument: "", clips: [], is_group: true }} color="#fff" width={240} height={28}
      childCount={2} selected={false} onSelect={noop} onToggleCollapse={toggle} onRename={noop} onToggleMute={noop} onToggleSolo={noop}
      onChangeVolume={noop} onChangeColor={noop} onUngroup={noop} onAddTrack={noop} onRemove={noop} />);

    fireEvent.click(screen.getByRole("button", { name: "Hide tracks in Drums" }));
    expect(toggle).toHaveBeenCalledOnce();
    expect(document.body.textContent).not.toMatch(/▶|▼/);
  });
});

describe("clip comment badge", () => {
  it("names the comment mark instead of showing a bare dot", () => {
    render(() => <Clip beatsPerBar={4} pixelsPerBeat={32} trackHeight={88} trackColor="#c89b56" snapBars={0.25}
      clip={{ id: 1, start_bars: 0, length_bars: 2, notes: [], comment: "Louder here" }} />);

    expect(screen.getByRole("img", { name: "Clip comment" })).not.toBeNull();
  });
});

describe("motion panel parameter buttons", () => {
  it("says a parameter is automated in its name, not only with a dot", () => {
    const points: AutoPoint[] = [{ beat: 0, value: 0 }, { beat: 8, value: 0.4 }];
    render(() => <MotionPanel track={{ id: 5, name: "Lead", instrument: "saw(@pitch)", clips: [], effects: [{ kind: "tremolo", params: [4, 0.5, 1], enabled: true, param_automation: { 1: points } }] }}
      notes={[]} scopeLabel="Selected clips" phraseStart={0} phraseEnd={8} songBeats={16} beatsPerBar={4} bpm={120} trackColor="#5b9dff"
      onChangeEffects={vi.fn()} onTransformNotes={vi.fn()} onBeginEdit={vi.fn()} onClose={vi.fn()} onShowAutomation={vi.fn()} />);

    expect(screen.getByRole("button", { name: "Edit Depth automation, automated" })).not.toBeNull();
    expect(document.body.textContent).not.toContain("•");
  });
});
