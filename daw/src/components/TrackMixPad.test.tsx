// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import { closeContextMenu, contextMenu } from "../contextMenu";
import TrackMixPad from "./TrackMixPad";

afterEach(() => { closeContextMenu(); cleanup(); });

function pointer(type: "pointerdown" | "pointermove" | "pointerup", x: number, y: number, pointerId = 4, shiftKey = false) {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: y, shiftKey });
  Object.defineProperty(event, "pointerId", { value: pointerId });
  Object.defineProperty(event, "button", { value: 0 });
  return event;
}

function setup(volumeAutomated = false, panAutomated = false, extra: { pan?: number; automationView?: string } = {}) {
  const onBeginEdit = vi.fn();
  const onAutomate = vi.fn();
  const onChangeVolume = vi.fn();
  const onChangePan = vi.fn();
  render(() => <TrackMixPad trackName="Lead" volume={0.75} pan={extra.pan ?? 0} volumeAutomated={volumeAutomated} panAutomated={panAutomated}
    automationView={extra.automationView}
    onBeginEdit={onBeginEdit} onAutomate={onAutomate} onChangeVolume={onChangeVolume} onChangePan={onChangePan} />);
  const pad = screen.getByRole("group", { name: "Mix position for Lead" }).firstElementChild as HTMLDivElement;
  Object.assign(pad, {
    getBoundingClientRect: () => ({ left: 0, top: 0, width: 100, height: 20 }),
    setPointerCapture: vi.fn(), hasPointerCapture: () => true, releasePointerCapture: vi.fn(),
  });
  return { pad, onBeginEdit, onAutomate, onChangeVolume, onChangePan };
}

describe("TrackMixPad", () => {
  it("maps a captured two-axis drag with Shift without jumping on press", () => {
    const { pad, onBeginEdit, onChangeVolume, onChangePan } = setup();
    pad.dispatchEvent(pointer("pointerdown", 50, 10));
    expect(onBeginEdit).toHaveBeenCalledOnce();
    expect(onChangeVolume).not.toHaveBeenCalled();
    expect(onChangePan).not.toHaveBeenCalled();

    window.dispatchEvent(pointer("pointermove", 70, 2, 4, true));
    expect(onChangePan).toHaveBeenLastCalledWith(0.5);
    expect(onChangeVolume.mock.calls[onChangeVolume.mock.calls.length - 1]?.[0]).toBeCloseTo(1.1136);
    window.dispatchEvent(pointer("pointerup", 70, 2));
    window.dispatchEvent(pointer("pointermove", 100, 20));
    expect(onChangePan).toHaveBeenCalledTimes(1);
  });

  it("locks an automated axis while keeping the other axis live", () => {
    const { pad, onChangeVolume, onChangePan } = setup(true, false);
    pad.dispatchEvent(pointer("pointerdown", 50, 10));
    window.dispatchEvent(pointer("pointermove", 70, 2));
    window.dispatchEvent(pointer("pointerup", 70, 2));
    expect(onChangeVolume).not.toHaveBeenCalled();
    expect(onChangePan).toHaveBeenCalledWith(0.5);
    expect((screen.getByRole("slider", { name: "Lead volume" }) as HTMLInputElement).disabled).toBe(true);
    expect((screen.getByRole("slider", { name: "Lead pan" }) as HTMLInputElement).disabled).toBe(false);
  });

  it("keeps separate keyboard controls and resets editable axes", async () => {
    const { pad, onBeginEdit, onAutomate, onChangeVolume, onChangePan } = setup();
    await fireEvent.input(screen.getByRole("slider", { name: "Lead volume" }), { target: { value: "1.2" } });
    await fireEvent.input(screen.getByRole("slider", { name: "Lead pan" }), { target: { value: "-0.4" } });
    expect(onBeginEdit).toHaveBeenCalledTimes(2);
    expect(onChangeVolume).toHaveBeenCalledWith(1.2);
    expect(onChangePan).toHaveBeenCalledWith(-0.4);

    await fireEvent.dblClick(pad);
    expect(onBeginEdit).toHaveBeenCalledTimes(3);
    expect(onChangeVolume).toHaveBeenLastCalledWith(1);
    expect(onChangePan).toHaveBeenLastCalledWith(0);

    await fireEvent.click(screen.getByRole("button", { name: "Draw volume automation for Lead" }));
    await fireEvent.click(screen.getByRole("button", { name: "Draw pan automation for Lead" }));
    expect(onAutomate.mock.calls).toEqual([["volume"], ["pan"]]);
  });
});

describe("TrackMixPad axis lock", () => {
  it("changes only pan when the drag starts sideways", () => {
    const { pad, onChangeVolume, onChangePan } = setup();
    pad.dispatchEvent(pointer("pointerdown", 50, 10));
    window.dispatchEvent(pointer("pointermove", 60, 8));
    window.dispatchEvent(pointer("pointermove", 70, 2));
    window.dispatchEvent(pointer("pointerup", 70, 2));
    expect(onChangePan).toHaveBeenLastCalledWith(0.5);
    expect(onChangeVolume).not.toHaveBeenCalled();
  });

  it("changes only volume when the drag starts up or down", () => {
    const { pad, onChangeVolume, onChangePan } = setup();
    pad.dispatchEvent(pointer("pointerdown", 50, 10));
    window.dispatchEvent(pointer("pointermove", 52, 2));
    window.dispatchEvent(pointer("pointermove", 70, 2));
    window.dispatchEvent(pointer("pointerup", 70, 2));
    expect(onChangeVolume).toHaveBeenCalled();
    expect(onChangePan).not.toHaveBeenCalled();
  });
});

describe("TrackMixPad right-click and readouts", () => {
  it("leaves right-click to the track menu instead of resetting", () => {
    const { pad, onChangeVolume, onChangePan } = setup();
    const event = new MouseEvent("contextmenu", { bubbles: true, cancelable: true });
    const parentMenu = vi.fn();
    pad.closest("[role=group]")!.parentElement!.addEventListener("contextmenu", parentMenu);
    pad.dispatchEvent(event);
    expect(onChangeVolume).not.toHaveBeenCalled();
    expect(onChangePan).not.toHaveBeenCalled();
    expect(parentMenu).toHaveBeenCalledOnce();
  });

  it("shows a pan that rounds to zero as centre", () => {
    setup(false, false, { pan: 0.004 });
    expect(screen.getByRole("button", { name: /pan automation for Lead/ }).textContent).toBe("C");
  });

  it("shows which automation lane is open on its readout", () => {
    setup(false, false, { automationView: "volume" });
    expect(screen.getByRole("button", { name: /volume automation for Lead/ }).getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByRole("button", { name: /pan automation for Lead/ }).getAttribute("aria-pressed")).toBe("false");
  });
});

describe("TrackMixPad curves", () => {
  it("says a curve sets the volume, with the curve's range", () => {
    render(() => <TrackMixPad trackName="Pad" volume={0.82} pan={0} volumeAutomated panAutomated={false}
      volumeCurveText="−5.2 to −1.7 dB" onAutomate={vi.fn()} onChangeVolume={vi.fn()} onChangePan={vi.fn()} />);
    const readout = screen.getByRole("button", { name: "Draw volume automation for Pad" });
    expect(readout.textContent).toBe("curve");
    expect(readout.title).toContain("−5.2 to −1.7 dB");
  });

  it("offers reset, a typed value and the curve for volume and pan on right-click", () => {
    const { onAutomate, onChangeVolume } = setup();
    fireEvent.contextMenu(screen.getByRole("group", { name: "Mix position for Lead" }));
    const labels = (contextMenu()?.items ?? []).flatMap((item) => (item.type === "item" ? [item.label] : []));
    expect(labels).toEqual(["Reset volume to 0 dB", "Type a volume…", "Automate volume", "Reset pan to centre", "Type a pan…", "Automate pan"]);
    expect(onChangeVolume).not.toHaveBeenCalled();
    const automate = contextMenu()!.items.find((item) => item.type === "item" && item.label === "Automate pan");
    if (automate?.type === "item") automate.onSelect();
    expect(onAutomate).toHaveBeenCalledWith("pan");
  });
});
