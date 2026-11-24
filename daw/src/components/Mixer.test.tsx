// @vitest-environment jsdom
import type { ComponentProps } from "solid-js";
import { cleanup, fireEvent, render, screen, within } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import { closeContextMenu, contextMenu } from "../contextMenu";
import type { Bus, Duck, Track } from "../types";
import { dragHitOf } from "../effectDrag";
import Mixer from "./Mixer";

afterEach(() => { cleanup(); closeContextMenu(); });

const dbToGain = (db: number) => 10 ** (db / 20);

function setup(options: { volume?: number; masterVolume?: number; level?: { l: number; r: number }; tracks?: Track[]; routing?: Record<string, unknown> } = {}) {
  const bass: Track = { id: 7, name: "Bass", instrument: "sine", clips: [], volume: options.volume ?? 1 };
  const data: Record<string, unknown> = {
    ...options.routing,
    tracks: options.tracks ?? [bass],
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
   
  render(() => <Mixer {...(props as unknown as ComponentProps<typeof Mixer>)} />);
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

describe("Mixer right-click on a fader or pan slider", () => {
  it("opens a menu and leaves the volume as it was", () => {
    const { handler } = setup({ volume: dbToGain(-1.7) });
    fireEvent.contextMenu(screen.getByRole("slider", { name: "Bass volume" }));
    expect(handler("onChangeVolume")).not.toHaveBeenCalled();
    expect(menuRow("Reset to 0 dB")).toBeDefined();
    expect(menuRow("Type a value…")).toBeDefined();
  });

  it("opens a menu and leaves the pan as it was, on a track and on the master", () => {
    const { handler } = setup({ tracks: [{ id: 7, name: "Bass", instrument: "sine", clips: [], pan: 0.4 }] });
    fireEvent.contextMenu(screen.getByRole("slider", { name: "Bass pan" }));
    expect(handler("onChangePan")).not.toHaveBeenCalled();
    expect(menuRow("Reset to centre")).toBeDefined();
    fireEvent.contextMenu(screen.getByRole("slider", { name: "Master pan" }));
    expect(handler("onChangeMasterPan")).not.toHaveBeenCalled();
  });

  it("still resets the volume on double-click", () => {
    const { handler } = setup({ volume: dbToGain(-1.7) });
    fireEvent.dblClick(screen.getByRole("slider", { name: "Bass volume" }));
    expect(handler("onChangeVolume")).toHaveBeenLastCalledWith(7, 1);
  });
});

describe("Mixer volume and pan curves", () => {
  const fading: Track = { id: 7, name: "Pad", instrument: "saw", clips: [], volume: 0.82,
    automation: { volume: [{ beat: 0, value: 0.55 }, { beat: 16, value: 0.82 }] } };

  it("says a curve sets the volume and opens that curve when the fader is clicked", () => {
    const { handler } = setup({ tracks: [fading] });
    const strip = screen.getByRole("slider", { name: "Pad volume" }).closest("[data-mixer-strip]") as HTMLElement;
    expect(within(strip).getByRole<HTMLInputElement>("textbox", { name: "Pad volume value" }).value).toBe("curve");
    fireEvent.pointerDown(screen.getByRole("slider", { name: "Pad volume" }), { button: 0, pointerId: 1 });
    expect(handler("onOpenTrackCurve")).toHaveBeenCalledWith(7, "volume");
    expect(handler("onChangeVolume")).not.toHaveBeenCalled();
  });

  it("opens a curve from the curve button and from the right-click menu", () => {
    const { handler } = setup();
    fireEvent.click(screen.getByRole("button", { name: "Automate Bass pan" }));
    expect(handler("onOpenTrackCurve")).toHaveBeenLastCalledWith(7, "pan");
    fireEvent.contextMenu(screen.getByRole("slider", { name: "Bass volume" }));
    menuRow("Automate volume")!.onSelect();
    expect(handler("onOpenTrackCurve")).toHaveBeenLastCalledWith(7, "volume");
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

describe("Mixer bus strips", () => {
  const kick: Track = { id: 1, name: "Kick", instrument: "sine", clips: [] };
  const pad: Track = { id: 3, name: "Pad", instrument: "saw", clips: [] };
  const lead: Track = { id: 5, name: "Lead", instrument: "saw", clips: [] };
  const buses: Bus[] = [
    { id: 1, name: "kick_bus", inputs: [1], effects: [] },
    { id: 2, name: "pad_bus", inputs: [3], effects: [{ kind: "lpf", params: [2400, 0.2] }, { kind: "chorus", params: [0.3, 5, 0.3] }, { kind: "reverb", params: [0.7, 0.26, 0.22] }] },
  ];
  const ducks: Duck[] = [{ trigger: "kick_bus", target: "pad_bus", amount_db: -8 }];
  const routed = (extra: Record<string, unknown> = {}) => setup({ tracks: [kick, pad, lead], routing: { buses, ducks, masterMix: [], onOpenBusEffects: undefined, ...extra } });

  it("shows one strip per bus with its inputs, effects and ducks in words", () => {
    const open = vi.fn();
    routed({ onOpenBusEffects: open });
    const kickBus = screen.getByRole("group", { name: "Bus kick_bus" });
    const padBus = screen.getByRole("group", { name: "Bus pad_bus" });
    expect(kickBus.textContent).toContain("from Kick");
    expect(kickBus.textContent).toContain("ducks pad_bus −8 dB");
    expect(padBus.textContent).toContain("from Pad");
    expect(padBus.textContent).toContain("ducked by kick_bus −8 dB");
    fireEvent.click(padBus.querySelector("button[aria-label='Open pad_bus effects']")!);
    expect(open).toHaveBeenCalledWith(2);
    expect(padBus.querySelector("button[aria-label='Open pad_bus effects']")!.textContent).toBe("fx 3");
  });

  it("places the bus strips after the tracks and before the master", () => {
    routed({ onOpenBusEffects: vi.fn() });
    const order = [...document.querySelectorAll("[data-bus-strip], [aria-label='Lead volume'], [aria-label='Master volume']")]
      .map((el) => el.getAttribute("data-bus-strip") ?? el.getAttribute("aria-label"));
    expect(order).toEqual(["Lead volume", "kick_bus", "pad_bus", "Master volume"]);
  });

  it("draws each bus's playback level beside its fader, with its peak", () => {
    routed({ onOpenBusEffects: vi.fn(), onChangeBusLevel: vi.fn(), busLevel: (busId: number) => (busId === 2 ? 0.5 : 0) });
    const padBus = screen.getByRole("group", { name: "Bus pad_bus" });
    const meter = within(padBus).getByRole("meter", { name: "pad_bus playback level" });
    expect(meter.getAttribute("aria-valuetext")).toBe("−6.0 dB");
    expect(within(padBus).getByTitle("Peak level").textContent).toBe("−6.0 dB");
    const kickBus = screen.getByRole("group", { name: "Bus kick_bus" });
    expect(within(kickBus).getByRole("meter", { name: "kick_bus playback level" }).getAttribute("aria-valuenow")).toBe("-60");
  });

  it("shows no bus strips when the song has no buses", () => {
    setup({ tracks: [kick, pad], routing: { buses: [], ducks: [], onOpenBusEffects: vi.fn() } });
    expect(screen.queryByRole("group", { name: "Buses" })).toBeNull();
  });

  it("puts a chip on each track that feeds a bus and opens that bus's effects", () => {
    const open = vi.fn();
    routed({ onOpenBusEffects: open });
    const padChip = screen.getByRole("button", { name: "Open pad_bus effects", description: /This track plays through pad_bus/ });
    expect(padChip.textContent).toContain("pad_bus");
    expect(padChip.textContent).toContain("3 fx");
    expect(padChip.querySelector("[role=img]")?.getAttribute("aria-label")).toBe("Ducked by kick_bus −8 dB");
    expect(padChip.title).toContain("Effects on pad_bus: Low-pass filter, Chorus, Reverb.");
    expect(padChip.title).toContain("kick_bus ducks pad_bus by −8 dB when it plays.");
    fireEvent.click(padChip);
    expect(open).toHaveBeenCalledWith(2);
    expect(document.querySelectorAll("[data-bus-route]")).toHaveLength(2);
  });

  it("gives each bus a fader for its level in the master mix, with the level under it", () => {
    const change = vi.fn();
    routed({ onOpenBusEffects: vi.fn(), onChangeBusLevel: change, masterMix: [{ bus: "pad_bus", gain_db: -3 }] });
    const padFader = screen.getByRole("slider", { name: "pad_bus level" });
    const kickFader = screen.getByRole("slider", { name: "kick_bus level" });
    expect(Number(padFader.getAttribute("aria-valuenow"))).toBeCloseTo(dbToGain(-3));
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "pad_bus level value" }).value).toBe("−3.0 dB");
    expect(screen.getByRole<HTMLInputElement>("textbox", { name: "kick_bus level value" }).value).toBe("+0.0 dB");
    fireEvent.keyDown(kickFader, { key: "ArrowDown" });
    expect(change).toHaveBeenLastCalledWith("kick_bus", -1);
    fireEvent.keyDown(padFader, { key: "PageUp" });
    expect(change).toHaveBeenLastCalledWith("pad_bus", 0);
  });

  it("puts a bus fader back at 0 dB on double-click, and from its right-click menu", () => {
    const change = vi.fn();
    routed({ onOpenBusEffects: vi.fn(), onChangeBusLevel: change, masterMix: [{ bus: "pad_bus", gain_db: -7.5 }] });
    const padFader = screen.getByRole("slider", { name: "pad_bus level" });
    fireEvent.dblClick(padFader);
    expect(change).toHaveBeenLastCalledWith("pad_bus", 0);
    change.mockClear();
    fireEvent.contextMenu(padFader);
    expect(change).not.toHaveBeenCalled();
    menuRow("Reset to 0 dB")!.onSelect();
    expect(change).toHaveBeenLastCalledWith("pad_bus", 0);
  });

  it("writes the floor level, not minus infinity, for a bus fader at the bottom", () => {
    const change = vi.fn();
    routed({ onOpenBusEffects: vi.fn(), onChangeBusLevel: change });
    fireEvent.keyDown(screen.getByRole("slider", { name: "kick_bus level" }), { key: "Home" });
    expect(change).toHaveBeenLastCalledWith("kick_bus", -96);
  });

  it("renames a bus in place on its strip", () => {
    const rename = vi.fn();
    routed({ onOpenBusEffects: vi.fn(), onRenameBus: rename });
    const strip = screen.getByRole("group", { name: "Bus pad_bus" });
    fireEvent.click(strip.querySelector("[title='click to edit']")!);
    const input = strip.querySelector("input")!;
    fireEvent.input(input, { target: { value: "Pads" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(rename).toHaveBeenCalledWith(2, "Pads");
  });
});

/** The clickable row of the open menu with `label`. */
function menuRow(label: string) {
  const row = contextMenu()?.items.find((entry) => entry.type === "item" && entry.label === label);
  return row?.type === "item" ? row : undefined;
}

describe("Mixer track ducks", () => {
  const kick: Track = { id: 1, name: "Kick", instrument: "sine", clips: [] };
  const pad: Track = { id: 3, name: "Pad", instrument: "saw", clips: [] };

  it("picks the track that makes this one quieter from the strip's menu", () => {
    const onAddDuck = vi.fn();
    setup({ tracks: [kick, pad], routing: { ducks: [], onAddDuck, onChangeDuck: vi.fn() } });
    const padStrip = screen.getByRole("slider", { name: "Pad volume" }).closest("[data-mixer-strip]")!;
    fireEvent.contextMenu(padStrip);
    menuRow("Duck when another track plays…")!.onSelect();
    menuRow("Kick plays")!.onSelect();
    expect(onAddDuck).toHaveBeenCalledWith(3, 1);
  });

  it("shows a duck that targets a track on that track's strip, in words", () => {
    const onChangeDuck = vi.fn();
    setup({ tracks: [kick, pad], routing: { ducks: [{ trigger: "t_1", target: "t_3", amount_db: -8 }], onChangeDuck, onRemoveDuck: vi.fn() } });
    const chips = document.querySelectorAll("[data-track-duck]");
    expect(chips).toHaveLength(1);
    expect(chips[0]!.getAttribute("aria-label")).toBe("ducked by Kick −8 dB. Open the duck settings.");
    const padStrip = screen.getByRole("slider", { name: "Pad volume" }).closest("[data-mixer-strip]")!;
    expect(padStrip.contains(chips[0]!)).toBe(true);
    fireEvent.click(chips[0]!);
    const amount = screen.getByRole<HTMLInputElement>("spinbutton", { name: "Amount of the duck from Kick, in dB" });
    fireEvent.change(amount, { target: { value: "-4" } });
    expect(onChangeDuck).toHaveBeenCalledWith(0, { amount_db: -4 });
  });
});

describe("Mixer track sends", () => {
  const verb: Bus = { id: 1, name: "verb", inputs: [], effects: [] };
  const delay: Bus = { id: 2, name: "delay", inputs: [], effects: [] };
  const withSends = (track: Track, extra: Record<string, unknown> = {}) => {
    const onChangeTrackSends = vi.fn();
    const onSendToNewBus = vi.fn();
    setup({ tracks: [track], routing: { buses: [verb, delay], ducks: [], onChangeTrackSends, onSendToNewBus, ...extra } });
    return { onChangeTrackSends, onSendToNewBus };
  };

  it("shows one compact add control on a track with no sends", () => {
    withSends({ id: 7, name: "Bass", instrument: "sine", clips: [] });
    const group = screen.getByRole("group", { name: "Bass sends" });
    expect(group.querySelectorAll("button")).toHaveLength(1);
    expect(group.textContent).toBe("+ send");
  });

  it("shows each send with its bus and level, and sets the level in place", () => {
    const { onChangeTrackSends } = withSends({ id: 7, name: "Bass", instrument: "sine", clips: [],
      sends: [{ bus: "verb", gain_db: -6 }, { bus: "delay" }] });
    const group = screen.getByRole("group", { name: "Bass sends" });
    expect(group.textContent).toContain("verb");
    expect(group.textContent).toContain("delay");
    const verbLevel = screen.getByRole<HTMLInputElement>("slider", { name: "Send level from Bass to verb" });
    expect(verbLevel.value).toBe("-6");
    expect(screen.getByRole<HTMLInputElement>("slider", { name: "Send level from Bass to delay" }).value).toBe("0");
    fireEvent.input(verbLevel, { target: { value: "-9.5" } });
    expect(onChangeTrackSends).toHaveBeenCalledWith(7, [{ bus: "verb", gain_db: -9.5, modified: true }, { bus: "delay" }]);
  });

  it("removes a send", () => {
    const { onChangeTrackSends } = withSends({ id: 7, name: "Bass", instrument: "sine", clips: [],
      sends: [{ bus: "verb", gain_db: -6 }, { bus: "delay" }] });
    fireEvent.click(screen.getByRole("button", { name: "Remove the send from Bass to verb" }));
    expect(onChangeTrackSends).toHaveBeenCalledWith(7, [{ bus: "delay" }]);
  });

  it("lists the buses to send to, without the ones the track sends to, and offers a new bus", () => {
    const { onChangeTrackSends, onSendToNewBus } = withSends({ id: 7, name: "Bass", instrument: "sine", clips: [],
      sends: [{ bus: "verb", gain_db: -6 }] });
    fireEvent.click(screen.getByRole("button", { name: "Add a send from Bass" }));
    expect(menuRow("verb")?.disabled).toBe(true);
    menuRow("delay")!.onSelect();
    expect(onChangeTrackSends).toHaveBeenCalledWith(7, [{ bus: "verb", gain_db: -6 }, { bus: "delay", gain_db: -12, modified: true }]);
    fireEvent.click(screen.getByRole("button", { name: "Add a send from Bass" }));
    menuRow("New empty bus")!.onSelect();
    expect(onSendToNewBus).toHaveBeenCalledWith(7);
  });

  it("offers no send to a bus the track already plays through", () => {
    const bass: Track = { id: 7, name: "Bass", instrument: "sine", clips: [] };
    const low: Bus = { id: 3, name: "low", inputs: [7], effects: [] };
    setup({ tracks: [bass], routing: { buses: [verb, low], ducks: [], onChangeTrackSends: vi.fn(), onSendToNewBus: vi.fn() } });
    fireEvent.click(screen.getByRole("button", { name: "Add a send from Bass" }));
    expect(menuRow("low")?.disabled).toBe(true);
    expect(menuRow("verb")?.disabled).toBeFalsy();
  });

  it("shows a bus the track only sends to once, as its send, which opens the bus's effects", () => {
    const open = vi.fn();
    const low: Bus = { id: 3, name: "low", inputs: [7], effects: [] };
    setup({ tracks: [{ id: 7, name: "Bass", instrument: "sine", clips: [], sends: [{ bus: "verb", gain_db: -6 }] }],
      routing: { buses: [verb, low], ducks: [], onChangeTrackSends: vi.fn(), onSendToNewBus: vi.fn(), onOpenBusEffects: open } });
    expect([...document.querySelectorAll("[data-bus-route]")].map((chip) => chip.getAttribute("data-bus-route"))).toEqual(["low"]);
    const sends = screen.getByRole("group", { name: "Bass sends" });
    fireEvent.click(sends.querySelector("button[aria-label='Open verb effects']")!);
    expect(open).toHaveBeenCalledWith(1);
  });
});

describe("Mixer strip rows", () => {
  it("puts the pan and the fader of every strip in the same row, with or without chips", () => {
    const kick: Track = { id: 1, name: "Kick", instrument: "kick", clips: [] };
    const pad: Track = { id: 3, name: "Pad", instrument: "saw", clips: [], sends: [{ bus: "verb", gain_db: -6 }] };
    const drums: Track = { id: 9, name: "Drums", instrument: "", clips: [], is_group: true };
    setup({ tracks: [kick, pad, drums], routing: {
      buses: [{ id: 1, name: "kick_bus", inputs: [1] }, { id: 2, name: "verb", inputs: [] }],
      ducks: [{ trigger: "t_1", target: "t_3", amount_db: -8 }], masterMix: [],
      onOpenBusEffects: vi.fn(), onChangeDuck: vi.fn(), onChangeTrackSends: vi.fn(), onSendToNewBus: vi.fn(),
    } });
    const strips = [...document.querySelectorAll<HTMLElement>("[data-mixer-strip]")];
    expect(strips).toHaveLength(3);
    for (const strip of strips) {
      expect(strip.style.gridTemplateRows).toBe("subgrid");
      expect(strip.children).toHaveLength(9);
    }
    const rowOf = (strip: HTMLElement, selector: string) => [...strip.children].findIndex((row) => row.matches(selector) || row.querySelector(selector));
    expect(strips.slice(0, 2).map((strip) => rowOf(strip, "[role=slider][aria-label$=' pan']"))).toEqual([4, 4]);
    expect(strips.map((strip) => rowOf(strip, "[role=slider][aria-label$=' volume']"))).toEqual([5, 5, 5]);
  });
});

describe("Mixer pan", () => {
  function pointer(type: string, x: number, options: { shiftKey?: boolean } = {}) {
    const event = new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, clientX: x, clientY: 10, ...options });
    Object.defineProperty(event, "pointerId", { value: 1 });
    return event;
  }

  it("labels the pan control on the strip", () => {
    setup();
    const pan = screen.getByRole("slider", { name: "Bass pan" });
    expect(pan.closest("[data-pan-control]")?.textContent).toContain("Pan");
  });

  it("moves pan a third of the way on a 32 px drag and centres it on double-click", () => {
    const { handler } = setup();
    const pan = screen.getByRole("slider", { name: "Bass pan" });
    pan.dispatchEvent(pointer("pointerdown", 100));
    window.dispatchEvent(pointer("pointermove", 132));
    window.dispatchEvent(pointer("pointerup", 132));
    expect(handler("onChangePan")).toHaveBeenLastCalledWith(7, 0.32);
    fireEvent.dblClick(pan);
    expect(handler("onChangePan")).toHaveBeenLastCalledWith(7, 0);
  });
});

describe("Mixer master strip", () => {
  it("takes an effect row dragged from the Track panel", () => {
    setup();
    expect(dragHitOf(screen.getByRole("slider", { name: "Master volume" }), 0)).toEqual({ kind: "master" });
  });
});

describe("Mixer group strip", () => {
  const group: Track = { id: 9, name: "Drums", instrument: "", clips: [], volume: 1, is_group: true };
  const member = (id: number, name: string): Track => ({ id, name, instrument: "sine", clips: [], volume: 1, group_id: 9 });

  it("has a fader, mute and solo, and says how many tracks they set", () => {
    setup({ tracks: [group, member(1, "Kick"), member(2, "Snare")] });
    expect(screen.getByRole("slider", { name: "Drums volume" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Mute Drums" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Solo Drums" })).toBeTruthy();
    const holds = screen.getByText("2 tracks");
    expect(holds.getAttribute("title")).toBe("The fader, mute and solo of Drums set its 2 tracks.");
    expect(screen.queryByText("group")).toBeNull();
  });
});
