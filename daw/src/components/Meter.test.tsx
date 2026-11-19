// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, describe, expect, it } from "vitest";
import Meter from "./Meter";

afterEach(cleanup);

const dbToGain = (db: number) => 10 ** (db / 20);

function setup(initial: { l: number; r: number }, showPeak?: boolean) {
  const [level, setLevel] = createSignal(initial);
  render(() => <Meter l={level().l} r={level().r} showPeak={showPeak} />);
  return { setLevel };
}

describe("Meter", () => {
  it("labels the two bars L and R and reads each in dB", () => {
    setup({ l: dbToGain(-12), r: dbToGain(-6) });
    const left = screen.getByRole("meter", { name: "L" });
    const right = screen.getByRole("meter", { name: "R" });
    expect(left.getAttribute("aria-valuetext")).toBe("−12.0 dB");
    expect(right.getAttribute("aria-valuetext")).toBe("−6.0 dB");
    expect(screen.getByText("L")).toBeTruthy();
    expect(screen.getByText("R")).toBeTruthy();
  });

  it("is a group named after the master peak", () => {
    setup({ l: dbToGain(-12), r: dbToGain(-6) });
    expect(screen.getByRole("group", { name: "Master level, peak −6.0 dB" })).toBeTruthy();
  });

  it("shows the louder channel's peak in dB", () => {
    setup({ l: dbToGain(-12), r: dbToGain(-6) }, true);
    expect(screen.getByTitle("Master peak level").textContent).toBe("−6.0 dB");
  });

  it("hides the peak readout when asked to", () => {
    setup({ l: dbToGain(-12), r: dbToGain(-6) }, false);
    expect(screen.queryByTitle("Master peak level")).toBeNull();
  });

  it("shows no clip light below full scale", () => {
    setup({ l: dbToGain(-0.5), r: dbToGain(-1) });
    expect(screen.queryByRole("button", { name: "Clipped. Click to reset" })).toBeNull();
  });

  it("keeps the clip light on after the level drops, until it is clicked", () => {
    const { setLevel } = setup({ l: 0.2, r: 0.2 });
    setLevel({ l: 1, r: 0.4 });
    setLevel({ l: 0.1, r: 0.1 });
    const clip = screen.getByRole("button", { name: "Clipped. Click to reset" });

    fireEvent.click(clip);
    expect(screen.queryByRole("button", { name: "Clipped. Click to reset" })).toBeNull();
  });

  it("lights again on the next clip after a reset", () => {
    const { setLevel } = setup({ l: 0, r: 1 });
    fireEvent.click(screen.getByRole("button", { name: "Clipped. Click to reset" }));
    setLevel({ l: 0, r: 0.5 });
    setLevel({ l: 0, r: 1 });
    expect(screen.getByRole("button", { name: "Clipped. Click to reset" })).toBeTruthy();
  });
});
