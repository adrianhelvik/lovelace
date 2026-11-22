// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";

import MasterOutputPopover from "./components/MasterOutputPopover";
import TransportOptionsPopover from "./components/TransportOptionsPopover";

afterEach(cleanup);

describe("progressively disclosed transport controls", () => {
  it("keeps every loop and playback action reachable from transport options", async () => {
    const onSetLoop = vi.fn();
    const onChangeMetronomeVolume = vi.fn();
    const onToggleFollowPlayhead = vi.fn();
    const onToggleAutomationWrite = vi.fn();

    render(() => (
      <TransportOptionsPopover
        state="stopped"
        positionBeats={5}
        totalBeats={32}
        beatsPerBar={4}
        bpm={120}
        loopRegion={[4, 12]}
        metronomeVolume={0.5}
        followPlayhead={true}
        automationWrite={false}
        swing={0}
        onSetLoop={onSetLoop}
        onClearLoop={() => {}}
        onChangeMetronomeVolume={onChangeMetronomeVolume}
        onToggleFollowPlayhead={onToggleFollowPlayhead}
        onToggleAutomationWrite={onToggleAutomationWrite}
        onChangeSwing={() => {}}
        onChangeBpm={() => {}}
      />
    ));

    await fireEvent.click(screen.getByRole("button", { name: "transport options" }));

    await fireEvent.click(screen.getByRole("button", { name: "This bar" }));
    expect(onSetLoop).toHaveBeenLastCalledWith(4, 8);

    await fireEvent.click(screen.getByRole("button", { name: "Double" }));
    expect(onSetLoop).toHaveBeenLastCalledWith(4, 20);

    await fireEvent.input(screen.getByRole("slider", { name: "metronome level" }), {
      target: { value: "0.75" },
    });
    expect(onChangeMetronomeVolume).toHaveBeenCalledWith(0.75);

    await fireEvent.click(screen.getByRole("button", { name: /follow playhead/i }));
    await fireEvent.click(screen.getByRole("button", { name: /write automation/i }));
    expect(onToggleFollowPlayhead).toHaveBeenCalledOnce();
    expect(onToggleAutomationWrite).toHaveBeenCalledOnce();

    await fireEvent.keyDown(document.body, { key: "Escape" });
    expect(screen.queryByRole("heading", { name: "Loop region" })).toBeNull();
  });

  it("keeps master safety and balance controls one popover away", async () => {
    const onChangeVolume = vi.fn();
    const onChangePan = vi.fn();
    const onToggleMute = vi.fn();

    render(() => (
      <MasterOutputPopover
        volume={0.8}
        volumeAutomated={false}
        pan={-0.25}
        panAutomated={false}
        muted={false}
        onChangeVolume={onChangeVolume}
        onChangePan={onChangePan}
        onToggleMute={onToggleMute}
      />
    ));

    expect(screen.getByRole("button", { name: "master output controls" }).textContent).toContain(
      "Master −1.9 dB · L25",
    );
    await fireEvent.click(screen.getByRole("button", { name: "master output controls" }));

    await fireEvent.input(screen.getByRole("slider", { name: "master volume" }), {
      target: { value: "0.9" },
    });
    await fireEvent.dblClick(screen.getByRole("slider", { name: "master pan" }));
    await fireEvent.click(screen.getByRole("button", { name: "Mute" }));

    expect(onChangeVolume).toHaveBeenCalledWith(0.9);
    expect(onChangePan).toHaveBeenCalledWith(0);
    expect(onToggleMute).toHaveBeenCalledOnce();
  });

  it("uses the strips' pan slider for the master pan, and opens its curve", async () => {
    const onChangePan = vi.fn();
    const onAutomatePan = vi.fn();
    render(() => (
      <MasterOutputPopover
        volume={1} volumeAutomated={false} pan={-0.25} panAutomated={false} muted={false}
        onChangeVolume={() => {}} onChangePan={onChangePan} onToggleMute={() => {}} onAutomatePan={onAutomatePan}
      />
    ));
    await fireEvent.click(screen.getByRole("button", { name: "master output controls" }));
    const pan = screen.getByRole("slider", { name: "master pan" });
    expect(pan.tagName).not.toBe("INPUT");
    await fireEvent.contextMenu(pan);
    expect(onChangePan).not.toHaveBeenCalled();
    await fireEvent.click(screen.getByRole("button", { name: "Automate master pan" }));
    expect(onAutomatePan).toHaveBeenCalledOnce();
  });

  it("opens the master's effects from a button that shows how many there are", async () => {
    const onOpenEffects = vi.fn();
    render(() => (
      <MasterOutputPopover
        volume={1} volumeAutomated={false} pan={0} panAutomated={false} muted={false}
        onChangeVolume={() => {}} onChangePan={() => {}} onToggleMute={() => {}}
        effectCount={2} onOpenEffects={onOpenEffects}
      />
    ));
    await fireEvent.click(screen.getByRole("button", { name: "master output controls" }));
    expect(screen.queryByText(/continuous balancing/)).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Effects (2)" }));
    expect(onOpenEffects).toHaveBeenCalledOnce();
    expect(screen.queryByRole("slider", { name: "master volume" })).toBeNull();
  });
});
