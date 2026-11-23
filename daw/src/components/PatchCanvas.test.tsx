// @vitest-environment jsdom
import { cleanup, createEvent, fireEvent, render, screen, within } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import { closeContextMenu, contextMenu } from "../contextMenu";
import { EFFECT_MIME } from "../effects";
import { INSTRUMENT_PRESETS, PRESET_NAME_MIME } from "../presets";
import { createSessionHistory } from "../history";
import {
  MIX_BOX_ID,
  buildPatchGraph,
  busBoxId,
  effectBoxId,
  faderBoxId,
  layoutPatchGraph,
  soundBoxId,
  SIDECHAIN_PORT_X,
  type Rect,
} from "../patchGraph";
import type { EffectSpec, Session, Track } from "../types";
import PatchCanvas from "./PatchCanvas";

Element.prototype.scrollIntoView = vi.fn();
afterEach(() => { cleanup(); closeContextMenu(); });

const fx = (kind: string, params: number[]): EffectSpec => ({ kind, params, enabled: true });
const track = (id: number, name: string, extra: Partial<Track> = {}): Track => ({ id, name, instrument: "saw(@pitch)", clips: [], ...extra });

/** The demo's shape as the desktop app ships it: the kick and the pad each
 *  play through a bus, and the kick bus ducks the pad bus. */
function demo(): Session {
  return {
    bpm: 124, time_signature: [4, 4],
    tracks: [
      track(1, "Kick", { instrument: "kick(0.9)" }),
      track(2, "Bass", { effects: [fx("drive", [0.3])] }),
      track(3, "Pad", { instrument: "supersaw(@pitch, 9, 20, 0.9)" }),
      track(4, "Lead", { effects: [fx("lpf", [1200, 0.4]), fx("delay", [0.36, 0.28, 0.24]), fx("reverb", [0.6, 0.25, 0.18])] }),
    ],
    master_effects: [fx("compress", [-16, 3, 0.008, 0.14]), fx("limit", [-1, 0.05])],
    buses: [
      { id: 1, name: "kick_bus", inputs: [1], effects: [] },
      { id: 2, name: "pad_bus", inputs: [3], effects: [fx("chorus", [0.3, 5, 0.3]), fx("reverb", [0.7, 0.26, 0.22])] },
    ],
    ducks: [{ trigger: "kick_bus", target: "pad_bus", amount_db: -8, attack_ms: 4, release_ms: 190 }],
  };
}

function mount(initial: Session, busLevel?: (busId: number) => number) {
  const history = createSessionHistory(initial);
  const openSound = vi.fn();
  const close = vi.fn();
  const result = render(() => (
    <PatchCanvas
      session={history.session()!}
      trackColor={() => "#88aaff"}
      busLevel={busLevel}
      onEdit={(update, options) => {
        if (!options?.live) history.beginTransaction();
        history.setSession((cur) => (cur ? update(cur) : cur));
      }}
      onGestureStart={history.openStep}
      onGestureEnd={history.closeStep}
      onChangeVolume={(id, volume) => history.setSession((s) => s && { ...s, tracks: s.tracks.map((t) => (t.id === id ? { ...t, volume } : t)) })}
      onChangePan={(id, pan) => history.setSession((s) => s && { ...s, tracks: s.tracks.map((t) => (t.id === id ? { ...t, pan } : t)) })}
      onToggleMute={(id) => { history.beginTransaction(); history.setSession((s) => s && { ...s, tracks: s.tracks.map((t) => (t.id === id ? { ...t, muted: !t.muted } : t)) }); }}
      onToggleSolo={() => {}}
      onChangeMasterVolume={() => {}}
      onToggleMasterMute={() => {}}
      onOpenSound={openSound}
      onClose={close}
    />
  ));
  // With no size in jsdom the canvas keeps its unscaled view at the origin,
  // so a point in the layout is the same point on the screen.
  const rect = (id: string): Rect => layoutPatchGraph(buildPatchGraph(history.session()!)).boxes.get(id)!;
  const centre = (id: string) => { const r = rect(id); return { clientX: r.x + r.width / 2, clientY: r.y + r.height / 2 }; };
  /** One undo returns the session the test started with. */
  const isOneStep = () => {
    history.undo();
    const back = history.session() === initial;
    history.redo();
    return back;
  };
  return { history, openSound, close, rect, centre, isOneStep, container: result.container };
}

/** Press at `from`, move past the drag threshold to `to`, and release. */
async function dragTo(element: Element, from: { clientX: number; clientY: number }, to: { clientX: number; clientY: number }, extra: Record<string, unknown> = {}) {
  await fireEvent.pointerDown(element, { button: 0, pointerId: 1, ...from });
  await fireEvent.pointerMove(window, { pointerId: 1, clientX: from.clientX + 10, clientY: from.clientY + 10, ...extra });
  await fireEvent.pointerMove(window, { pointerId: 1, ...to, ...extra });
  await fireEvent.pointerUp(window, { pointerId: 1, ...to, ...extra });
}

const kinds = (effects: EffectSpec[] | undefined) => (effects ?? []).map((e) => e.kind);
const LEAD: { kind: "track"; trackId: number } = { kind: "track", trackId: 4 };

describe("PatchCanvas shows the demo song", () => {
  it("draws one box per device and the cables the engine follows", () => {
    const { container } = mount(demo());
    const boxes = [...container.querySelectorAll("[data-box]")].map((el) => el.getAttribute("data-box"));
    expect(boxes).toEqual(expect.arrayContaining([
      "track:1:sound", "track:1:fader", "track:3:sound", "track:3:fader",
      "track:4:fx:0", "track:4:fx:1", "track:4:fx:2", "track:4:fader",
      "bus:1:bus", "bus:2:bus", "bus:2:fx:0", "bus:2:fx:1",
      "master:mix", "master:fx:0", "master:fx:1", "master:out",
    ]));
    const cables = [...container.querySelectorAll("[data-cable]")].map((el) => el.getAttribute("data-cable"));
    expect(cables).toContain(`${faderBoxId(1)}->${busBoxId(1)}`);
    expect(cables).not.toContain(`${faderBoxId(1)}->${MIX_BOX_ID}`);
    expect(cables).toContain(`${faderBoxId(4)}->${MIX_BOX_ID}`);
    expect(cables).toContain("duck0");
  });

  it("draws each bus's playback level on its node", () => {
    mount(demo(), (busId) => (busId === 2 ? 0.25 : 0));
    expect(screen.getByRole("meter", { name: "pad_bus playback level" }).getAttribute("aria-valuetext")).toBe("−12.0 dB");
    expect(screen.getByRole("meter", { name: "kick_bus playback level" }).getAttribute("aria-valuenow")).toBe("-60");
  });

  it("labels the duck cable with what it does", () => {
    mount(demo());
    expect(screen.getByRole("button", { name: "Duck: kick_bus lowers pad_bus by −8 dB. Change or remove it." })).toBeTruthy();
  });

  it("opens the sound editor from the sound box", async () => {
    const { openSound } = mount(demo());
    await fireEvent.click(screen.getByRole("button", { name: /^Pad sound:/ }));
    expect(openSound).toHaveBeenCalledWith(3);
  });

  it("closes from its Close button and on Escape", async () => {
    const { close } = mount(demo());
    await fireEvent.click(screen.getByRole("button", { name: "Close" }));
    await fireEvent.keyDown(document.body, { key: "Escape" });
    expect(close).toHaveBeenCalledTimes(2);
  });
});

describe("PatchCanvas plugging", () => {
  it("inserts a picked effect where the cable's + sits, as one undo step", async () => {
    const t = mount(demo());
    await fireEvent.click(screen.getByRole("button", { name: "Add an effect between Low-pass filter on Lead and Delay on Lead" }));
    await fireEvent.click(within(screen.getByRole("dialog", { name: "Add an effect" })).getByText("Overdrive"));
    expect(kinds(t.history.session()!.tracks[3]!.effects)).toEqual(["lpf", "drive", "delay", "reverb"]);
    expect(t.isOneStep()).toBe(true);
  });

  it("reorders an effect dragged along its row, as one undo step", async () => {
    const t = mount(demo());
    const lpf = screen.getByRole("button", { name: /^Low-pass filter on Lead\./ });
    const reverb = t.rect(effectBoxId(LEAD, 2));
    await dragTo(lpf, t.centre(effectBoxId(LEAD, 0)), { clientX: reverb.x + reverb.width + 4, clientY: reverb.y + reverb.height / 2 });
    expect(kinds(t.history.session()!.tracks[3]!.effects)).toEqual(["delay", "reverb", "lpf"]);
    expect(t.isOneStep()).toBe(true);
  });

  it("moves an effect onto a bus chain, and Alt copies it instead", async () => {
    const t = mount(demo());
    const verbChorus = t.rect(effectBoxId({ kind: "bus", busId: 2 }, 0));
    const onPadBusStart = { clientX: verbChorus.x - 2, clientY: verbChorus.y + verbChorus.height / 2 };
    await dragTo(screen.getByRole("button", { name: /^Delay on Lead\./ }), t.centre(effectBoxId(LEAD, 1)), onPadBusStart);
    let s = t.history.session()!;
    expect(kinds(s.tracks[3]!.effects)).toEqual(["lpf", "reverb"]);
    expect(kinds(s.buses![1]!.effects)).toEqual(["delay", "chorus", "reverb"]);
    expect(t.isOneStep()).toBe(true);

    const firstOnBus = t.rect(effectBoxId({ kind: "bus", busId: 2 }, 0));
    await dragTo(screen.getByRole("button", { name: /^Low-pass filter on Lead\./ }), t.centre(effectBoxId(LEAD, 0)),
      { clientX: firstOnBus.x - 2, clientY: firstOnBus.y + firstOnBus.height / 2 }, { altKey: true });
    s = t.history.session()!;
    expect(kinds(s.tracks[3]!.effects)).toEqual(["lpf", "reverb"]);
    expect(kinds(s.buses![1]!.effects)).toEqual(["lpf", "delay", "chorus", "reverb"]);
  });

  it("changes nothing when an effect is dropped on empty space or the drag is cancelled", async () => {
    const t = mount(demo());
    const before = t.history.session();
    const button = screen.getByRole("button", { name: /^Delay on Lead\./ });
    await dragTo(button, t.centre(effectBoxId(LEAD, 1)), { clientX: 5000, clientY: 5000 });
    expect(t.history.session()).toBe(before);
    const from = t.centre(effectBoxId(LEAD, 1));
    await fireEvent.pointerDown(button, { button: 0, pointerId: 1, ...from });
    await fireEvent.pointerMove(window, { pointerId: 1, ...t.centre(effectBoxId({ kind: "master" }, 0)) });
    await fireEvent.keyDown(window, { key: "Escape" });
    await fireEvent.pointerUp(window, { pointerId: 1, ...t.centre(effectBoxId({ kind: "master" }, 0)) });
    expect(t.history.session()).toBe(before);
  });

  it("routes a track through a bus by dragging its output port, and back to the master", async () => {
    const t = mount(demo());
    const fader = t.rect(faderBoxId(4));
    const port = { clientX: fader.x + fader.width, clientY: fader.y + fader.height / 2 };
    await dragTo(screen.getByRole("button", { name: /^Route Lead:/ }), port, t.centre(busBoxId(1)));
    expect(t.history.session()!.buses![0]!.inputs).toEqual([1, 4]);
    expect(t.isOneStep()).toBe(true);
    await dragTo(screen.getByRole("button", { name: /^Route Lead:/ }), port, t.centre("master:out"));
    expect(t.history.session()!.buses![0]!.inputs).toEqual([1]);
    expect(t.isOneStep()).toBe(false);
    t.history.undo();
    expect(t.history.session()!.buses![0]!.inputs).toEqual([1, 4]);
  });

  it("offers the same routes from a click on the output port", async () => {
    const t = mount(demo());
    await fireEvent.click(screen.getByRole("button", { name: /^Route Lead:/ }));
    const items = contextMenu()!.items.flatMap((item) => (item.type === "item" ? [item] : []));
    items.find((item) => item.label === "pad_bus")!.onSelect();
    expect(t.history.session()!.buses![1]!.inputs).toEqual([3, 4]);
  });

  it("makes a duck by dragging the sidechain port to another fader", async () => {
    const t = mount(demo());
    const fader = t.rect(faderBoxId(2));
    const port = { clientX: fader.x + fader.width * SIDECHAIN_PORT_X, clientY: fader.y + fader.height };
    await dragTo(screen.getByRole("button", { name: /^Duck another track while Bass plays/ }), port, t.centre(faderBoxId(4)));
    expect(t.history.session()!.ducks![1]).toMatchObject({ trigger: "t_2", target: "t_4", amount_db: -8 });
    expect(t.isOneStep()).toBe(true);
  });

  it("lights the faders a duck can go to and dims the rest while the drag runs", async () => {
    const t = mount(demo());
    const fader = t.rect(faderBoxId(2));
    const port = { clientX: fader.x + fader.width * SIDECHAIN_PORT_X, clientY: fader.y + fader.height };
    await fireEvent.pointerDown(screen.getByRole("button", { name: /^Duck another track while Bass plays/ }), { button: 0, pointerId: 1, ...port });
    await fireEvent.pointerMove(window, { pointerId: 1, clientX: port.clientX + 30, clientY: port.clientY + 30 });
    const state = (id: string) => t.container.querySelector(`[data-box="${id}"]`)!.getAttribute("data-drop");
    expect(state(faderBoxId(4))).toBe("valid");
    expect(state(effectBoxId(LEAD, 0))).toBe("invalid");
    await fireEvent.pointerUp(window, { pointerId: 1, clientX: 9999, clientY: 9999 });
    expect(state(faderBoxId(4))).toBe(null);
  });

  it("removes the selected effect with Delete, as one undo step", async () => {
    const t = mount(demo());
    await fireEvent.click(screen.getByRole("button", { name: /^Delay on Lead\./ }));
    await fireEvent.keyDown(screen.getByRole("dialog", { name: "Patch canvas" }), { key: "Delete" });
    expect(kinds(t.history.session()!.tracks[3]!.effects)).toEqual(["lpf", "reverb"]);
    expect(t.isOneStep()).toBe(true);
  });

  it("starts a reverb picked for a bus that sends feed fully wet, as the Track panel does", async () => {
    const s = demo();
    s.tracks[3]!.sends = [{ bus: "kick_bus", gain_db: -12 }];
    const t = mount(s);
    await fireEvent.click(screen.getByRole("button", { name: "Add an effect between kick_bus and the master mix" }));
    await fireEvent.click(within(screen.getByRole("dialog", { name: "Add an effect" })).getByText("Reverb"));
    const reverb = t.history.session()!.buses![0]!.effects![0]!;
    expect(reverb.kind).toBe("reverb");
    expect(reverb.params[2]).toBe(1);
  });

  it("starts a reverb picked for a bus without sends at its usual mix", async () => {
    const t = mount(demo());
    await fireEvent.click(screen.getByRole("button", { name: "Add an effect between kick_bus and the master mix" }));
    await fireEvent.click(within(screen.getByRole("dialog", { name: "Add an effect" })).getByText("Reverb"));
    expect(t.history.session()!.buses![0]!.effects![0]!.params[2]).toBe(0.3);
  });

  it("inserts an effect dropped from the Sounds browser onto a row", async () => {
    const t = mount(demo());
    const viewport = t.container.querySelector("[data-patch-background]")!.parentElement!;
    const sound = t.rect("track:2:sound");
    const point = { clientX: sound.x + sound.width + 14, clientY: sound.y + sound.height / 2 };
    const dataTransfer = { types: [EFFECT_MIME], getData: (type: string) => (type === EFFECT_MIME ? "reverb" : ""), dropEffect: "" };
    // jsdom leaves the pointer position out of a drag event, so it is set here.
    const at = (event: Event) => { Object.defineProperties(event, { clientX: { value: point.clientX }, clientY: { value: point.clientY } }); return event; };
    await fireEvent(viewport, at(createEvent.dragOver(viewport, { dataTransfer })));
    await fireEvent(viewport, at(createEvent.drop(viewport, { dataTransfer })));
    expect(kinds(t.history.session()!.tracks[1]!.effects)).toEqual(["reverb", "drive"]);
    expect(t.isOneStep()).toBe(true);
  });
});

describe("PatchCanvas editing in place", () => {
  it("switches an effect off from its dot", async () => {
    const t = mount(demo());
    await fireEvent.click(screen.getByRole("button", { name: "Turn Delay on Lead on" }));
    expect(t.history.session()!.tracks[3]!.effects![1]!.enabled).toBe(false);
  });

  it("sets an effect's value in its popover and replaces the effect", async () => {
    const t = mount(demo());
    await fireEvent.click(screen.getByRole("button", { name: /^Low-pass filter on Lead\./ }));
    const field = screen.getByRole("spinbutton", { name: "cutoff value" });
    await fireEvent.focus(field);
    await fireEvent.input(field, { target: { value: "800" } });
    await fireEvent.keyDown(field, { key: "Enter" });
    expect(t.history.session()!.tracks[3]!.effects![0]!.params[0]).toBe(800);
    await fireEvent.click(screen.getByRole("button", { name: "Replace Low-pass filter" }));
    await fireEvent.click(within(screen.getByRole("dialog", { name: "Replace the effect" })).getByText("High-pass filter"));
    expect(kinds(t.history.session()!.tracks[3]!.effects)).toEqual(["hpf", "delay", "reverb"]);
  });

  it("mutes a track from its fader box", async () => {
    const t = mount(demo());
    await fireEvent.click(screen.getByRole("button", { name: "Mute Lead" }));
    expect(t.history.session()!.tracks[3]!.muted).toBe(true);
  });

  it("makes a fader drag one undo step", async () => {
    const t = mount(demo());
    const slider = screen.getByRole("slider", { name: "Lead volume" });
    await fireEvent.pointerDown(slider, { button: 0, pointerId: 1 });
    for (const value of ["0.9", "0.8", "0.7"]) await fireEvent.input(slider, { target: { value } });
    await fireEvent.pointerUp(window, { pointerId: 1 });
    expect(t.history.session()!.tracks[3]!.volume).toBe(0.7);
    expect(t.isOneStep()).toBe(true);
    // The step is closed: the next edit is a step of its own.
    await fireEvent.click(screen.getByRole("button", { name: "Mute Lead" }));
    t.history.undo();
    expect(t.history.session()!.tracks[3]!.volume).toBe(0.7);
  });

  it("changes a duck from the popover its cable opens", async () => {
    const t = mount(demo());
    await fireEvent.click(screen.getByRole("button", { name: /^Duck: kick_bus lowers pad_bus/ }));
    const amount = screen.getByRole("spinbutton", { name: "Amount of the duck from kick_bus, in dB" });
    await fireEvent.change(amount, { target: { value: "-4" } });
    expect(t.history.session()!.ducks![0]).toMatchObject({ amount_db: -4, modified: true });
  });

  it("changes and removes a send from the popover its cable opens", async () => {
    const s = demo();
    s.tracks[3]!.sends = [{ bus: "pad_bus", gain_db: -6 }];
    const t = mount(s);
    await fireEvent.click(screen.getByRole("button", { name: /^Send from Lead to pad_bus, −6 dB/ }));
    await fireEvent.change(screen.getByRole("spinbutton", { name: "Send level from Lead to pad_bus, in dB" }), { target: { value: "-12" } });
    expect(t.history.session()!.tracks[3]!.sends![0]).toMatchObject({ gain_db: -12, modified: true });
    await fireEvent.click(screen.getByRole("button", { name: /^Send from Lead to pad_bus, −12 dB/ }));
    await fireEvent.click(screen.getByRole("button", { name: "Remove send" }));
    expect(t.history.session()!.tracks[3]!.sends).toEqual([]);
  });

  it("adds a bus from the + Bus control", async () => {
    const t = mount(demo());
    await fireEvent.click(screen.getByRole("button", { name: "+ Bus" }));
    expect(t.history.session()!.buses!.map((b) => b.name)).toEqual(["kick_bus", "pad_bus", "Bus3"]);
  });

  it("sets a bus level in the master mix", async () => {
    const t = mount(demo());
    await fireEvent.change(screen.getByRole("spinbutton", { name: "pad_bus level in dB" }), { target: { value: "-3" } });
    expect(t.history.session()!.master_mix).toEqual([{ bus: "pad_bus", gain_db: -3 }]);
  });
});

const INSTRUMENT_MIME = "application/x-lovelace-instrument";
const PAD = "saw(@pitch) -> adsr(0.01, 0.2, 0.5, 0.3) -> chorus(0.3, 5, 0.3) -> delay(0.25, 0.3, 0.2)";
const SOUND_FX = "saw(@pitch) -> adsr(0.01, 0.2, 0.5, 0.3) /* lovelace:sound-effects */ ->";
const PAD_SOUND = { kind: "sound" as const, trackId: 1 };
const PAD_TRACK = { kind: "track" as const, trackId: 1 };

/** Pad and Keys each play a phrase with the shared sound "Pad". Lead plays a
 *  sound of its own and has a filter that a curve moves. Drums is locked. */
function sounds(): Session {
  return {
    bpm: 120, time_signature: [4, 4],
    tracks: [
      track(1, "Pad", { instrument: PAD, effects: [fx("drive", [0.3, 1])], clips: [{ id: 1, start_bars: 0, length_bars: 1, notes: [], pattern_id: 1 }] }),
      track(2, "Keys", { instrument: PAD, clips: [{ id: 2, start_bars: 0, length_bars: 1, notes: [], pattern_id: 2 }] }),
      track(3, "Lead", { instrument: "sine(@pitch)", effects: [{ kind: "lpf", params: [1200, 0.4], param_automation: { 0: [{ beat: 0, value: 400 }, { beat: 8, value: 4000 }] } }] }),
      track(4, "Drums", { instrument: "drum_kit()", locked: true }),
    ],
    patterns: [{ id: 1, notes: [], length_beats: 4, instrument_id: 1 }, { id: 2, notes: [], length_beats: 4, instrument_id: 1 }],
    instruments: [{ id: 1, name: "Pad", expression: PAD, kind: "melodic" }],
  };
}

/** A drag from the Sounds browser over `point`, then a drop there. */
async function dropFromBrowser(container: HTMLElement, point: { clientX: number; clientY: number }, data: Record<string, string>, drop = true) {
  const viewport = container.querySelector("[data-patch-background]")!.parentElement!;
  const dataTransfer = { types: Object.keys(data), getData: (type: string) => data[type] ?? "", dropEffect: "" };
  // jsdom leaves the pointer position out of a drag event, so it is set here.
  const at = (event: Event) => { Object.defineProperties(event, { clientX: { value: point.clientX }, clientY: { value: point.clientY } }); return event; };
  await fireEvent(viewport, at(createEvent.dragOver(viewport, { dataTransfer })));
  if (drop) await fireEvent(viewport, at(createEvent.drop(viewport, { dataTransfer })));
}
const SUB = { [INSTRUMENT_MIME]: "sine(@pitch)", [PRESET_NAME_MIME]: "Sub Sine" };

describe("PatchCanvas plugging sounds", () => {
  it("lights the sound boxes that take a dropped sound, and dims a locked track's", async () => {
    const t = mount(sounds());
    await dropFromBrowser(t.container, t.centre(soundBoxId(1)), SUB, false);
    const state = (id: string) => t.container.querySelector(`[data-box="${id}"]`)!.getAttribute("data-drop");
    expect(state(soundBoxId(1))).toBe("valid");
    expect(state(soundBoxId(3))).toBe("valid");
    expect(state(soundBoxId(4))).toBe("invalid");
  });

  it("swaps a track's sound when a sound from the browser is dropped on its sound box, as one undo step", async () => {
    const t = mount(sounds());
    await dropFromBrowser(t.container, t.centre(soundBoxId(1)), SUB);
    const s = t.history.session()!;
    expect(s.instruments!.map((i) => [i.id, i.name, i.expression])).toEqual([[1, "Pad", PAD], [2, "Sub Sine", "sine(@pitch)"]]);
    expect(s.patterns!.map((p) => p.instrument_id)).toEqual([2, 1]);
    expect(screen.getByRole("button", { name: /^Pad sound: Sub Sine\./ })).toBeTruthy();
    expect(t.isOneStep()).toBe(true);
  });

  it("leaves a locked track's sound as it is", async () => {
    const t = mount(sounds());
    const before = t.history.session();
    await dropFromBrowser(t.container, t.centre(soundBoxId(4)), SUB);
    expect(t.history.session()).toBe(before);
  });

  it("adds a track with the dropped sound when it lands below the rows", async () => {
    const t = mount(sounds());
    const below = { clientX: 60, clientY: 4 * 104 + 40 };
    await dropFromBrowser(t.container, below, SUB, false);
    expect(t.container.querySelector("[data-new-track-target]")!.textContent).toContain("new track");
    await dropFromBrowser(t.container, below, SUB);
    const added = t.history.session()!.tracks[4]!;
    expect(added).toMatchObject({ name: "Sub Sine 1", instrument: "sine(@pitch)" });
    expect(t.container.querySelector(`[data-box="${soundBoxId(added.id)}"]`)).not.toBeNull();
    expect(t.isOneStep()).toBe(true);
  });

  it("replaces a sound from the sound picker the box's menu opens", async () => {
    const t = mount(sounds());
    await fireEvent.click(screen.getByRole("button", { name: "Lead sound options" }));
    contextMenu()!.items.flatMap((item) => (item.type === "item" ? [item] : [])).find((item) => item.label === "Change…")!.onSelect();
    const preset = INSTRUMENT_PRESETS.find((p) => p.name === "Sub Sine")!;
    const card = [...screen.getByRole("dialog", { name: "Sounds" }).querySelectorAll("li button")].find((b) => b.textContent?.includes("Sub Sine"))!;
    await fireEvent.click(card);
    const s = t.history.session()!;
    expect(s.tracks[2]!.instrument).toBe(preset.expression);
    expect(s.instruments!.find((i) => i.expression === preset.expression)?.name).toBe("Sub Sine");
    expect(t.isOneStep()).toBe(true);
  });
});

describe("PatchCanvas editing a sound's own effects", () => {
  it("sets a value of a sound's own effect and writes it into the sound, as one undo step", async () => {
    const t = mount(sounds());
    await fireEvent.click(screen.getByRole("button", { name: /^Chorus on the Pad sound\./ }));
    expect(screen.queryByRole("button", { name: "Turn Chorus on" })).toBeNull();
    const field = screen.getByRole("spinbutton", { name: "rate value" });
    await fireEvent.focus(field);
    await fireEvent.input(field, { target: { value: "0.5" } });
    await fireEvent.keyDown(field, { key: "Enter" });
    expect(t.history.session()!.instruments![0]!.expression).toBe(`${SOUND_FX} chorus(0.5, 5, 0.3) -> delay(0.25, 0.3, 0.2)`);
    expect(t.isOneStep()).toBe(true);
  });

  it("inserts an effect into the sound from the + on a cable inside its outline and from the + at its end", async () => {
    const t = mount(sounds());
    await fireEvent.click(screen.getByRole("button", { name: "Add an effect between Chorus on the Pad sound and Delay on the Pad sound" }));
    await fireEvent.click(within(screen.getByRole("dialog", { name: "Add an effect" })).getByText("Saturation"));
    expect(t.history.session()!.instruments![0]!.expression).toBe(`${SOUND_FX} chorus(0.3, 5, 0.3) -> saturate(0.4) -> delay(0.25, 0.3, 0.2)`);
    expect(t.isOneStep()).toBe(true);
    await fireEvent.click(screen.getByRole("button", { name: "Add an effect to the end of the Pad sound" }));
    await fireEvent.click(within(screen.getByRole("dialog", { name: "Add an effect" })).getByText("Saturation"));
    expect(t.history.session()!.instruments![0]!.expression).toBe(`${SOUND_FX} chorus(0.3, 5, 0.3) -> saturate(0.4) -> delay(0.25, 0.3, 0.2) -> saturate(0.4)`);
  });

  it("reorders a sound's own effects by dragging, as one undo step", async () => {
    const t = mount(sounds());
    const delay = t.rect(effectBoxId(PAD_SOUND, 1));
    await dragTo(screen.getByRole("button", { name: /^Chorus on the Pad sound\./ }), t.centre(effectBoxId(PAD_SOUND, 0)),
      { clientX: delay.x + delay.width - 4, clientY: delay.y + delay.height / 2 });
    expect(t.history.session()!.instruments![0]!.expression).toBe(`${SOUND_FX} delay(0.25, 0.3, 0.2) -> chorus(0.3, 5, 0.3)`);
    expect(t.isOneStep()).toBe(true);
  });

  it("removes a sound's own effect with Delete, as one undo step", async () => {
    const t = mount(sounds());
    await fireEvent.click(screen.getByRole("button", { name: /^Delay on the Pad sound\./ }));
    await fireEvent.keyDown(screen.getByRole("dialog", { name: "Patch canvas" }), { key: "Delete" });
    expect(t.history.session()!.instruments![0]!.expression).toBe(`${SOUND_FX} chorus(0.3, 5, 0.3)`);
    expect(t.isOneStep()).toBe(true);
  });

  it("moves a track effect into the sound, as one undo step", async () => {
    const t = mount(sounds());
    const chorus = t.rect(effectBoxId(PAD_SOUND, 0));
    await dragTo(screen.getByRole("button", { name: /^Overdrive on Pad\./ }), t.centre(effectBoxId(PAD_TRACK, 0)),
      { clientX: chorus.x - 4, clientY: chorus.y + chorus.height / 2 });
    const s = t.history.session()!;
    expect(s.instruments![0]!.expression).toBe(`${SOUND_FX} drive(0.3, 1) -> chorus(0.3, 5, 0.3) -> delay(0.25, 0.3, 0.2)`);
    expect(s.tracks[0]!.effects).toEqual([]);
    expect(t.isOneStep()).toBe(true);
  });

  it("moves a sound's own effect out onto the track", async () => {
    const t = mount(sounds());
    const fader = t.rect(faderBoxId(1));
    await dragTo(screen.getByRole("button", { name: /^Delay on the Pad sound\./ }), t.centre(effectBoxId(PAD_SOUND, 1)),
      { clientX: fader.x - 6, clientY: fader.y + fader.height / 2 });
    const s = t.history.session()!;
    expect(s.instruments![0]!.expression).toBe(`${SOUND_FX} chorus(0.3, 5, 0.3)`);
    expect(kinds(s.tracks[0]!.effects)).toEqual(["drive", "delay"]);
    expect(t.isOneStep()).toBe(true);
  });

  it("refuses to move an effect a curve moves into a sound, and says why during the drag", async () => {
    const t = mount(sounds());
    const before = t.history.session();
    const lpf = screen.getByRole("button", { name: /^Low-pass filter on Lead\./ });
    const from = t.centre(effectBoxId({ kind: "track", trackId: 3 }, 0));
    const into = t.centre(soundBoxId(3));
    await fireEvent.pointerDown(lpf, { button: 0, pointerId: 1, ...from });
    await fireEvent.pointerMove(window, { pointerId: 1, ...into });
    expect(screen.getByRole("status").textContent).toBe("A curve moves its cutoff. A sound cannot hold a curve.");
    await fireEvent.pointerUp(window, { pointerId: 1, ...into });
    expect(t.history.session()).toBe(before);
  });

  it("shows how many other phrases share the sound, and makes it private to the track from the menu", async () => {
    const t = mount(sounds());
    expect(t.container.querySelector('[data-shared-sound="1"]')!.textContent).toBe("Shared · 1 more");
    await fireEvent.click(screen.getByRole("button", { name: /^Chorus on the Pad sound\./ }));
    expect(screen.getByText(/also plays in 1 other phrase/)).toBeTruthy();
    await fireEvent.keyDown(document.body, { key: "Escape" });
    await fireEvent.click(screen.getByRole("button", { name: "Pad sound options" }));
    contextMenu()!.items.flatMap((item) => (item.type === "item" ? [item] : [])).find((item) => item.label === "Make a private copy")!.onSelect();
    const s = t.history.session()!;
    expect(s.patterns!.map((p) => p.instrument_id)).toEqual([2, 1]);
    expect(t.isOneStep()).toBe(true);
    expect(t.container.querySelector('[data-shared-sound="1"]')).toBeNull();
    // An edit now changes the private copy only.
    await fireEvent.click(screen.getByRole("button", { name: /^Delay on the Pad sound\./ }));
    await fireEvent.keyDown(screen.getByRole("dialog", { name: "Patch canvas" }), { key: "Delete" });
    expect(t.history.session()!.instruments!.map((i) => i.expression)).toEqual([PAD, `${SOUND_FX} chorus(0.3, 5, 0.3)`]);
  });
});
