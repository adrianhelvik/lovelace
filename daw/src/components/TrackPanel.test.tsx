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
const dragHandleOf = (label: string) => rowOf(label).querySelector("[draggable=true]") as HTMLElement;
const captionOf = (group: "sound" | "own") => list().querySelector(`[data-caption="${group}"]`) as HTMLElement;
const transfer = () => ({ types: [] as string[], data: {} as Record<string, string>, dropEffect: "", effectAllowed: "",
  setData(type: string, value: string) { this.data[type] = value; this.types.push(type); }, getData(type: string) { return this.data[type] ?? ""; } });
const menuLabels = () => contextMenu()!.items.flatMap((item) => (item.type === "item" ? [item.label] : []));
const chooseMenu = (label: string) => contextMenu()!.items.flatMap((item) => (item.type === "item" ? [item] : [])).find((item) => item.label === label)!.onSelect();

async function drag(from: string, onto: HTMLElement) {
  const data = transfer();
  await fireEvent.dragStart(dragHandleOf(from), { dataTransfer: data });
  await fireEvent.dragOver(onto, { dataTransfer: data });
  await fireEvent.drop(onto, { dataTransfer: data });
  await fireEvent.dragEnd(dragHandleOf(from) ?? onto, { dataTransfer: data });
}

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

  it("shows each closed row's telling values, and opens one row at a time", async () => {
    mount(song(), { kind: "track", trackId: 1 }, { onAutomate: () => {} });
    expect(within(rowOf("Low-pass filter")).getByRole("button", { name: "Low-pass filter, 2 kHz · resonance 0.4" })).toBeTruthy();
    expect(screen.queryByRole("slider", { name: "cutoff slider" })).toBeNull();
    await fireEvent.click(within(rowOf("Low-pass filter")).getByRole("button", { name: /^Low-pass filter,/ }));
    expect(screen.getByRole("slider", { name: "cutoff slider" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Automate cutoff" })).toBeTruthy();
    await fireEvent.click(within(rowOf("Compressor")).getByRole("button", { name: /^Compressor,/ }));
    expect(screen.queryByRole("slider", { name: "cutoff slider" })).toBeNull();
    expect(screen.getByRole("slider", { name: "threshold slider" })).toBeTruthy();
  });

  it("switches an effect off from its row", async () => {
    const { session } = mount(song());
    await fireEvent.click(within(rowOf("Low-pass filter")).getByRole("button", { name: "Turn Low-pass filter off" }));
    expect(session().tracks[0]!.effects![0]!.enabled).toBe(false);
  });

  it("moves a track effect into the sound when it is dropped on the sound's caption", async () => {
    const { session } = mount(song({ instrument: writeSoundExpressionEffects(SOURCE, [fx("reverb")]) }));
    await drag("Compressor", captionOf("sound"));
    expect(kinds(session().tracks[0]!.effects)).toEqual(["lpf"]);
    expect(kinds(readSoundExpressionEffects(session().tracks[0]!.instrument).effects)).toEqual(["compress", "reverb"]);
    expect(rowNames()).toEqual(["Compressor", "Reverb", "Low-pass filter"]);
  });

  it("shows the sound's caption while a row is dragged on a simple track", async () => {
    mount(song());
    const data = transfer();
    await fireEvent.dragStart(dragHandleOf("Compressor"), { dataTransfer: data });
    expect(screen.getByText(SOUND_CAPTION)).toBeTruthy();
    await fireEvent.dragEnd(dragHandleOf("Compressor"), { dataTransfer: data });
    expect(screen.queryByText(SOUND_CAPTION)).toBeNull();
  });

  it("moves a sound effect onto the track when it is dropped on the track's caption", async () => {
    const { session } = mount(song({ instrument: writeSoundExpressionEffects(SOURCE, [fx("reverb")]) }));
    await drag("Reverb", captionOf("own"));
    expect(kinds(session().tracks[0]!.effects)).toEqual(["reverb", "lpf", "compress"]);
    expect(readSoundExpressionEffects(session().tracks[0]!.instrument).effects).toEqual([]);
  });

  it("says why a switched-off effect cannot go into the sound, and changes nothing", async () => {
    const { session } = mount(song({ effects: [fx("lpf", { enabled: false })] }));
    const before = session();
    const data = transfer();
    await fireEvent.dragStart(dragHandleOf("Low-pass filter"), { dataTransfer: data });
    await fireEvent.dragOver(captionOf("sound"), { dataTransfer: data });
    await fireEvent.drop(captionOf("sound"), { dataTransfer: data });
    expect(screen.getByRole("status").textContent).toBe("It is switched off. Every effect in a sound plays.");
    expect(session()).toBe(before);
  });

  it("moves an effect into the sound from its row's menu", async () => {
    const { session } = mount(song());
    await fireEvent.click(within(rowOf("Compressor")).getByRole("button", { name: "More for Compressor" }));
    expect(menuLabels()).toContain("Move into the sound");
    chooseMenu("Move into the sound");
    expect(kinds(session().tracks[0]!.effects)).toEqual(["lpf"]);
    expect(kinds(readSoundExpressionEffects(session().tracks[0]!.instrument).effects)).toEqual(["compress"]);
  });

  it("adds an effect to the end of the track's list and opens it", async () => {
    const { session } = mount(song({ instrument: writeSoundExpressionEffects(SOURCE, [fx("reverb")]) }));
    await fireEvent.click(screen.getByRole("button", { name: "+ Add effect" }));
    await fireEvent.click(screen.getByText("Chorus"));
    expect(kinds(session().tracks[0]!.effects)).toEqual(["lpf", "compress", "chorus"]);
    expect(kinds(readSoundExpressionEffects(session().tracks[0]!.instrument).effects)).toEqual(["reverb"]);
    expect(within(rowOf("Chorus")).getByRole("button", { name: /^Chorus,/ }).getAttribute("aria-expanded")).toBe("true");
  });

  it("joins the undo step of a slider drag, and makes a typed value its own step", async () => {
    const start = vi.fn(), end = vi.fn();
    const { edits } = mount(song(), { kind: "track", trackId: 1 }, { onGestureStart: start, onGestureEnd: end });
    await fireEvent.click(within(rowOf("Low-pass filter")).getByRole("button", { name: /^Low-pass filter,/ }));
    const slider = screen.getByRole("slider", { name: "cutoff slider" });
    await fireEvent.pointerDown(slider);
    await fireEvent.input(slider, { target: { value: "0.5" } });
    expect(start).toHaveBeenCalledOnce();
    expect(edits).toHaveBeenLastCalledWith({ live: true });
    await fireEvent.pointerUp(window);
    expect(end).toHaveBeenCalledOnce();
    const field = screen.getByRole("spinbutton", { name: "cutoff value" });
    await fireEvent.focus(field);
    await fireEvent.input(field, { target: { value: "440" } });
    await fireEvent.keyDown(field, { key: "Enter" });
    expect(edits).toHaveBeenLastCalledWith({ live: false });
  });

  it("shows a shared chain at the top of the track's effects, with Make unique", async () => {
    const unique = vi.fn();
    const shared = [fx("lpf")];
    const s: Session = { ...song({ effect_chain_id: 3, effects: shared }), effect_chains: [{ id: 3, effects: shared }] };
    s.tracks[1] = { ...s.tracks[1]!, effect_chain_id: 3, effects: shared };
    mount(s, { kind: "track", trackId: 1 }, { onMakeChainUnique: unique });
    expect(screen.getByText("Shared chain · 2 tracks")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "Make unique" }));
    expect(unique).toHaveBeenCalledOnce();
  });

  it("offers Share chain, Bypass all and Save as chain in the effects menu", async () => {
    const save = vi.fn();
    const { session } = mount(song(), { kind: "track", trackId: 1 }, { onShareChain: () => {}, onSaveChain: save });
    await fireEvent.click(screen.getByRole("button", { name: "More for the effects" }));
    expect(menuLabels()).toEqual(["Copy all effects", "Paste effects", "Copy effects to…", "Link effects with…", "Bypass all", "Turn all off", "Save as chain…"]);
    chooseMenu("Bypass all");
    expect(session().tracks[0]!.fx_bypass).toBe(true);
    expect(screen.getByText("Bypassed. These effects do not play.")).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "More for the effects" }));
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
    await fireEvent.click(screen.getByRole("button", { name: "Effects part" }));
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
  it("copies one effect from its row's menu and pastes it on a bus", async () => {
    mount(song());
    await fireEvent.click(within(rowOf("Compressor")).getByRole("button", { name: "More for Compressor" }));
    chooseMenu("Copy");
    cleanup();
    const { session } = mount(song(), { kind: "bus", busId: 1 });
    await fireEvent.click(screen.getByRole("button", { name: "More for the effects" }));
    chooseMenu("Paste effects");
    expect(kinds(session().buses![0]!.effects)).toEqual(["reverb", "compress"]);
    expect(screen.getByRole("status").textContent).toBe("Added 1 effect to Bus verb.");
  });

  it("copies all effects and pastes them on the master with ⌘V", async () => {
    mount(song());
    await fireEvent.click(screen.getByRole("button", { name: "More for the effects" }));
    chooseMenu("Copy all effects");
    cleanup();
    const { session } = mount(song(), { kind: "master" });
    await fireEvent.keyDown(screen.getByRole("region", { name: /^Track panel/ }), { key: "v", metaKey: true });
    expect(kinds(session().master_effects)).toEqual(["limit", "lpf", "compress"]);
  });

  it("copies the focused effect row with ⌘C", async () => {
    mount(song());
    const name = within(rowOf("Low-pass filter")).getByRole("button", { name: /^Low-pass filter,/ });
    name.focus();
    await fireEvent.keyDown(name, { key: "c", metaKey: true });
    cleanup();
    const { session } = mount(song(), { kind: "track", trackId: 2 });
    await fireEvent.keyDown(screen.getByRole("region", { name: /^Track panel/ }), { key: "v", metaKey: true });
    expect(kinds(session().tracks[1]!.effects)).toEqual(["lpf"]);
  });

  it("has no paste before anything is copied", async () => {
    mount(song());
    await fireEvent.click(screen.getByRole("button", { name: "More for the effects" }));
    const paste = contextMenu()!.items.find((item) => item.type === "item" && item.label === "Paste effects");
    expect(paste && paste.type === "item" && paste.disabled).toBe(true);
  });

  it("copies the track's effects to another track it is given", async () => {
    const { session } = mount(song());
    await fireEvent.click(screen.getByRole("button", { name: "More for the effects" }));
    chooseMenu("Copy effects to…");
    expect(menuLabels()).toEqual(["Kick", "Bus verb", "Master"]);
    chooseMenu("Kick");
    expect(kinds(session().tracks[1]!.effects)).toEqual(["lpf", "compress"]);
    expect(kinds(session().tracks[0]!.effects)).toEqual(["lpf", "compress"]);
  });

  it("asks before it links two tracks' effects, and says what linking does", async () => {
    const share = vi.fn();
    mount(song(), { kind: "track", trackId: 1 }, { onShareChain: share });
    await fireEvent.click(screen.getByRole("button", { name: "More for the effects" }));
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

  it("lists saved chains in the Add effect picker and adds a chain's effects", async () => {
    const { session } = mount(song(), { kind: "track", trackId: 1 }, {
      savedChains: [{ name: "Warm vocal", description: "EQ → Reverb", chain: [fx("eq"), fx("reverb")] }],
    });
    await fireEvent.click(screen.getByRole("button", { name: "+ Add effect" }));
    expect(screen.getByText("Saved chains")).toBeTruthy();
    await fireEvent.click(screen.getByText("Warm vocal"));
    expect(kinds(session().tracks[0]!.effects)).toEqual(["lpf", "compress", "eq", "reverb"]);
  });

  it("finds a saved chain by its name in the picker's filter", async () => {
    mount(song(), { kind: "track", trackId: 1 }, {
      savedChains: [{ name: "Warm vocal", description: "EQ → Reverb", chain: [fx("eq")] }],
    });
    await fireEvent.click(screen.getByRole("button", { name: "+ Add effect" }));
    await fireEvent.input(screen.getByRole("textbox", { name: "Filter effects" }), { target: { value: "warm" } });
    expect(screen.getByText("Warm vocal")).toBeTruthy();
  });
});

describe("the Track panel of a bus and of the master", () => {
  it("shows a bus's effects and output, without a sound or curves", async () => {
    mount(song(), { kind: "bus", busId: 1 });
    const parts = [...document.querySelectorAll("[data-part]")].map((part) => part.getAttribute("data-part"));
    expect(parts).toEqual(["effects", "output"]);
    expect(screen.getByRole("heading", { name: "Bus verb" })).toBeTruthy();
    expect(rowNames()).toEqual(["Reverb"]);
    await fireEvent.click(within(rowOf("Reverb")).getByRole("button", { name: /^Reverb,/ }));
    expect(screen.queryByRole("button", { name: /^Automate / })).toBeNull();
    expect(within(screen.getByRole("region", { name: "Output" })).getByRole("slider", { name: "Level" })).toBeTruthy();
    await fireEvent.click(screen.getByRole("button", { name: "More for the effects" }));
    expect(menuLabels()).not.toContain("Bypass all");
    expect(menuLabels()).not.toContain("Share chain");
  });

  it("shows the master's effects with curves and a bypass, and its volume", async () => {
    const automate = vi.fn();
    const { session } = mount(song(), { kind: "master" }, { onAutomate: automate });
    expect([...document.querySelectorAll("[data-part]")].map((part) => part.getAttribute("data-part"))).toEqual(["effects", "output"]);
    expect(rowNames()).toEqual(["Limiter"]);
    await fireEvent.click(within(rowOf("Limiter")).getByRole("button", { name: /^Limiter,/ }));
    await fireEvent.click(screen.getAllByRole("button", { name: /^Automate / })[0]!);
    expect(automate).toHaveBeenCalledWith(0, 0);
    await fireEvent.click(screen.getByRole("button", { name: "More for the effects" }));
    chooseMenu("Bypass all");
    expect(session().master_fx_bypass).toBe(true);
    expect(within(screen.getByRole("region", { name: "Output" })).getByText("The output")).toBeTruthy();
  });
});
