// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, expect, it, vi } from "vitest";
import SoundEditor from "./SoundEditor";
import { readSoundExpressionEffects, writeSoundExpressionEffects } from "../soundExpressionEffects";

afterEach(cleanup);

it("adds an effect to the shared sound expression as a discrete edit", () => {
  const change = vi.fn();
  render(() => <SoundEditor name="Glass" expression="sine(@pitch) -> adsr(0.01, 0.1, 0.8, 0.2)" usageCount={3} initialSection="effects" onChange={change} onClose={() => {}} />);
  fireEvent.click(screen.getByRole("button", { name: "+ Add sound effect" }));
  fireEvent.click(screen.getByRole("button", { name: /Saturation/ }));
  const [expression, discrete] = change.mock.calls[0]!;
  expect(discrete).toBe(true);
  expect(readSoundExpressionEffects(expression).effects[0]?.kind).toBe("saturate");
});

it("consumes Escape before editor-wide shortcuts and closes", () => {
  const close = vi.fn();
  const outside = vi.fn();
  window.addEventListener("keydown", outside);
  render(() => <SoundEditor name="Bass" expression="saw(@pitch)" onChange={() => {}} onClose={close} />);
  fireEvent.keyDown(window, { key: "Escape" });
  expect(close).toHaveBeenCalledOnce();
  expect(outside).not.toHaveBeenCalled();
  window.removeEventListener("keydown", outside);
});

it("swallows the click paired with an outside pointer dismissal", () => {
  const close = vi.fn();
  const beneath = vi.fn();
  window.addEventListener("click", beneath);
  render(() => <SoundEditor name="Bass" expression="saw(@pitch)" onChange={() => {}} onClose={close} />);
  const backdrop = screen.getByRole("dialog").parentElement!;
  fireEvent.pointerDown(backdrop);
  fireEvent.click(window);
  expect(close).toHaveBeenCalledOnce();
  expect(beneath).not.toHaveBeenCalled();
  window.removeEventListener("click", beneath);
});

it("routes undo from an effect slider while leaving text inputs native", () => {
  const undo = vi.fn();
  render(() => <SoundEditor name="Bass" expression="saw(@pitch) /* lovelace:sound-effects */ -> saturate(0.4)" initialSection="effects" onChange={() => {}} onClose={() => {}} onUndo={undo} />);
  const slider = screen.getByRole("slider");
  slider.focus();
  fireEvent.keyDown(slider, { key: "z", metaKey: true });
  expect(undo).toHaveBeenCalledOnce();
});

it("keeps docked shortcuts local to the focused panel", () => {
  const close = vi.fn();
  render(() => <SoundEditor presentation="docked" name="Bass" expression="saw(@pitch)" onChange={() => {}} onClose={close} />);
  fireEvent.keyDown(window, { key: "Escape" });
  expect(close).not.toHaveBeenCalled();
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
  expect(close).toHaveBeenCalledOnce();
});

it("auditions with Space from panel controls but not from text input", () => {
  const audition = vi.fn();
  render(() => <SoundEditor presentation="docked" name="Bass" expression="saw(@pitch)" onChange={() => {}} onClose={() => {}} onToggleAudition={audition} />);
  fireEvent.keyDown(screen.getByRole("button", { name: "Audition sound" }), { code: "Space" });
  expect(audition).toHaveBeenCalledOnce();
  fireEvent.click(screen.getByText(/Edit as Lovelace code/));
  fireEvent.keyDown(screen.getByRole("textbox", { name: "Lovelace expression" }), { code: "Space" });
  expect(audition).toHaveBeenCalledOnce();
});

it("supports precise values, reset, and keyboard effect picking", () => {
  const change = vi.fn();
  render(() => <SoundEditor name="Bass" expression="saw(@pitch) /* lovelace:sound-effects */ -> saturate(0.4)" initialSection="effects" onChange={change} onClose={() => {}} />);
  const exact = screen.getByRole("spinbutton", { name: "amount value" });
  fireEvent.focus(exact);
  fireEvent.input(exact, { target: { value: "0.73" } });
  fireEvent.blur(exact);
  expect(change).toHaveBeenCalledWith(expect.stringContaining("saturate(0.73)"), false);
  fireEvent.dblClick(screen.getByRole("slider", { name: "amount slider" }));
  expect(change).toHaveBeenLastCalledWith(expect.stringContaining("saturate(0.4)"), false);
  fireEvent.click(screen.getByRole("button", { name: "+ Add sound effect" }));
  const search = screen.getByRole("textbox", { name: "Filter sound effects" });
  fireEvent.input(search, { target: { value: "reverb" } });
  fireEvent.keyDown(search, { key: "Enter" });
  expect(change).toHaveBeenLastCalledWith(expect.stringContaining("reverb("), true);
});

it("keeps a busy playing audition cancellable by button and Space", () => {
  const audition = vi.fn();
  render(() => <SoundEditor presentation="docked" name="Bass" expression="saw(@pitch)" auditioning auditionBusy onToggleAudition={audition} onChange={() => {}} onClose={() => {}} />);
  const stop = screen.getByRole("button", { name: "Stop audition" });
  expect((stop as HTMLButtonElement).disabled).toBe(false);
  fireEvent.click(stop);
  fireEvent.keyDown(stop, { code: "Space" });
  expect(audition).toHaveBeenCalledTimes(2);
});

it("follows external section requests while the dock remains open", () => {
  const [requested, setRequested] = createSignal<"instrument" | "effects">("instrument");
  render(() => <SoundEditor presentation="docked" name="Bass" expression="saw(@pitch)" initialSection={requested()} onChange={() => {}} onClose={() => {}} />);
  expect(screen.queryByRole("button", { name: "+ Add sound effect" })).toBeNull();
  setRequested("effects");
  expect(screen.getByRole("button", { name: "+ Add sound effect" })).toBeTruthy();
});

it("moves focus into effect search when the picker opens", async () => {
  render(() => <SoundEditor presentation="docked" name="Bass" expression="saw(@pitch)" initialSection="effects" onChange={() => {}} onClose={() => {}} />);
  fireEvent.click(screen.getByRole("button", { name: "+ Add sound effect" }));
  await Promise.resolve();
  expect(document.activeElement).toBe(screen.getByRole("textbox", { name: "Filter sound effects" }));
});

it("offers shared FM and morph controls in the docked sound editor", () => {
  const [expression, setExpression] = createSignal("saw(@pitch) -> adsr(0.01, 0.1, 0.8, 0.2)");
  render(() => <SoundEditor presentation="docked" name="Bass" expression={expression()}
    onChange={(next) => setExpression(next)} onClose={() => {}} />);

  fireEvent.click(screen.getByRole("button", { name: "Use FM synthesis" }));
  expect(expression()).toContain("fm(saw(@pitch), sine(@pitch * 2), 120)");
  fireEvent.input(screen.getByRole("slider", { name: "FM ratio" }), { target: { value: "3.5" } });
  expect(expression()).toContain("sine(@pitch * 3.5)");
  fireEvent.click(screen.getByRole("button", { name: "Use triangle waveform" }));
  expect(expression()).toContain("fm(triangle(@pitch)");

  fireEvent.click(screen.getByRole("button", { name: "Use Morph synthesis" }));
  fireEvent.input(screen.getByRole("slider", { name: "Wavetable morph position" }), { target: { value: "0.75" } });
  expect(expression()).toContain("wavetable(@pitch, 0.75)");
  expect(expression()).toContain("-> adsr(0.01, 0.1, 0.8, 0.2)");
});

it("lets a candidate preset be heard with the sound's phrase before replacing the sound", () => {
  const audition = vi.fn();
  const change = vi.fn();
  render(() => <SoundEditor name="Bass" expression="sine(@pitch)" onChange={change} onClose={() => {}}
    onAuditionPreset={audition} presetAuditionSource="Groove" />);
  fireEvent.click(screen.getByRole("button", { name: "Browse sounds…" }));
  expect(screen.getByText("Hear with Groove before choosing")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Hear Sub Sine" }));
  expect(audition).toHaveBeenCalledOnce();
  expect(change).not.toHaveBeenCalled();
});

it("moves a sound effect's cutoff slider on a log scale", () => {
  const change = vi.fn();
  const expression = writeSoundExpressionEffects("sine(@pitch)", [{ kind: "lpf", params: [1000, 0.4] }]);
  render(() => <SoundEditor name="Glass" expression={expression} initialSection="effects" onChange={change} onClose={() => {}} />);
  // The low-pass cutoff runs from 20 Hz to 18000 Hz. Their geometric mean is 600 Hz.
  fireEvent.input(screen.getByRole("slider", { name: "cutoff slider" }), { target: { value: "0.5" } });
  const [changed] = change.mock.calls[change.mock.calls.length - 1]!;
  expect(readSoundExpressionEffects(changed).effects[0]?.params[0]).toBe(600);
});
