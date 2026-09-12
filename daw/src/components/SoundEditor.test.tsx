// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, expect, it, vi } from "vitest";
import SoundEditor from "./SoundEditor";
import { readSoundExpressionEffects } from "../soundExpressionEffects";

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
