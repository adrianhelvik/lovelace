// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Track } from "../types";
import Mixer from "./Mixer";

afterEach(cleanup);

const dbToGain = (db: number) => 10 ** (db / 20);

function setup(options: { volume?: number; masterVolume?: number; level?: { l: number; r: number } } = {}) {
  const bass: Track = { id: 7, name: "Bass", instrument: "sine", clips: [], volume: options.volume ?? 1 };
  const data: Record<string, unknown> = {
    tracks: [bass],
    trackColor: () => "#4ade80",
    masterVolume: options.masterVolume ?? 1,
    level: options.level ?? { l: 0, r: 0 },
    trackLevel: () => 0.5,
    anySolo: false,
    selectedTrackIds: new Set<number>(),
    masterPan: 0,
    masterPanAutomated: false,
    masterVolumeAutomated: false,
    allFxBypassed: false,
    allCollapsed: false,
    allLocked: false,
    masterFxCount: 0,
    masterFxBypass: false,
    masterMuted: false,
    masterFxAutomationCount: 0,
    masterEffects: [],
    masterAutomationView: undefined,
    userEffectChains: [],
  };
  const handlers = new Map<string, ReturnType<typeof vi.fn>>();
  const props = new Proxy(data, {
    get(target, key: string) {
      if (key in target) return target[key];
      if (!key.startsWith("on")) return undefined;
      if (!handlers.has(key)) handlers.set(key, vi.fn());
      return handlers.get(key);
    },
  });
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  render(() => <Mixer {...(props as any)} />);
  const handler = (name: string) => {
    if (!handlers.has(name)) handlers.set(name, vi.fn());
    return handlers.get(name)!;
  };
  return { handler };
}

/** The last value passed to a change handler; `arg` 1 skips the track id. */
function lastValue(fn: ReturnType<typeof vi.fn>, arg = 0): number {
  return fn.mock.calls[fn.mock.calls.length - 1]![arg] as number;
}

describe("Mixer fader keyboard control", () => {
  it("is a vertical slider named after the track, read in dB", () => {
    setup({ volume: dbToGain(-6) });
    const fader = screen.getByRole("slider", { name: "Bass volume" });
    expect(fader.tabIndex).toBe(0);
    expect(fader.getAttribute("aria-orientation")).toBe("vertical");
    expect(fader.getAttribute("aria-valuemin")).toBe("0");
    expect(fader.getAttribute("aria-valuemax")).toBe("1.5");
    expect(Number(fader.getAttribute("aria-valuenow"))).toBeCloseTo(dbToGain(-6));
    expect(fader.getAttribute("aria-valuetext")).toBe("−6.0 dB");
  });

  it("raises and lowers by 1 dB with the arrow keys", () => {
    const { handler } = setup({ volume: dbToGain(-6) });
    const onChangeVolume = handler("onChangeVolume");
    const fader = screen.getByRole("slider", { name: "Bass volume" });

    fireEvent.keyDown(fader, { key: "ArrowUp" });
    expect(onChangeVolume).toHaveBeenLastCalledWith(7, expect.closeTo(dbToGain(-5), 6));
    fireEvent.keyDown(fader, { key: "ArrowRight" });
    expect(onChangeVolume).toHaveBeenLastCalledWith(7, expect.closeTo(dbToGain(-5), 6));
    expect(onChangeVolume).toHaveBeenCalledTimes(2);
    fireEvent.keyDown(fader, { key: "ArrowDown" });
    expect(onChangeVolume).toHaveBeenLastCalledWith(7, expect.closeTo(dbToGain(-7), 6));
    fireEvent.keyDown(fader, { key: "ArrowLeft" });
    expect(onChangeVolume).toHaveBeenLastCalledWith(7, expect.closeTo(dbToGain(-7), 6));
    expect(onChangeVolume).toHaveBeenCalledTimes(4);
  });

  it("steps by 0.1 dB with Shift held", () => {
    const { handler } = setup({ volume: dbToGain(-6) });
    const onChangeVolume = handler("onChangeVolume");
    fireEvent.keyDown(screen.getByRole("slider", { name: "Bass volume" }), { key: "ArrowUp", shiftKey: true });
    expect(onChangeVolume).toHaveBeenLastCalledWith(7, expect.closeTo(dbToGain(-5.9), 6));
  });

  it("lands on 0 dB when stepping up from just below it", () => {
    const { handler } = setup({ volume: dbToGain(-0.4) });
    const onChangeVolume = handler("onChangeVolume");
    fireEvent.keyDown(screen.getByRole("slider", { name: "Bass volume" }), { key: "ArrowUp" });
    expect(onChangeVolume).toHaveBeenLastCalledWith(7, expect.closeTo(1, 6));
  });

  it("never steps above the maximum", () => {
    const { handler } = setup({ volume: 1.49 });
    const onChangeVolume = handler("onChangeVolume");
    fireEvent.keyDown(screen.getByRole("slider", { name: "Bass volume" }), { key: "ArrowUp" });
    expect(onChangeVolume).toHaveBeenLastCalledWith(7, 1.5);
  });

  it("goes to silence with Home and to the maximum with End", () => {
    const { handler } = setup({ volume: 1 });
    const onChangeVolume = handler("onChangeVolume");
    const fader = screen.getByRole("slider", { name: "Bass volume" });
    fireEvent.keyDown(fader, { key: "Home" });
    expect(onChangeVolume).toHaveBeenLastCalledWith(7, 0);
    fireEvent.keyDown(fader, { key: "End" });
    expect(onChangeVolume).toHaveBeenLastCalledWith(7, 1.5);
  });

  it("comes back up from silence with ArrowUp", () => {
    const { handler } = setup({ volume: 0 });
    const onChangeVolume = handler("onChangeVolume");
    fireEvent.keyDown(screen.getByRole("slider", { name: "Bass volume" }), { key: "ArrowUp" });
    expect(lastValue(onChangeVolume, 1)).toBeGreaterThan(0);
  });

  it("keeps the keys it handles away from app shortcuts and lets others through", () => {
    setup({ volume: 1 });
    const onWindowKey = vi.fn();
    window.addEventListener("keydown", onWindowKey);
    try {
      const fader = screen.getByRole("slider", { name: "Bass volume" });
      const arrow = new KeyboardEvent("keydown", { key: "ArrowUp", bubbles: true, cancelable: true });
      fader.dispatchEvent(arrow);
      expect(arrow.defaultPrevented).toBe(true);
      expect(onWindowKey).not.toHaveBeenCalled();

      const space = new KeyboardEvent("keydown", { key: " ", code: "Space", bubbles: true, cancelable: true });
      fader.dispatchEvent(space);
      expect(space.defaultPrevented).toBe(false);
      expect(onWindowKey).toHaveBeenCalledOnce();
    } finally {
      window.removeEventListener("keydown", onWindowKey);
    }
  });

  it("resets to 0 dB on double-click", () => {
    const { handler } = setup({ volume: 0.3 });
    const onChangeVolume = handler("onChangeVolume");
    fireEvent.dblClick(screen.getByRole("slider", { name: "Bass volume" }));
    expect(onChangeVolume).toHaveBeenLastCalledWith(7, 1);
  });

  it("gives the master fader its own name and keyboard control", () => {
    const { handler } = setup({ masterVolume: dbToGain(-3) });
    const master = screen.getByRole("slider", { name: "Master volume" });
    expect(master.getAttribute("aria-valuetext")).toBe("−3.0 dB");
    fireEvent.keyDown(master, { key: "ArrowDown" });
    expect(lastValue(handler("onChangeMasterVolume"))).toBeCloseTo(dbToGain(-4));
  });
});

describe("Mixer strip names", () => {
  it("names the pan sliders after their strip", () => {
    setup();
    expect(screen.getByRole("slider", { name: "Bass pan" })).toBeTruthy();
    expect(screen.getByRole("slider", { name: "Master pan" })).toBeTruthy();
  });

  it("names the mute and solo buttons after the track", () => {
    setup();
    const mute = screen.getByRole("button", { name: "Mute Bass" });
    const solo = screen.getByRole("button", { name: "Solo Bass" });
    expect(mute.getAttribute("aria-pressed")).toBe("false");
    expect(solo.getAttribute("aria-pressed")).toBe("false");
  });
});

describe("Mixer master peak", () => {
  it("shows the master peak in dB under the fader", () => {
    setup({ level: { l: dbToGain(-12), r: dbToGain(-9) } });
    const readout = screen.getByTitle("Master peak level");
    expect(readout.textContent).toBe("−9.0 dB");
  });
});

describe("Mixer master automation buttons", () => {
  it("names the volume and pan automation buttons", () => {
    const { handler } = setup();
    fireEvent.click(screen.getByRole("button", { name: "Automate master volume" }));
    fireEvent.click(screen.getByRole("button", { name: "Automate master pan" }));
    expect(handler("onAutomateMasterVolume")).toHaveBeenCalledOnce();
    expect(handler("onAutomateMasterPan")).toHaveBeenCalledOnce();
    expect(document.body.textContent).not.toContain("⌇");
  });
});
