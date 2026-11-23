// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import { closeContextMenu, contextMenu } from "../contextMenu";
import TrackMixControls from "./TrackMixControls";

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
  render(() => <TrackMixControls trackName="Lead" volume={0.75} pan={extra.pan ?? 0} volumeAutomated={volumeAutomated} panAutomated={panAutomated}
    automationView={extra.automationView}
    onBeginEdit={onBeginEdit} onAutomate={onAutomate} onChangeVolume={onChangeVolume} onChangePan={onChangePan} />);
  const group = screen.getByRole("group", { name: "Volume and pan for Lead" });
  const control = (name: "volume" | "pan") => {
    const element = group.querySelector<HTMLElement>(`[data-control="${name}"]`)!;
    Object.assign(element, {
      getBoundingClientRect: () => ({ left: 0, top: 0, width: 150, height: 16 }),
      setPointerCapture: vi.fn(), hasPointerCapture: () => true, releasePointerCapture: vi.fn(),
    });
    return element;
  };
  return { group, fader: control("volume"), knob: control("pan"), onBeginEdit, onAutomate, onChangeVolume, onChangePan };
}

describe("TrackMixControls dragging", () => {
  it("moves the volume from where it was by the distance the fader is dragged", () => {
    const { fader, onChangeVolume, onChangePan, onBeginEdit } = setup();
    fader.dispatchEvent(pointer("pointerdown", 50, 8));
    window.dispatchEvent(pointer("pointermove", 80, 30));
    window.dispatchEvent(pointer("pointerup", 80, 30));
    // 30 px of a 150 px fader is a fifth of its range of 1.5.
    expect(onChangeVolume).toHaveBeenLastCalledWith(expect.closeTo(1.05, 5));
    expect(onChangePan).not.toHaveBeenCalled();
    expect(onBeginEdit).toHaveBeenCalledOnce();
  });

  it("turns the pan right when the knob is dragged up", () => {
    const { knob, onChangePan, onChangeVolume } = setup();
    knob.dispatchEvent(pointer("pointerdown", 10, 50));
    window.dispatchEvent(pointer("pointermove", 10, 20));
    window.dispatchEvent(pointer("pointerup", 10, 20));
    expect(onChangePan).toHaveBeenLastCalledWith(0.3);
    expect(onChangeVolume).not.toHaveBeenCalled();
  });

  it("opens the curve instead of dragging a control a curve sets", () => {
    const { fader, onAutomate, onChangeVolume } = setup(true, false);
    fader.dispatchEvent(pointer("pointerdown", 50, 8));
    window.dispatchEvent(pointer("pointermove", 90, 8));
    expect(onChangeVolume).not.toHaveBeenCalled();
    expect(onAutomate).toHaveBeenCalledWith("volume");
  });

  it("resets each control on a double-click, and keeps separate keyboard controls", async () => {
    const { fader, knob, onChangeVolume, onChangePan } = setup(false, false, { pan: 0.4 });
    await fireEvent.dblClick(fader);
    expect(onChangeVolume).toHaveBeenLastCalledWith(1);
    await fireEvent.dblClick(knob);
    expect(onChangePan).toHaveBeenLastCalledWith(0);
    await fireEvent.input(screen.getByRole("slider", { name: "Lead volume" }), { target: { value: "0.5" } });
    expect(onChangeVolume).toHaveBeenLastCalledWith(0.5);
  });
});

describe("TrackMixControls right-click and readouts", () => {
  it("leaves right-click to the track menu instead of resetting", () => {
    const { fader, onChangeVolume, onChangePan } = setup();
    const event = new MouseEvent("contextmenu", { bubbles: true, cancelable: true });
    const parentMenu = vi.fn();
    fader.closest("[role=group]")!.parentElement!.addEventListener("contextmenu", parentMenu);
    fader.dispatchEvent(event);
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

describe("TrackMixControls curves", () => {
  it("says a curve sets the volume, with the curve's range", () => {
    render(() => <TrackMixControls trackName="Pad" volume={0.82} pan={0} volumeAutomated panAutomated={false}
      volumeCurveText="−5.2 to −1.7 dB" onAutomate={vi.fn()} onChangeVolume={vi.fn()} onChangePan={vi.fn()} />);
    const readout = screen.getByRole("button", { name: "Draw volume automation for Pad" });
    expect(readout.textContent).toBe("curve");
    expect(readout.title).toContain("−5.2 to −1.7 dB");
  });

  it("offers reset, a typed value and the curve for volume and pan on right-click", () => {
    const { onAutomate, onChangeVolume } = setup();
    fireEvent.contextMenu(screen.getByRole("group", { name: "Volume and pan for Lead" }));
    const labels = (contextMenu()?.items ?? []).flatMap((item) => (item.type === "item" ? [item.label] : []));
    expect(labels).toEqual(["Reset volume to 0 dB", "Type a volume…", "Automate volume", "Reset pan to centre", "Type a pan…", "Automate pan"]);
    expect(onChangeVolume).not.toHaveBeenCalled();
    const automate = contextMenu()!.items.find((item) => item.type === "item" && item.label === "Automate pan");
    if (automate?.type === "item") automate.onSelect();
    expect(onAutomate).toHaveBeenCalledWith("pan");
  });
});

describe("TrackMixControls automation button", () => {
  it("opens the list of every value of the track a curve can set", async () => {
    const open = vi.fn();
    render(() => <TrackMixControls trackName="Keys" volume={1} pan={0} volumeAutomated={false} panAutomated={false}
      onChangeVolume={vi.fn()} onChangePan={vi.fn()} onOpenCurves={open} hasCurves />);
    await fireEvent.click(screen.getByRole("button", { name: "Automation for Keys" }));
    expect(open).toHaveBeenCalledOnce();
  });
});
