// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";
import { choiceDialog, closeChoiceDialog } from "../choiceDialog";
import { closeContextMenu, contextMenu } from "../contextMenu";
import { clearCopiedEffects } from "../effectCopy";
import { createDefaultEffect } from "../effects";
import { readSoundExpressionEffects, writeSoundExpressionEffects } from "../soundExpressionEffects";
import { SOUND_CAPTION, type PanelPart, type PanelSubject } from "../trackPanel";
import { withDuckChanged, withTrackDuck } from "../trackDucks";
import type { EffectSpec, Session, Track } from "../types";
import TrackPanel, { type TrackPanelProps } from "./TrackPanel";

Element.prototype.scrollIntoView = vi.fn();
afterEach(() => { closeContextMenu(); closeChoiceDialog(); clearCopiedEffects(); cleanup(); });

const SOURCE = "saw(@pitch) -> adsr(0.01, 0.1, 0.8, 0.2)";
const fx = (kind: string, extra: Partial<EffectSpec> = {}): EffectSpec => ({ ...createDefaultEffect(kind), enabled: true, ...extra });
const kinds = (effects: readonly EffectSpec[] | undefined) => (effects ?? []).map((e) => e.kind);

function song(lead: Partial<Track> = {}): Session {
  return {
    bpm: 120, time_signature: [4, 4],
    tracks: [
      { id: 1, name: "Lead", instrument: SOURCE, clips: [], effects: [fx("lpf"), fx("compress")], ...lead },
      { id: 2, name: "Kick", instrument: "kick(0.5)", clips: [] },
    ],
    buses: [{ id: 1, name: "verb", inputs: [], effects: [fx("reverb")] }],
    master_effects: [fx("limit")],
  };
}

/** The panel on a song kept in a signal. Every edit lands in the signal, as
 *  the app's history does. The sound is the track's own sound. */
function mount(initial: Session, subject: PanelSubject = { kind: "track", trackId: 1 }, extra: Partial<TrackPanelProps> = {}) {
  const [session, setSession] = createSignal(initial);
  const [focus, setFocus] = createSignal<{ part: PanelPart; seq: number }>({ part: "sound", seq: 0 });
  const edits = vi.fn();
  const trackOf = () => (subject.kind === "track" ? session().tracks.find((t) => t.id === subject.trackId) : undefined);
  render(() => (
    <TrackPanel session={session()} subject={subject} focus={focus()}
      sound={trackOf() ? { name: trackOf()!.name, expression: trackOf()!.instrument } : undefined}
      onSoundChange={(expression) => { const id = trackOf()!.id; setSession((s) => ({ ...s, tracks: s.tracks.map((t) => (t.id === id ? { ...t, instrument: expression } : t)) })); }}
      onEdit={(update, options) => { edits(options); setSession((s) => update(s)); }}
      onOpenBus={() => {}} onBeginEdit={() => {}} onChangeVolume={() => {}} onChangePan={() => {}}
      onChangeTrackSends={() => {}} onSendToNewBus={() => {}} onAddDuck={() => {}} onChangeDuck={() => {}} onRemoveDuck={() => {}}
      onChangeBusLevel={() => {}} onChangeMasterVolume={() => {}} onClose={() => {}} {...extra} />
  ));
  return { session, edits, ask: (part: PanelPart) => setFocus((f) => ({ part, seq: f.seq + 1 })) };
}

const list = () => screen.getByRole("list", { name: /^Effects of / });
const rowNames = () => [...list().querySelectorAll("[data-effect-row]")].map((row) => row.getAttribute("data-effect-row"));
const rowOf = (label: string) => list().querySelector(`[data-effect-row="${label}"]`) as HTMLElement;
const captionOf = (group: "sound" | "own") => list().querySelector(`[data-caption="${group}"]`) as HTMLElement;
const menuLabels = () => contextMenu()!.items.flatMap((item) => (item.type === "item" ? [item.label] : []));
const chooseMenu = (label: string) => contextMenu()!.items.flatMap((item) => (item.type === "item" ? [item] : [])).find((item) => item.label === label)!.onSelect();

/** The row's line, where a press starts a drag. */
const lineOf = (label: string) => within(rowOf(label)).getByRole("button", { name: new RegExp(`^${label},`) });

/** Press on the row `from`, move over `onto`, and let go there. `half` is the
 *  half of `onto` under the pointer: jsdom puts every element at height 0. */
function pointerDrag(from: string, onto: Element, half: "upper" | "lower" = "upper", release = true) {
  const y = half === "upper" ? -1 : 1;
  document.elementFromPoint = () => onto;
  fireEvent.pointerDown(lineOf(from), { button: 0, clientX: 0, clientY: 50, pointerId: 1 });
  fireEvent.pointerMove(window, { clientX: 0, clientY: 30, pointerId: 1 });
  fireEvent.pointerMove(window, { clientX: 0, clientY: y, pointerId: 1 });
  if (release) fireEvent.pointerUp(window, { clientX: 0, clientY: y, pointerId: 1 });
}
const drag = (from: string, onto: Element) => pointerDrag(from, onto);

describe("the Track panel of a track", () => {
  it("shows the sound, the effects and the output, in that order", () => {
    mount(song());
    const parts = [...document.querySelectorAll("[data-part]")].map((part) => part.getAttribute("data-part"));
    expect(parts).toEqual(["sound", "effects", "output"]);
    expect(screen.getByText("This track only")).toBeTruthy();
  });

  it("shows one plain list when the sound has no effects", () => {
    mount(song());
    expect(rowNames()).toEqual(["Low-pass filter", "Compressor"]);
    expect(screen.queryByText(SOUND_CAPTION)).toBeNull();
    expect(screen.queryByText("On this track")).toBeNull();
  });

  it("lists the sound's effects under their caption, before the track's own", () => {
    mount(song({ instrument: writeSoundExpressionEffects(SOURCE, [fx("reverb")]) }));
    expect(rowNames()).toEqual(["Reverb", "Low-pass filter", "Compressor"]);
    expect(screen.getByText(SOUND_CAPTION)).toBeTruthy();
    expect(screen.getByText("On this track")).toBeTruthy();
    // An effect inside the sound always plays, so it has no switch.
    expect(within(rowOf("Reverb")).queryByRole("button", { name: /^Turn Reverb/ })).toBeNull();
    expect(within(rowOf("Low-pass filter")).getByRole("button", { name: "Turn Low-pass filter off" }).getAttribute("aria-pressed")).toBe("true");
  });

  it("shows each closed row's telling values, and opens one row at a time", () => {
    mount(song(), { kind: "track", trackId: 1 }, { onAutomate: () => {} });
    expect(within(rowOf("Low-pass filter")).getByRole("button", { name: "Low-pass filter, 2 kHz · resonance 0.4" })).toBeTruthy();
    expect(screen.queryByRole("slider", { name: "cutoff slider" })).toBeNull();
    fireEvent.click(within(rowOf("Low-pass filter")).getByRole("button", { name: /^Low-pass filter,/ }));
    expect(screen.getByRole("slider", { name: "cutoff slider" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Automate cutoff" })).toBeTruthy();
    fireEvent.click(within(rowOf("Compressor")).getByRole("button", { name: /^Compressor,/ }));
    expect(screen.queryByRole("slider", { name: "cutoff slider" })).toBeNull();
    expect(screen.getByRole("slider", { name: "threshold slider" })).toBeTruthy();
  });

  it("dims the picture of an effect that is off, and of a bypassed list", () => {
    const { session } = mount(song());
    fireEvent.click(lineOf("Low-pass filter"));
    const picture = () => rowOf("Low-pass filter").querySelector("[data-picture-frame]")!;
    expect(picture().getAttribute("data-off")).toBeNull();
    fireEvent.click(within(rowOf("Low-pass filter")).getByRole("button", { name: "Turn Low-pass filter off" }));
    expect(session().tracks[0]!.effects![0]!.enabled).toBe(false);
    expect(picture().getAttribute("data-off")).toBe("true");
    expect(within(rowOf("Low-pass filter")).getByText("Off. This effect does not play.")).toBeTruthy();
  });

  it("saves the sound as a preset from a button in the Sound part", () => {
    const save = vi.fn();
    mount(song(), { kind: "track", trackId: 1 }, { onSaveSoundPreset: save });
    fireEvent.click(screen.getByRole("button", { name: "Save as preset" }));
    expect(save).toHaveBeenCalledWith(SOURCE, "Lead");
  });

  it("switches an effect off from its row", () => {
    const { session } = mount(song());
    fireEvent.click(within(rowOf("Low-pass filter")).getByRole("button", { name: "Turn Low-pass filter off" }));
    expect(session().tracks[0]!.effects![0]!.enabled).toBe(false);
  });

  it("moves a track effect into the sound when it is dropped on the sound's caption", () => {
    const { session } = mount(song({ instrument: writeSoundExpressionEffects(SOURCE, [fx("reverb")]) }));
    drag("Compressor", captionOf("sound"));
    expect(kinds(session().tracks[0]!.effects)).toEqual(["lpf"]);
    expect(kinds(readSoundExpressionEffects(session().tracks[0]!.instrument).effects)).toEqual(["compress", "reverb"]);
    expect(rowNames()).toEqual(["Compressor", "Reverb", "Low-pass filter"]);
  });

  it("keeps the rows in place when a drag starts, and offers the sound as a drop box below them", () => {
    mount(song());
    pointerDrag("Compressor", rowOf("Low-pass filter"), "upper", false);
    expect(screen.queryByText(SOUND_CAPTION)).toBeNull();
    expect(list().firstElementChild?.getAttribute("data-effect-row")).toBe("Low-pass filter");
    expect(screen.getByText("Drop here to put it in the sound")).toBeTruthy();
    fireEvent.pointerUp(window, { clientX: 0, clientY: -1, pointerId: 1 });
    expect(screen.queryByText("Drop here to put it in the sound")).toBeNull();
  });

  it("keeps a row on the track when it is dragged to the top of the list", () => {
    const { session } = mount(song());
    drag("Compressor", rowOf("Low-pass filter"));
    expect(kinds(session().tracks[0]!.effects)).toEqual(["compress", "lpf"]);
    expect(readSoundExpressionEffects(session().tracks[0]!.instrument).effects).toEqual([]);
  });

  it("draws a line where the row will land", () => {
    mount(song({ effects: [fx("lpf"), fx("compress"), fx("chorus")] }));
    pointerDrag("Chorus", rowOf("Compressor"), "upper", false);
    expect(rowOf("Compressor").querySelector("[data-drop-line=before]")).toBeTruthy();
    document.elementFromPoint = () => rowOf("Low-pass filter");
    fireEvent.pointerMove(window, { clientX: 0, clientY: -1, pointerId: 1 });
    expect(rowOf("Low-pass filter").querySelector("[data-drop-line=before]")).toBeTruthy();
    expect(rowOf("Compressor").querySelector("[data-drop-line]")).toBeNull();
    fireEvent.pointerUp(window, { clientX: 0, clientY: -1, pointerId: 1 });
  });

  it("moves a row into the sound when it is dropped on the sound's drop box, which lights up", () => {
    const { session } = mount(song());
    pointerDrag("Compressor", document.body, "upper", false);
    const box = screen.getByText("Drop here to put it in the sound");
    document.elementFromPoint = () => box;
    fireEvent.pointerMove(window, { clientX: 0, clientY: -1, pointerId: 1 });
    expect(box.closest("[data-drop-into-sound]")!.getAttribute("data-lit")).toBe("true");
    fireEvent.pointerUp(window, { clientX: 0, clientY: -1, pointerId: 1 });
    expect(kinds(readSoundExpressionEffects(session().tracks[0]!.instrument).effects)).toEqual(["compress"]);
  });

  it("copies a row dropped on another track's header", () => {
    const header = document.createElement("div");
    header.setAttribute("data-track-id", "2");
    document.body.append(header);
    const { session } = mount(song());
    drag("Compressor", header);
    expect(kinds(session().tracks[1]!.effects)).toEqual(["compress"]);
    expect(kinds(session().tracks[0]!.effects)).toEqual(["lpf", "compress"]);
    header.remove();
  });

  it("copies a row dropped on the master strip to the master", () => {
    const strip = document.createElement("div");
    strip.setAttribute("data-master-strip", "");
    document.body.append(strip);
    const { session } = mount(song());
    drag("Compressor", strip);
    expect(kinds(session().master_effects)).toEqual(["limit", "compress"]);
    expect(kinds(session().tracks[0]!.effects)).toEqual(["lpf", "compress"]);
    strip.remove();
  });

  it("opens a row on a click that does not move", () => {
    mount(song());
    fireEvent.pointerDown(lineOf("Compressor"), { button: 0, clientX: 0, clientY: 50, pointerId: 1 });
    fireEvent.pointerUp(window, { clientX: 1, clientY: 50, pointerId: 1 });
    fireEvent.click(lineOf("Compressor"));
    expect(lineOf("Compressor").getAttribute("aria-expanded")).toBe("true");
  });

  it("moves a sound effect onto the track when it is dropped on the track's caption", () => {
    const { session } = mount(song({ instrument: writeSoundExpressionEffects(SOURCE, [fx("reverb")]) }));
    drag("Reverb", captionOf("own"));
    expect(kinds(session().tracks[0]!.effects)).toEqual(["reverb", "lpf", "compress"]);
    expect(readSoundExpressionEffects(session().tracks[0]!.instrument).effects).toEqual([]);
  });

  it("says why a switched-off effect cannot go into the sound, and changes nothing", () => {
    const { session } = mount(song({ effects: [fx("lpf", { enabled: false })] }));
    const before = session();
    pointerDrag("Low-pass filter", document.body, "upper", false);
    document.elementFromPoint = () => screen.getByText("Drop here to put it in the sound");
    fireEvent.pointerMove(window, { clientX: 0, clientY: -1, pointerId: 1 });
    fireEvent.pointerUp(window, { clientX: 0, clientY: -1, pointerId: 1 });
    expect(screen.getByRole("status").textContent).toBe("It is switched off. Every effect in a sound plays.");
    expect(session()).toBe(before);
  });

  it("moves an effect into the sound from its row's menu", () => {
    const { session } = mount(song());
    fireEvent.click(within(rowOf("Compressor")).getByRole("button", { name: "More for Compressor" }));
    expect(menuLabels()).toContain("Move into the sound");
    chooseMenu("Move into the sound");
    expect(kinds(session().tracks[0]!.effects)).toEqual(["lpf"]);
    expect(kinds(readSoundExpressionEffects(session().tracks[0]!.instrument).effects)).toEqual(["compress"]);
  });

  it("adds an effect to the end of the track's list and opens it", () => {
    const { session } = mount(song({ instrument: writeSoundExpressionEffects(SOURCE, [fx("reverb")]) }));
    fireEvent.click(screen.getByRole("button", { name: "+ Add effect" }));
    fireEvent.click(screen.getByText("Chorus"));
    expect(kinds(session().tracks[0]!.effects)).toEqual(["lpf", "compress", "chorus"]);
    expect(kinds(readSoundExpressionEffects(session().tracks[0]!.instrument).effects)).toEqual(["reverb"]);
    expect(within(rowOf("Chorus")).getByRole("button", { name: /^Chorus,/ }).getAttribute("aria-expanded")).toBe("true");
  });

  it("joins the undo step of a slider drag, and makes a typed value its own step", () => {
    const start = vi.fn(), end = vi.fn();
    const { edits } = mount(song(), { kind: "track", trackId: 1 }, { onGestureStart: start, onGestureEnd: end });
    fireEvent.click(within(rowOf("Low-pass filter")).getByRole("button", { name: /^Low-pass filter,/ }));
    const slider = screen.getByRole("slider", { name: "cutoff slider" });
    fireEvent.pointerDown(slider);
    fireEvent.input(slider, { target: { value: "0.5" } });
    expect(start).toHaveBeenCalledOnce();
    expect(edits).toHaveBeenLastCalledWith({ live: true });
    fireEvent.pointerUp(window);
    expect(end).toHaveBeenCalledOnce();
    const field = screen.getByRole("spinbutton", { name: "cutoff value" });
    fireEvent.focus(field);
    fireEvent.input(field, { target: { value: "440" } });
    fireEvent.keyDown(field, { key: "Enter" });
    expect(edits).toHaveBeenLastCalledWith({ live: false });
  });

  it("shows a shared chain at the top of the track's effects, with Make unique", () => {
    const unique = vi.fn();
    const shared = [fx("lpf")];
    const s: Session = { ...song({ effect_chain_id: 3, effects: shared }), effect_chains: [{ id: 3, effects: shared }] };
    s.tracks[1] = { ...s.tracks[1]!, effect_chain_id: 3, effects: shared };
    mount(s, { kind: "track", trackId: 1 }, { onMakeChainUnique: unique });
    expect(screen.getByText("Shared chain · 2 tracks")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Make unique" }));
    expect(unique).toHaveBeenCalledOnce();
  });

  it("offers Share chain, Bypass all and Save as chain in the effects menu", () => {
    const save = vi.fn();
    const { session } = mount(song(), { kind: "track", trackId: 1 }, { onShareChain: () => {}, onSaveChain: save });
    fireEvent.click(screen.getByRole("button", { name: "More for the effects" }));
    expect(menuLabels()).toEqual(["Copy all effects", "Paste effects", "Copy effects to…", "Link effects with…", "Bypass all", "Turn all off", "Save as chain…"]);
    chooseMenu("Bypass all");
    expect(session().tracks[0]!.fx_bypass).toBe(true);
    expect(screen.getByText("Bypassed. These effects do not play.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "More for the effects" }));
    chooseMenu("Save as chain…");
    expect(save).toHaveBeenCalledWith(session().tracks[0]!.effects, "Lead effects");
  });

  it("shows a drum voice's setting and offers no envelope or filter for it", () => {
    mount(song(), { kind: "track", trackId: 2 });
    expect(screen.getByRole("figure", { name: "Kick drum" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Add envelope" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Add filter" })).toBeNull();
  });

  it("shows the track's fader and pan, and that it goes to the master", () => {
    mount(song({ volume: 1, pan: -0.5 }));
    const output = screen.getByRole("region", { name: "Output" });
    expect(within(output).getByRole("slider", { name: "Volume" })).toBeTruthy();
    expect(within(output).getByRole("slider", { name: "Pan" }).getAttribute("aria-valuetext")).toBe("L50");
    expect(within(output).getByText("Master")).toBeTruthy();
    expect(within(output).getByRole("button", { name: "Add a send from Lead" })).toBeTruthy();
  });

  it("opens the part a request asks for, also when it was closed", async () => {
    const { ask } = mount(song());
    fireEvent.click(screen.getByRole("button", { name: "Effects part" }));
    expect(screen.queryByRole("list", { name: /^Effects of / })).toBeNull();
    ask("effects");
    await Promise.resolve();
    expect(screen.getByRole("list", { name: /^Effects of / })).toBeTruthy();
    expect(document.querySelector("[data-current]")!.getAttribute("data-part")).toBe("effects");
    ask("output");
    await Promise.resolve();
    expect(document.querySelector("[data-current]")!.getAttribute("data-part")).toBe("output");
  });
});

describe("copying effects from the Track panel", () => {
  it("copies one effect from its row's menu and pastes it on a bus", () => {
    mount(song());
    fireEvent.click(within(rowOf("Compressor")).getByRole("button", { name: "More for Compressor" }));
    chooseMenu("Copy");
    cleanup();
    const { session } = mount(song(), { kind: "bus", busId: 1 });
    fireEvent.click(screen.getByRole("button", { name: "More for the effects" }));
    chooseMenu("Paste effects");
    expect(kinds(session().buses![0]!.effects)).toEqual(["reverb", "compress"]);
    expect(screen.getByRole("status").textContent).toBe("Added 1 effect to Bus verb.");
  });

  it("copies all effects and pastes them on the master with ⌘V", () => {
    mount(song());
    fireEvent.click(screen.getByRole("button", { name: "More for the effects" }));
    chooseMenu("Copy all effects");
    cleanup();
    const { session } = mount(song(), { kind: "master" });
    fireEvent.keyDown(screen.getByRole("region", { name: /^Track panel/ }), { key: "v", metaKey: true });
    expect(kinds(session().master_effects)).toEqual(["limit", "lpf", "compress"]);
  });

  it("copies the focused effect row with ⌘C", () => {
    mount(song());
    const name = within(rowOf("Low-pass filter")).getByRole("button", { name: /^Low-pass filter,/ });
    name.focus();
    fireEvent.keyDown(name, { key: "c", metaKey: true });
    cleanup();
    const { session } = mount(song(), { kind: "track", trackId: 2 });
    fireEvent.keyDown(screen.getByRole("region", { name: /^Track panel/ }), { key: "v", metaKey: true });
    expect(kinds(session().tracks[1]!.effects)).toEqual(["lpf"]);
  });

  it("has no paste before anything is copied", () => {
    mount(song());
    fireEvent.click(screen.getByRole("button", { name: "More for the effects" }));
    const paste = contextMenu()!.items.find((item) => item.type === "item" && item.label === "Paste effects");
    expect(paste && paste.type === "item" && paste.disabled).toBe(true);
  });

  it("copies the track's effects to another track it is given", () => {
    const { session } = mount(song());
    fireEvent.click(screen.getByRole("button", { name: "More for the effects" }));
    chooseMenu("Copy effects to…");
    expect(menuLabels()).toEqual(["Kick", "Bus verb", "Master"]);
    chooseMenu("Kick");
    expect(kinds(session().tracks[1]!.effects)).toEqual(["lpf", "compress"]);
    expect(kinds(session().tracks[0]!.effects)).toEqual(["lpf", "compress"]);
  });

  it("asks before it links two tracks' effects, and says what linking does", async () => {
    const share = vi.fn();
    mount(song(), { kind: "track", trackId: 1 }, { onShareChain: share });
    fireEvent.click(screen.getByRole("button", { name: "More for the effects" }));
    chooseMenu("Link effects with…");
    chooseMenu("Kick");
    const dialog = choiceDialog()!.request;
    expect(dialog.title).toBe("Link the effects of Lead and Kick?");
    expect(dialog.message).toContain("a change on either track changes both");
    expect(share).not.toHaveBeenCalled();
    closeChoiceDialog("confirm");
    await Promise.resolve(); await Promise.resolve();
    expect(share).toHaveBeenCalledWith(2);
  });

  it("lists saved chains in the Add effect picker and adds a chain's effects", () => {
    const { session } = mount(song(), { kind: "track", trackId: 1 }, {
      savedChains: [{ name: "Warm vocal", description: "EQ → Reverb", chain: [fx("eq"), fx("reverb")] }],
    });
    fireEvent.click(screen.getByRole("button", { name: "+ Add effect" }));
    expect(screen.getByText("Saved chains")).toBeTruthy();
    fireEvent.click(screen.getByText("Warm vocal"));
    expect(kinds(session().tracks[0]!.effects)).toEqual(["lpf", "compress", "eq", "reverb"]);
  });

  it("finds a saved chain by its name in the picker's filter", () => {
    mount(song(), { kind: "track", trackId: 1 }, {
      savedChains: [{ name: "Warm vocal", description: "EQ → Reverb", chain: [fx("eq")] }],
    });
    fireEvent.click(screen.getByRole("button", { name: "+ Add effect" }));
    fireEvent.input(screen.getByRole("textbox", { name: "Filter effects" }), { target: { value: "warm" } });
    expect(screen.getByText("Warm vocal")).toBeTruthy();
  });
});

describe("the Track panel of a bus fed by sends", () => {
  it("adds a reverb fully wet, and says why", () => {
    const s = song();
    s.tracks[0] = { ...s.tracks[0]!, sends: [{ bus: "verb", gain_db: -12 }] };
    s.buses = [{ id: 1, name: "verb", inputs: [], effects: [] }];
    const { session } = mount(s, { kind: "bus", busId: 1 });
    fireEvent.click(screen.getByRole("button", { name: "+ Add effect" }));
    fireEvent.click(screen.getByText("Reverb"));
    expect(session().buses![0]!.effects![0]!.params[2]).toBe(1);
    expect(screen.getByRole("status").textContent).toMatch(/fully wet/);
  });

  it("keeps a reverb's own mix on a bus nothing sends to", () => {
    const s = song();
    s.buses = [{ id: 1, name: "verb", inputs: [1], effects: [] }];
    const { session } = mount(s, { kind: "bus", busId: 1 });
    fireEvent.click(screen.getByRole("button", { name: "+ Add effect" }));
    fireEvent.click(screen.getByText("Reverb"));
    expect(session().buses![0]!.effects![0]!.params[2]).toBe(0.3);
  });
});

describe("Change… in the Track panel", () => {
  it("takes the focus when it opens the sound picker, so closing the picker can return to it", () => {
    // A click does not focus a button in every browser, such as Safari.
    let focusedWhenOpened: Element | null = null;
    const onTrySounds = vi.fn(() => { focusedWhenOpened = document.activeElement; });
    mount(song(), { kind: "track", trackId: 1 }, { onTrySounds });
    const change = screen.getByRole("button", { name: "Change…" });
    fireEvent.click(change);
    expect(onTrySounds).toHaveBeenCalledOnce();
    expect(focusedWhenOpened).toBe(change);
  });
});

describe("Escape in the Track panel", () => {
  it("leaves a text field and keeps the panel open", () => {
    const onClose = vi.fn();
    mount(song(), { kind: "track", trackId: 1 }, { onClose });
    const field = document.querySelector<HTMLInputElement>("[role=region] input[type=text], [role=region] input:not([type])")!;
    expect(field).toBeTruthy();
    field.focus();
    fireEvent.keyDown(field, { key: "Escape" });
    expect(onClose).not.toHaveBeenCalled();
    expect(document.activeElement).not.toBe(field);
  });

  it("closes the panel when nothing inside it is open", () => {
    const onClose = vi.fn();
    mount(song(), { kind: "track", trackId: 1 }, { onClose });
    fireEvent.keyDown(document.querySelector("[role=region]")!, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});

describe("the Track panel of a bus and of the master", () => {
  it("shows a bus's effects and output, without a sound or curves", () => {
    mount(song(), { kind: "bus", busId: 1 });
    const parts = [...document.querySelectorAll("[data-part]")].map((part) => part.getAttribute("data-part"));
    expect(parts).toEqual(["effects", "output"]);
    expect(screen.getByRole("heading", { name: "Bus verb" })).toBeTruthy();
    expect(rowNames()).toEqual(["Reverb"]);
    fireEvent.click(within(rowOf("Reverb")).getByRole("button", { name: /^Reverb,/ }));
    expect(screen.queryByRole("button", { name: /^Automate / })).toBeNull();
    expect(within(screen.getByRole("region", { name: "Output" })).getByRole("slider", { name: "Level" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "More for the effects" }));
    expect(menuLabels()).not.toContain("Bypass all");
    expect(menuLabels()).not.toContain("Share chain");
  });

  it("shows the master's effects with curves and a bypass, and its volume", () => {
    const automate = vi.fn();
    const { session } = mount(song(), { kind: "master" }, { onAutomate: automate });
    expect([...document.querySelectorAll("[data-part]")].map((part) => part.getAttribute("data-part"))).toEqual(["effects", "output"]);
    expect(rowNames()).toEqual(["Limiter"]);
    fireEvent.click(within(rowOf("Limiter")).getByRole("button", { name: /^Limiter,/ }));
    fireEvent.click(screen.getAllByRole("button", { name: /^Automate / })[0]!);
    expect(automate).toHaveBeenCalledWith(0, 0);
    fireEvent.click(screen.getByRole("button", { name: "More for the effects" }));
    chooseMenu("Bypass all");
    expect(session().master_fx_bypass).toBe(true);
    expect(within(screen.getByRole("region", { name: "Output" })).getByText("The output")).toBeTruthy();
  });
});

describe("the Output part's volume and pan", () => {
  const fadeIn = { volume: [{ beat: 0, value: 0.55 }, { beat: 16, value: 0.82 }] };

  it("says a curve sets the volume, and opens that curve in one click", () => {
    const onOpenTrackCurve = vi.fn();
    mount(song({ automation: fadeIn }), undefined, { onOpenTrackCurve });
    const output = screen.getByRole("region", { name: "Output" });
    expect(within(output).getByRole<HTMLInputElement>("slider", { name: "Volume" }).disabled).toBe(true);
    expect(within(output).getByRole<HTMLInputElement>("textbox", { name: "Volume value" }).value).toBe("curve");
    fireEvent.click(within(output).getByRole("button", { name: "Show Lead volume curve" }));
    expect(onOpenTrackCurve).toHaveBeenCalledWith(1, "volume");
  });

  it("offers to automate the pan from its button and its right-click menu", () => {
    const onOpenTrackCurve = vi.fn();
    mount(song(), undefined, { onOpenTrackCurve });
    const output = screen.getByRole("region", { name: "Output" });
    fireEvent.contextMenu(within(output).getByRole("slider", { name: "Pan" }));
    expect(menuLabels()).toEqual(["Reset to centre", "Type a value…", "Automate pan"]);
    chooseMenu("Automate pan");
    expect(onOpenTrackCurve).toHaveBeenCalledWith(1, "pan");
    expect(within(output).getByRole("button", { name: "Automate Lead pan" })).toBeTruthy();
  });
});

describe("the curve the track's lane shows", () => {
  it("is named at the top of the panel, and follows the lane when another curve replaces it", () => {
    const [session, setSession] = createSignal(song({ effects: [fx("equalizer")], automation_view: "fx:0:0" }));
    const [focus] = createSignal<{ part: PanelPart; seq: number }>({ part: "effects", seq: 0 });
    render(() => (
      <TrackPanel session={session()} subject={{ kind: "track", trackId: 1 }} focus={focus()}
        sound={{ name: "Lead", expression: SOURCE }} onSoundChange={() => {}} onEdit={() => {}}
        onOpenBus={() => {}} onBeginEdit={() => {}} onChangeVolume={() => {}} onChangePan={() => {}}
        onChangeTrackSends={() => {}} onSendToNewBus={() => {}} onAddDuck={() => {}} onChangeDuck={() => {}} onRemoveDuck={() => {}}
        onChangeBusLevel={() => {}} onChangeMasterVolume={() => {}} onClose={() => {}} />
    ));
    expect(screen.getByRole("status", { name: "Curve in the lane" }).textContent).toBe("The lane shows the EQ · low cut frequency curve");
    setSession((s) => ({ ...s, tracks: s.tracks.map((t) => (t.id === 1 ? { ...t, automation_view: "volume" } : t)) }));
    expect(screen.getByRole("status", { name: "Curve in the lane" }).textContent).toBe("The lane shows the Volume curve");
    setSession((s) => ({ ...s, tracks: s.tracks.map((t) => (t.id === 1 ? { ...t, automation_view: undefined } : t)) }));
    expect(screen.queryByRole("status", { name: "Curve in the lane" })).toBeNull();
  });
});

describe("what the panel shows", () => {
  it("says it shows a track, a sound or a bus", () => {
    mount(song());
    expect(screen.getByRole("heading", { level: 2 }).textContent).toBe("TrackLead");
    cleanup();
    mount(song(), { kind: "sound" }, { sound: { name: "Saw Lead", expression: SOURCE, usageCount: 2 }, playedBy: [] });
    expect(screen.getByRole("heading", { level: 2 }).textContent).toBe("SoundSaw Lead");
  });

  it("names the tracks that play a sound, each a way to that track's panel", () => {
    const onOpenTrack = vi.fn();
    mount(song(), { kind: "sound" }, { sound: { name: "Saw Lead", expression: SOURCE, usageCount: 2 }, playedBy: [{ id: 1, name: "Lead" }, { id: 2, name: "Kick" }], onOpenTrack });
    const line = screen.getByRole("group", { name: "Tracks that play this sound" });
    expect(line.textContent).toContain("Played by");
    fireEvent.click(within(line).getByRole("button", { name: "Open the track Kick" }));
    expect(onOpenTrack).toHaveBeenCalledWith(2);
  });

  it("says the sound's effects are in the sound", () => {
    mount(song(), { kind: "sound" }, { sound: { name: "Saw Lead", expression: writeSoundExpressionEffects(SOURCE, [fx("lpf")]), usageCount: 2 } });
    expect(captionOf("sound").textContent).toBe(SOUND_CAPTION);
  });
});

describe("a kit pad ducks another track", () => {
  const KIT = 'kit {\n  C2: pad("Kick", kick(0.72)),\n  F#2: pad("Closed hat", hat(0.035)),\n}';
  const drumsSong = (): Session => ({
    bpm: 120, time_signature: [4, 4],
    tracks: [
      { id: 1, name: "Drums", instrument: KIT, clips: [] },
      { id: 2, name: "Keys", instrument: SOURCE, clips: [] },
      { id: 3, name: "Sub bass", instrument: SOURCE, clips: [] },
      { id: 4, name: "Folder", instrument: "", clips: [], is_group: true },
    ],
  });

  /** The drums' panel, with ducks that land in the song as the app adds,
   *  changes and removes them. */
  function mountDrums(initial = drumsSong()) {
    const [session, setSession] = createSignal(initial);
    const onAddDuck = vi.fn((targetId: number, triggerId: number, pad?: number) => setSession((s) => {
      const target = s.tracks.find((t) => t.id === targetId)!, trigger = s.tracks.find((t) => t.id === triggerId)!;
      return { ...s, ducks: withTrackDuck(s.ducks ?? [], target, trigger, pad) };
    }));
    const drums = () => session().tracks[0]!;
    render(() => (
      <TrackPanel session={session()} subject={{ kind: "track", trackId: 1 }} focus={{ part: "sound", seq: 0 }}
        sound={{ name: drums().name, expression: drums().instrument }}
        onSoundChange={() => {}} onEdit={() => {}}
        onOpenBus={() => {}} onBeginEdit={() => {}} onChangeVolume={() => {}} onChangePan={() => {}}
        onChangeTrackSends={() => {}} onSendToNewBus={() => {}} onAddDuck={onAddDuck}
        onChangeDuck={(index, patch) => setSession((s) => ({ ...s, ducks: withDuckChanged(s.ducks ?? [], index, patch) }))}
        onRemoveDuck={(index) => setSession((s) => ({ ...s, ducks: (s.ducks ?? []).filter((_, at) => at !== index) }))}
        onChangeBusLevel={() => {}} onChangeMasterVolume={() => {}} onClose={() => {}} />
    ));
    return { session, onAddDuck };
  }
  const padRow = (pitch: number) => document.querySelector(`[data-pad-pitch="${pitch}"]`) as HTMLElement;

  it("offers on each pad to duck another track, the bass first", () => {
    mountDrums();
    fireEvent.click(within(padRow(36)).getByRole("button", { name: "Duck another track while Kick plays" }));
    expect(menuLabels()).toEqual(["While Kick plays, make quieter:", "Sub bass", "Keys"]);
    expect(contextMenu()!.items.find((item) => item.type === "item" && item.label === "Sub bass")).toMatchObject({ hint: "Suggested" });
  });

  it("ducks the picked track on that pad alone, and shows the duck on the pad", async () => {
    const { session, onAddDuck } = mountDrums();
    fireEvent.click(within(padRow(36)).getByRole("button", { name: "Duck another track while Kick plays" }));
    chooseMenu("Sub bass");
    expect(onAddDuck).toHaveBeenCalledWith(3, 1, 36);
    expect(session().ducks).toEqual([expect.objectContaining({ trigger: "t_1", trigger_pad: 36, target: "t_3" })]);

    const chip = await within(padRow(36)).findByRole("button", { name: /^ducks Sub bass −8 dB\./ });
    expect(chip.textContent).toContain("Sub bass");
    expect(within(padRow(42)).queryByRole("button", { name: /^ducks / })).toBeNull();
    // The duck's own settings open from the pad.
    fireEvent.click(chip);
    expect(screen.getByRole("dialog", { name: "Duck from Drums · Kick" })).toBeTruthy();
  });

  it("does not offer a track the pad already ducks", () => {
    mountDrums({ ...drumsSong(), ducks: [{ trigger: "t_1", trigger_pad: 36, target: "t_3", amount_db: -8 }] });
    fireEvent.click(within(padRow(36)).getByRole("button", { name: "Duck another track while Kick plays" }));
    expect(contextMenu()!.items.find((item) => item.type === "item" && item.label === "Sub bass")).toMatchObject({ disabled: true, hint: "Already" });
    expect(contextMenu()!.items.find((item) => item.type === "item" && item.label === "Keys")).not.toMatchObject({ disabled: true });
  });
});
