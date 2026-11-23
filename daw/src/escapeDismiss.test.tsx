// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import type { JSX } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import BusesPanel from "./components/BusesPanel";
import GraphSynthPanel from "./components/GraphSynthPanel";
import InstrumentLibrary from "./components/InstrumentLibrary";
import MacroPanel from "./components/MacroPanel";
import MasterOutputPopover from "./components/MasterOutputPopover";
import PatternManager from "./components/PatternManager";
import PreservedPanel from "./components/PreservedPanel";
import ProjectInfoOverlay from "./components/ProjectInfoOverlay";
import SectionsPanel from "./components/SectionsPanel";
import ShortcutsOverlay from "./components/ShortcutsOverlay";
import TransportOptionsPopover from "./components/TransportOptionsPopover";
import { pushEscapeLayer } from "./escapeDismiss";
import type { Session, Track } from "./types";

const track: Track = { id: 1, name: "Piano 1", instrument: "sine(@pitch)", clips: [] };
const session: Session = { bpm: 120, time_signature: [4, 4], tracks: [track] };

/** The workspace Escape shortcuts in App: a window listener, registered before
 *  any overlay, that stops playback unless the key was already used. */
let workspaceActed: boolean[] = [];
const workspaceEscape = (event: KeyboardEvent) => {
  if (event.key === "Escape") workspaceActed.push(!event.defaultPrevented);
};

beforeEach(() => {
  workspaceActed = [];
  window.addEventListener("keydown", workspaceEscape);
});
afterEach(() => {
  cleanup();
  window.removeEventListener("keydown", workspaceEscape);
});

const pressEscape = () => fireEvent.keyDown(document.body, { key: "Escape" });

const overlays: Array<[string, (onClose: () => void) => JSX.Element]> = [
  ["ShortcutsOverlay", (onClose) => <ShortcutsOverlay onClose={onClose} />],
  ["ProjectInfoOverlay", (onClose) => (
    <ProjectInfoOverlay title="" author="" notes="" trackCount={1} clipCount={0} bpm={120}
      onChangeTitle={() => {}} onChangeAuthor={() => {}} onChangeNotes={() => {}} onClose={onClose} />
  )],
  ["SectionsPanel", (onClose) => <SectionsPanel session={session} onChange={() => {}} onClose={onClose} />],
  ["BusesPanel", (onClose) => (
    <BusesPanel session={session} onChangeBuses={() => {}} onRenameBus={() => {}} onRemoveBus={() => {}} onChangeMasterMix={() => {}} onEditBusFx={() => {}}
      onChangeTrackSends={() => {}} onChangeDucks={() => {}} onClose={onClose} />
  )],
  ["MacroPanel", (onClose) => (
    <MacroPanel track={track} trackColor="#fff" onChangeMacros={() => {}} onTurnMacro={() => {}} armed={false}
      learningIndex={null} onLearnCc={() => {}} onUnbindCc={() => {}} onClose={onClose} />
  )],
  ["GraphSynthPanel", (onClose) => <GraphSynthPanel session={session} onChange={() => {}} onClose={onClose} />],
  ["PatternManager", (onClose) => (
    <PatternManager patterns={[]} onClose={onClose} onRename={() => {}} onRemove={() => {}} onApply={() => {}} />
  )],
  ["PreservedPanel", (onClose) => <PreservedPanel session={session} onClose={onClose} />],
  ["InstrumentLibrary", (onClose) => (
    <InstrumentLibrary currentExpression="sine(@pitch)" trackName="Piano 1" trackColor="#fff"
      onSelect={() => {}} onTweakInstrument={() => {}} onClose={onClose} />
  )],
];

describe("Escape that closes an overlay", () => {
  it.each(overlays)("closes %s and does not reach the workspace shortcuts", async (_name, overlay) => {
    const onClose = vi.fn();
    render(() => overlay(onClose));

    await pressEscape();

    expect(onClose).toHaveBeenCalledOnce();
    expect(workspaceActed).toEqual([false]);
  });

  it("closes the transport options popover and does not reach the workspace shortcuts", async () => {
    render(() => (
      <TransportOptionsPopover state="playing" positionBeats={5} totalBeats={32} beatsPerBar={4} bpm={120}
        loopRegion={null} metronomeVolume={0.5} followPlayhead automationWrite={false} swing={0}
        onSetLoop={() => {}} onClearLoop={() => {}} onChangeMetronomeVolume={() => {}}
        onToggleFollowPlayhead={() => {}} onToggleAutomationWrite={() => {}} onChangeSwing={() => {}} onChangeBpm={() => {}} />
    ));
    await fireEvent.click(screen.getByRole("button", { name: "transport options" }));

    await pressEscape();

    expect(screen.queryByRole("heading", { name: "Loop region" })).toBeNull();
    expect(workspaceActed).toEqual([false]);
  });

  it("closes the master output popover and does not reach the workspace shortcuts", async () => {
    render(() => (
      <MasterOutputPopover volume={0.8} volumeAutomated={false} pan={0} panAutomated={false} muted={false}
        onChangeVolume={() => {}} onChangePan={() => {}} onToggleMute={() => {}} />
    ));
    const button = screen.getByRole("button", { name: "master output controls" });
    await fireEvent.click(button);
    expect(button.getAttribute("aria-expanded")).toBe("true");

    await pressEscape();

    expect(button.getAttribute("aria-expanded")).toBe("false");
    expect(workspaceActed).toEqual([false]);
  });

  it("leaves Escape to the workspace when a popover is closed", async () => {
    render(() => (
      <MasterOutputPopover volume={0.8} volumeAutomated={false} pan={0} panAutomated={false} muted={false}
        onChangeVolume={() => {}} onChangePan={() => {}} onToggleMute={() => {}} />
    ));

    await pressEscape();

    expect(workspaceActed).toEqual([true]);
  });

  it("closes only the newest of two open overlays", async () => {
    const outer = vi.fn();
    const inner = vi.fn();
    const removeOuter = pushEscapeLayer(outer);
    const removeInner = pushEscapeLayer(inner);

    await pressEscape();

    expect(inner).toHaveBeenCalledOnce();
    expect(outer).not.toHaveBeenCalled();
    removeInner();
    removeOuter();
  });
});
