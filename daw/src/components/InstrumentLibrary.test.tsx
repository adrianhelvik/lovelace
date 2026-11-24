// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, expect, it, vi } from "vitest";
import { addUserPreset, removeUserPreset } from "../presets";
import InstrumentLibrary from "./InstrumentLibrary";

afterEach(() => { removeUserPreset("Bright Bell"); cleanup(); });

function pointer(type: string, x: number, y: number) {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: y });
  Object.defineProperties(event, { pointerId: { value: 1 }, isPrimary: { value: true } });
  return event;
}

function setup(accepted = true) {
  const select = vi.fn();
  const close = vi.fn();
  const drop = vi.fn(() => {
    expect(screen.getByRole("dialog").classList.contains("pointer-events-none")).toBe(true);
    return accepted;
  });
  render(() => <InstrumentLibrary currentExpression="" trackName="Library" trackColor="#fff"
    onSelect={select} onClose={close} onTweakInstrument={() => {}} onDropPresetAt={drop} />);
  const card = screen.getByRole("dialog").querySelector("li button") as HTMLButtonElement;
  return { card, select, close, drop };
}

it("hands off a pointer drop while the overlay yields hit testing and suppresses click selection", () => {
  const { card, select, close, drop } = setup();
  card.dispatchEvent(pointer("pointerdown", 10, 10));
  window.dispatchEvent(pointer("pointermove", 30, 40));
  window.dispatchEvent(pointer("pointerup", 30, 40));
  expect(drop).toHaveBeenCalledWith({ expression: expect.any(String) as string, name: expect.any(String) as string }, 30, 40);
  // The drop carries the name on the card, so the new sound keeps it.
  expect(card.textContent).toContain((drop.mock.calls[0] as unknown as [{ name: string }])[0].name);
  expect(close).toHaveBeenCalledOnce();
  fireEvent.click(card);
  expect(select).not.toHaveBeenCalled();
});

it("keeps ordinary preset clicks below the movement threshold", () => {
  const { card, select, drop } = setup();
  card.dispatchEvent(pointer("pointerdown", 10, 10));
  window.dispatchEvent(pointer("pointermove", 12, 12));
  window.dispatchEvent(pointer("pointerup", 12, 12));
  fireEvent.click(card);
  expect(select).toHaveBeenCalledOnce();
  expect(drop).not.toHaveBeenCalled();
});

it("restores the library on rejected drops and cancels on window blur", () => {
  const { card, drop, close } = setup(false);
  card.dispatchEvent(pointer("pointerdown", 10, 10));
  window.dispatchEvent(pointer("pointermove", 30, 40));
  window.dispatchEvent(pointer("pointerup", 30, 40));
  expect(close).not.toHaveBeenCalled();
  expect(screen.getByRole("dialog").classList.contains("pointer-events-none")).toBe(false);
  card.dispatchEvent(pointer("pointerdown", 10, 10));
  window.dispatchEvent(pointer("pointermove", 30, 40));
  window.dispatchEvent(new Event("blur"));
  window.dispatchEvent(pointer("pointerup", 30, 40));
  expect(drop).toHaveBeenCalledOnce();
  expect(screen.getByRole("dialog").classList.contains("pointer-events-none")).toBe(false);
});

it("communicates preset differences and previews without selecting", () => {
  const audition = vi.fn();
  const select = vi.fn();
  const close = vi.fn();
  render(() => <InstrumentLibrary currentExpression="sine(@pitch)" trackName="Add shared sound" trackColor="#fff"
    onAdd={select} onAudition={audition} onClose={close} />);

  expect(screen.getByText("Pure sine wave — the cleanest sub bass")).toBeTruthy();
  expect(screen.getByText("Two detuned saws beating slowly — the growling DnB bass")).toBeTruthy();
  expect(screen.getByRole("region", { name: "Bass sounds" })).toBeTruthy();
  const presetMarks = screen.getByRole("dialog").querySelectorAll("li button:first-child svg path");
  expect(presetMarks[0]?.getAttribute("d")).not.toBe(presetMarks[1]?.getAttribute("d"));
  expect(screen.queryByRole("img", { name: "waveform: sine" })).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: "Hear Sub Sine" }));
  expect(audition).toHaveBeenCalledOnce();
  expect(select).not.toHaveBeenCalled();
  expect(close).not.toHaveBeenCalled();

  fireEvent.click(screen.getByRole("button", { name: /Design your own sound/ }));
  expect(screen.getByRole("img", { name: "waveform: sine" })).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Lead" }));
  expect(screen.getByRole("button", { name: "Lead" }).getAttribute("aria-pressed")).toBe("true");
  expect(screen.queryByRole("region", { name: "Bass sounds" })).toBeNull();
  expect(screen.getByRole("region", { name: "Lead sounds" })).toBeTruthy();
});

it("does not offer an audition control when playback is unavailable", () => {
  render(() => <InstrumentLibrary currentExpression="sine(@pitch)" trackName="Add shared sound" trackColor="#fff"
    onSelect={() => {}} onClose={() => {}} onTweakInstrument={() => {}} />);

  expect(screen.queryByRole("button", { name: "Hear Sub Sine" })).toBeNull();
  expect(screen.queryByText("Hear a sound before choosing it")).toBeNull();
});

it("names the phrase used to hear candidate presets", () => {
  render(() => <InstrumentLibrary currentExpression="sine(@pitch)" trackName="Glass" trackColor="#fff"
    auditionSource="Glass motif" onAudition={() => {}} onSelect={() => {}}
    onClose={() => {}} onTweakInstrument={() => {}} />);

  expect(screen.getByText("Hear with Glass motif before choosing")).toBeTruthy();
});

it("moves directly from search to sounds and chooses a single match with Enter", () => {
  const select = vi.fn();
  const close = vi.fn();
  render(() => <InstrumentLibrary currentExpression="" trackName="Library" trackColor="#fff"
    onSelect={select} onClose={close} onTweakInstrument={() => {}} />);

  const search = screen.getByRole("searchbox", { name: "Search presets" });
  fireEvent.keyDown(search, { key: "ArrowDown" });
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Sub Sine" }));
  fireEvent.keyDown(document.activeElement!, { key: "ArrowDown" });
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Saw Bass" }));
  fireEvent.keyDown(document.activeElement!, { key: "ArrowUp" });
  fireEvent.keyDown(document.activeElement!, { key: "ArrowUp" });
  expect(document.activeElement).toBe(search);

  fireEvent.input(search, { target: { value: "Velvet Lead" } });
  expect(screen.getByRole("status").textContent).toContain("Enter to choose");
  fireEvent.keyDown(search, { key: "Enter" });
  expect(select).toHaveBeenCalledOnce();
  expect(close).toHaveBeenCalledOnce();
});

it("closes on Escape without sending the key to the DAW", () => {
  const globalKey = vi.fn();
  window.addEventListener("keydown", globalKey);
  const close = vi.fn();
  render(() => <InstrumentLibrary currentExpression="sine(@pitch)" trackName="Add shared sound" trackColor="#fff"
    onSelect={() => {}} onClose={close} onTweakInstrument={() => {}} />);

  fireEvent.keyDown(screen.getByRole("searchbox", { name: "Search presets" }), { key: "Escape" });
  expect(close).toHaveBeenCalledOnce();
  expect(globalKey).not.toHaveBeenCalled();
  window.removeEventListener("keydown", globalKey);
});

it("keeps a new sound as a draft until Add sound is pressed", () => {
  const add = vi.fn();
  const close = vi.fn();
  render(() => <InstrumentLibrary currentExpression="sine(@pitch)" trackName="New sound" trackColor="#fff"
    onAdd={add} onClose={close} />);
  fireEvent.click(screen.getByRole("button", { name: /Design your own sound/ }));
  fireEvent.click(screen.getByRole("button", { name: "Use saw waveform" }));
  fireEvent.click(screen.getByLabelText("Close the sounds (Esc)"));
  expect(add).not.toHaveBeenCalled();
  expect(close).toHaveBeenCalledOnce();

  fireEvent.click(screen.getByRole("button", { name: "Add sound" }));
  expect(add).toHaveBeenCalledWith(expect.stringMatching(/^saw\(/));
});

it("adds a picked preset under its own name", () => {
  const add = vi.fn();
  render(() => <InstrumentLibrary currentExpression="sine(@pitch)" trackName="New sound" trackColor="#fff"
    onAdd={add} onClose={() => {}} />);
  const card = screen.getByRole("dialog").querySelector("li button") as HTMLButtonElement;
  fireEvent.click(card);
  expect(add).toHaveBeenCalledWith(expect.any(String), card.getAttribute("aria-label"));
});

it("passes the preset name when a preset replaces a sound", () => {
  const select = vi.fn();
  render(() => <InstrumentLibrary currentExpression="sine(@pitch)" trackName="Lead" trackColor="#fff"
    onSelect={select} onTweakInstrument={() => {}} onClose={() => {}} />);
  const card = screen.getByRole("dialog").querySelector("li button") as HTMLButtonElement;
  fireEvent.click(card);
  expect(select).toHaveBeenCalledWith(expect.any(String), card.getAttribute("aria-label"));
});

it("shows the sound picker over the whole window, outside a pane that clips its content", () => {
  render(() => <div data-testid="pane" style={{ overflow: "hidden", height: "200px" }}>
    <InstrumentLibrary currentExpression="" trackName="Library" trackColor="#fff"
      onSelect={() => {}} onClose={() => {}} onTweakInstrument={() => {}} />
  </div>);
  const picker = screen.getByRole("dialog");
  expect(screen.getByTestId("pane").contains(picker)).toBe(false);
  expect(picker.classList.contains("fixed")).toBe(true);
});

it.each([
  ["hi-hat", "Noise Hat"], ["hihat", "Noise Hat"], ["hh", "Noise Hat"], ["hi hat", "Click Hat"],
  ["bass drum", "Synth Kick"], ["808", "Synth Kick"], ["strings", "String Pad"], ["kick drum", "Synth Kick"],
])("finds a sound by the everyday word %s", (query, sound) => {
  render(() => <InstrumentLibrary currentExpression="" trackName="Library" trackColor="#fff"
    onSelect={() => {}} onClose={() => {}} onTweakInstrument={() => {}} />);
  fireEvent.input(screen.getByRole("searchbox"), { target: { value: query } });
  expect(screen.getByRole("button", { name: sound })).toBeTruthy();
  return Promise.resolve();
});

it("lists a saved sound under Your sounds, and finds it by its name", () => {
  addUserPreset("Bright Bell", "sine(@pitch) -> adsr(0.01, 0.4, 0.2, 0.5)", "");
  render(() => <InstrumentLibrary currentExpression="" trackName="Library" trackColor="#fff"
    onSelect={() => {}} onClose={() => {}} onTweakInstrument={() => {}} />);
  expect(screen.getByRole("heading", { name: /^Your sounds/ })).toBeTruthy();
  fireEvent.input(screen.getByRole("searchbox"), { target: { value: "bright" } });
  const cards = [...screen.getByRole("dialog").querySelectorAll("li button")].map((card) => card.textContent ?? "");
  expect(cards[0]).toContain("Bright Bell");
});

it.each([["as a dialog", undefined], ["inside a panel", "browser"]] as const)("puts focus in the search box when it opens %s", async (_, embedded) => {
  render(() => <InstrumentLibrary embedded={embedded} currentExpression="" trackName="Lead" trackColor="#fff"
    onSelect={() => {}} onClose={() => {}} onTweakInstrument={() => {}} />);
  await Promise.resolve();
  expect(document.activeElement).toBe(screen.getByRole("searchbox", { name: "Search presets" }));
});

it("hears each result the arrow keys reach, and adds the one Enter picks", async () => {
  const onAdd = vi.fn();
  const onAudition = vi.fn();
  render(() => <InstrumentLibrary currentExpression="sine(@pitch)" trackName="Add a sound" trackColor="#fff" onAdd={onAdd} onAudition={onAudition} onClose={vi.fn()} />);
  const search = screen.getByRole<HTMLInputElement>("searchbox");
  await Promise.resolve();
  fireEvent.keyDown(search, { key: "ArrowDown" });
  const first = document.activeElement as HTMLElement;
  expect(first.matches("[data-preset-choice]")).toBe(true);
  expect(onAudition).toHaveBeenCalledTimes(1);
  fireEvent.keyDown(first, { key: "ArrowDown" });
  const second = document.activeElement as HTMLElement;
  expect(second).not.toBe(first);
  expect(onAudition).toHaveBeenCalledTimes(2);
  expect(onAdd).not.toHaveBeenCalled();
  fireEvent.keyDown(second, { key: "Enter" });
  expect(onAdd).toHaveBeenCalledTimes(1);
  expect(onAdd.mock.calls[0]![1]).toBe(second.getAttribute("aria-label"));
  expect(onAudition).toHaveBeenCalledTimes(2);
});

it("moves out of the window-covering overlay when it becomes a panel, and keeps a click from closing it", () => {
  const onClose = vi.fn();
  const [embedded, setEmbedded] = createSignal<"browser" | undefined>(undefined);
  const { container } = render(() => <InstrumentLibrary {...{ get embedded() { return embedded(); }, currentExpression: "", trackName: "Lead", trackColor: "#fff", onSelect: () => {}, onClose, onTweakInstrument: () => {} }} />);
  expect(container.querySelector("[role=dialog]")).toBeNull();
  expect(screen.getByRole("dialog")).toBeTruthy();
  setEmbedded("browser");
  const panel = screen.getByRole("group");
  expect(container.contains(panel)).toBe(true);
  fireEvent.click(panel);
  expect(onClose).not.toHaveBeenCalled();
  setEmbedded(undefined);
  expect(container.contains(screen.getByRole("dialog"))).toBe(false);
  fireEvent.click(screen.getByRole("dialog"));
  expect(onClose).toHaveBeenCalledOnce();
});

it("closes through the onClose the parent passes now, not the one it passed first", () => {
  const first = vi.fn();
  const second = vi.fn();
  const [close, setClose] = createSignal<() => void>(first);
  render(() => <InstrumentLibrary {...{ currentExpression: "", trackName: "Lead", trackColor: "#fff", onSelect: () => {}, onTweakInstrument: () => {}, get onClose() { return close(); } }} />);
  setClose(() => second);
  fireEvent.click(screen.getByRole("button", { name: "Close the sounds (Esc)" }));
  expect(first).not.toHaveBeenCalled();
  expect(second).toHaveBeenCalledOnce();
});
