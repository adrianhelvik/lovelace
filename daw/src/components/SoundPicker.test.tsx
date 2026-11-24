// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { INSTRUMENT_PRESETS } from "../presets";
import SoundPicker, { type SoundPickerProps } from "./SoundPicker";

Element.prototype.scrollIntoView = vi.fn();
// The picker keeps its recently used sounds in the browser's storage.
const stored = new Map<string, string>();
Object.defineProperty(window, "localStorage", { configurable: true, value: {
  getItem: (key: string) => stored.get(key) ?? null,
  setItem: (key: string, value: string) => void stored.set(key, value),
  removeItem: (key: string) => void stored.delete(key),
  clear: () => stored.clear(),
} });
beforeEach(() => stored.clear());
afterEach(cleanup);

function setup(extra: Partial<SoundPickerProps> = {}) {
  const calls = { choose: vi.fn(), close: vi.fn(), audition: vi.fn(), keys: vi.fn(), stop: vi.fn() };
  render(() => (
    <SoundPicker title="New track" chooseLabel="Add track" onChoose={calls.choose} onClose={calls.close}
      onAudition={calls.audition} onStopAudition={calls.stop} onPlayKeys={calls.keys} {...extra} />
  ));
  const option = (name: string) => within(screen.getByRole("listbox", { name: "Sounds" })).getByRole("option", { name });
  const selectedName = () => screen.getByRole("listbox", { name: "Sounds" }).querySelector("[aria-selected=true]")?.getAttribute("aria-label");
  return { calls, option, selectedName };
}

it("plays a sound on a click and adds it only on a double-click", async () => {
  const { calls, option, selectedName } = setup();
  await fireEvent.click(option("Reese Bass"));
  expect(selectedName()).toBe("Reese Bass");
  expect(calls.audition).toHaveBeenLastCalledWith(expect.objectContaining({ name: "Reese Bass", category: "Bass" }));
  expect(calls.choose).not.toHaveBeenCalled();

  await fireEvent.dblClick(option("Reese Bass"));
  expect(calls.choose).toHaveBeenCalledWith(expect.objectContaining({ name: "Reese Bass" }));
});

it("walks the sounds with the arrow keys from the search field, playing each, and adds with Enter", async () => {
  const { calls, selectedName } = setup();
  const search = screen.getByRole("searchbox", { name: "Search sounds" });
  const first = selectedName();
  await fireEvent.keyDown(search, { key: "ArrowDown" });
  const second = selectedName();
  expect(second).not.toBe(first);
  expect(calls.audition).toHaveBeenLastCalledWith(expect.objectContaining({ name: second }));
  await fireEvent.keyDown(search, { key: "Enter" });
  expect(calls.choose).toHaveBeenCalledWith(expect.objectContaining({ name: second }));
});

it("narrows to one kind of sound on one instrument", async () => {
  setup();
  const rail = screen.getByRole("navigation", { name: "Filter sounds" });
  await fireEvent.click(within(rail).getByRole("button", { name: /^Bass/ }));
  await fireEvent.click(within(rail).getByRole("button", { name: /^FM/ }));
  const names = within(screen.getByRole("listbox", { name: "Sounds" })).getAllByRole("option").map((o) => o.getAttribute("aria-label"));
  expect(names).toEqual(["FM Bass", "FM Growl"]);
});

it("finds the sounds that share a character word from the selected sound", async () => {
  const { option } = setup();
  await fireEvent.click(option("Reese Bass"));
  await fireEvent.click(within(screen.getByRole("complementary", { name: "Selected sound" })).getByRole("button", { name: "dark" }));
  expect(screen.getByRole<HTMLInputElement>("searchbox", { name: "Search sounds" }).value).toBe("dark");
  expect(option("Reese Bass")).toBeTruthy();
});

it("says what a sound plays, and holds the keyboard's keys in that sound's register", async () => {
  const { calls, option } = setup();
  await fireEvent.click(option("Sub Sine"));
  const panel = screen.getByRole("complementary", { name: "Selected sound" });
  expect(within(panel).getByRole("button", { name: "Hear Sub Sine" }).textContent).toContain("a bassline");
  // A bass's keyboard starts at C1.
  await fireEvent.pointerDown(within(panel).getByRole("button", { name: "Key 1" }));
  expect(calls.keys).toHaveBeenLastCalledWith(expect.objectContaining({ name: "Sub Sine" }), new Map([[24, 0.8]]));
  await fireEvent.pointerUp(window);
  expect(calls.keys).toHaveBeenLastCalledWith(expect.objectContaining({ name: "Sub Sine" }), new Map());
});

it("plays the selected sound from the letter keys while the list has the focus", async () => {
  const { calls, option } = setup();
  await fireEvent.click(option("Glass Pad"));
  const list = screen.getByRole("listbox", { name: "Sounds" });
  await fireEvent.keyDown(list, { key: "a" });
  // A pad's keyboard starts at C3.
  expect(calls.keys).toHaveBeenLastCalledWith(expect.objectContaining({ name: "Glass Pad" }), new Map([[48, 0.8]]));
  await fireEvent.keyUp(list, { key: "a" });
  expect(calls.keys).toHaveBeenLastCalledWith(expect.objectContaining({ name: "Glass Pad" }), new Map());
});

it("lists a picked sound under Recently used the next time", async () => {
  const first = setup();
  await fireEvent.dblClick(first.option("Acid Bass"));
  cleanup();
  setup();
  await fireEvent.click(within(screen.getByRole("navigation", { name: "Filter sounds" })).getByRole("button", { name: /^Recently used/ }));
  const names = within(screen.getByRole("listbox", { name: "Sounds" })).getAllByRole("option").map((o) => o.getAttribute("aria-label"));
  expect(names).toEqual(["Acid Bass"]);
});

it("lists the sound being replaced first, and shapes it in place", async () => {
  const shape = vi.fn();
  const { selectedName } = setup({ current: { expression: "saw(@pitch) -> lpf(800, 0.5) -> adsr(0.01, 0.2, 0.6, 0.3)", name: "Lead 1" }, onShapeCurrent: shape });
  expect(selectedName()).toBe("Lead 1");
  await fireEvent.click(screen.getByRole("button", { name: "Shape it" }));
  const sine = screen.getAllByRole("button").find((b) => /sine/i.test(b.getAttribute("aria-label") ?? b.textContent ?? ""));
  expect(sine).toBeTruthy();
  await fireEvent.click(sine!);
  expect(shape).toHaveBeenCalledWith(expect.stringContaining("sine(@pitch)"));
});

it("hands a dragged sound to the place it is dropped and closes when it is taken", () => {
  const drop = vi.fn(() => {
    expect(screen.getByRole("dialog").classList.contains("pointer-events-none")).toBe(true);
    return true;
  });
  const { calls, option } = setup({ onDropAt: drop });
  const row = option("Saw Bass");
  const pointer = (type: string, x: number, y: number) => {
    const event = new MouseEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: y });
    Object.defineProperties(event, { pointerId: { value: 1 }, isPrimary: { value: true } });
    return event;
  };
  row.dispatchEvent(pointer("pointerdown", 10, 10));
  window.dispatchEvent(pointer("pointermove", 40, 50));
  window.dispatchEvent(pointer("pointerup", 40, 50));
  expect(drop).toHaveBeenCalledWith(expect.objectContaining({ name: "Saw Bass" }), 40, 50);
  expect(calls.close).toHaveBeenCalledOnce();
  expect(calls.choose).not.toHaveBeenCalled();
});

it("offers the audio tracks next to the sounds when adding a track", async () => {
  const audio = vi.fn();
  setup({ onAddAudioTrack: audio });
  await fireEvent.click(within(screen.getByRole("navigation", { name: "Filter sounds" })).getByRole("button", { name: /Audio track/ }));
  expect(audio).toHaveBeenCalledOnce();
});

describe("try mode, for changing a track's sound while the song plays", () => {
  const reese = INSTRUMENT_PRESETS.find((sound) => sound.name === "Reese Bass")!;
  function setupTry(extra: Partial<SoundPickerProps> = {}) {
    const tried = vi.fn(), play = vi.fn();
    const picker = setup({ title: "Change sound", chooseLabel: "Keep", onTry: tried, onTogglePlay: play,
      current: { expression: reese.expression, name: "Bass 1" }, ...extra });
    return { ...picker, tried, play };
  }

  it("covers nothing: no scrim, and the app's dialog keys stay on", () => {
    setupTry();
    const dialog = screen.getByRole("dialog", { name: "Change sound" });
    expect(dialog.getAttribute("aria-modal")).toBe("false");
    expect(dialog.className).not.toContain("bg-(--color-scrim)");
  });

  it("opens on the track's sound among the sounds of its kind", () => {
    const { selectedName, option } = setupTry();
    expect(selectedName()).toBe("Reese Bass");
    const rail = screen.getByRole("navigation", { name: "Filter sounds" });
    expect(within(rail).getByRole("button", { name: /^Bass/ }).getAttribute("aria-pressed")).toBe("true");
    expect(option("Reese Bass").textContent).toContain("was");
  });

  it("opens on the track's own sound, at the top of everything, when no library sound is the same", () => {
    const { selectedName } = setupTry({ current: { expression: "sine(@pitch) * 0.123", name: "Odd 1" } });
    expect(selectedName()).toBe("Odd 1");
  });

  it("puts each sound the arrows move to on the track, and plays no preview of its own", async () => {
    const { tried, calls, selectedName } = setupTry();
    const search = screen.getByRole("searchbox", { name: "Search sounds" });
    await fireEvent.keyDown(search, { key: "ArrowDown" });
    const next = selectedName();
    expect(next).not.toBe("Reese Bass");
    expect(tried).toHaveBeenLastCalledWith(expect.objectContaining({ name: next }));
    await fireEvent.keyDown(search, { key: "ArrowUp" });
    expect(tried).toHaveBeenLastCalledWith(expect.objectContaining({ name: "Reese Bass", expression: reese.expression }));
    expect(calls.audition).not.toHaveBeenCalled();
  });

  it("tries a sound on a click", async () => {
    const { tried, option } = setupTry();
    await fireEvent.click(option("FM Bass"));
    expect(tried).toHaveBeenLastCalledWith(expect.objectContaining({ name: "FM Bass" }));
  });

  it("keeps with Enter and goes back with Escape, ✕ or a press outside", async () => {
    const { calls, selectedName } = setupTry();
    const search = screen.getByRole("searchbox", { name: "Search sounds" });
    await fireEvent.keyDown(search, { key: "ArrowDown" });
    await fireEvent.keyDown(search, { key: "Enter" });
    expect(calls.choose).toHaveBeenCalledWith(expect.objectContaining({ name: selectedName() }));
    expect(calls.close).not.toHaveBeenCalled();

    await fireEvent.keyDown(search, { key: "Escape" });
    expect(calls.close).toHaveBeenCalledTimes(1);
    await fireEvent.click(screen.getByRole("button", { name: "Back to Bass 1 (Esc)" }));
    expect(calls.close).toHaveBeenCalledTimes(2);
    await fireEvent.pointerDown(document.body);
    expect(calls.close).toHaveBeenCalledTimes(3);
    await fireEvent.pointerDown(search);
    expect(calls.close).toHaveBeenCalledTimes(3);
  });

  it("says what Escape and a press outside do", () => {
    setupTry();
    expect(screen.getByText(/Esc, ✕ or a click outside: back to Bass 1/)).toBeTruthy();
  });

  it("plays or stops the song with Space, and keeps the picker's keys from the app", async () => {
    const { play } = setupTry();
    const onWindow = vi.fn();
    window.addEventListener("keydown", onWindow);
    const search = screen.getByRole("searchbox", { name: "Search sounds" });
    await fireEvent.keyDown(search, { key: " " });
    expect(play).toHaveBeenCalledTimes(1);
    await fireEvent.keyDown(screen.getByRole("listbox", { name: "Sounds" }), { key: " " });
    expect(play).toHaveBeenCalledTimes(2);
    await fireEvent.keyDown(search, { key: "ArrowDown" });
    expect(onWindow).not.toHaveBeenCalled();
    // Undo and the other keys with Cmd still reach the app.
    await fireEvent.keyDown(search, { key: "z", metaKey: true });
    expect(onWindow).toHaveBeenCalledTimes(1);
    window.removeEventListener("keydown", onWindow);
  });

  it("types a space into a search that has text", async () => {
    const { play } = setupTry();
    const search = screen.getByRole("searchbox", { name: "Search sounds" });
    await fireEvent.input(search, { target: { value: "warm" } });
    await fireEvent.keyDown(search, { key: " " });
    expect(play).not.toHaveBeenCalled();
  });

  it("names what else a change changes", () => {
    setupTry({ scope: "Changes 3 phrases" });
    expect(within(screen.getByRole("dialog", { name: "Change sound" })).getByText("Changes 3 phrases")).toBeTruthy();
  });
});
