// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import TrackMixPad from "./TrackMixPad";

afterEach(cleanup);

function pointer(type: "pointerdown" | "pointermove" | "pointerup", x: number, y: number, pointerId = 4) {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: y });
  Object.defineProperty(event, "pointerId", { value: pointerId });
  Object.defineProperty(event, "button", { value: 0 });
  return event;
}

function setup(volumeAutomated = false, panAutomated = false) {
  const onBeginEdit = vi.fn();
  const onAutomate = vi.fn();
  const onChangeVolume = vi.fn();
  const onChangePan = vi.fn();
  render(() => <TrackMixPad trackName="Lead" volume={0.75} pan={0} volumeAutomated={volumeAutomated} panAutomated={panAutomated}
    onBeginEdit={onBeginEdit} onAutomate={onAutomate} onChangeVolume={onChangeVolume} onChangePan={onChangePan} />);
  const pad = screen.getByRole("group", { name: "Mix position for Lead" }).firstElementChild as HTMLDivElement;
  Object.assign(pad, {
    getBoundingClientRect: () => ({ left: 0, top: 0, width: 100, height: 20 }),
    setPointerCapture: vi.fn(), hasPointerCapture: () => true, releasePointerCapture: vi.fn(),
  });
  return { pad, onBeginEdit, onAutomate, onChangeVolume, onChangePan };
}

describe("TrackMixPad", () => {
  it("maps a captured two-axis drag without jumping on press", () => {
    const { pad, onBeginEdit, onChangeVolume, onChangePan } = setup();
    pad.dispatchEvent(pointer("pointerdown", 50, 10));
    expect(onBeginEdit).toHaveBeenCalledOnce();
    expect(onChangeVolume).not.toHaveBeenCalled();
    expect(onChangePan).not.toHaveBeenCalled();

    window.dispatchEvent(pointer("pointermove", 70, 2));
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
    expect((screen.getByRole("slider", { name: "Volume for Lead" }) as HTMLInputElement).disabled).toBe(true);
    expect((screen.getByRole("slider", { name: "Pan for Lead" }) as HTMLInputElement).disabled).toBe(false);
  });

  it("keeps separate keyboard controls and resets editable axes", async () => {
    const { pad, onBeginEdit, onAutomate, onChangeVolume, onChangePan } = setup();
    await fireEvent.input(screen.getByRole("slider", { name: "Volume for Lead" }), { target: { value: "1.2" } });
    await fireEvent.input(screen.getByRole("slider", { name: "Pan for Lead" }), { target: { value: "-0.4" } });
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
