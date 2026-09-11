// @vitest-environment jsdom
import { createSignal } from "solid-js";
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, expect, it, vi } from "vitest";
import ScrubValue from "./ScrubValue";
afterEach(cleanup);
function pointer(type: string, y: number) {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, clientY: y, button: 0 });
  Object.defineProperty(event, "pointerId", { value: 1 });
  return event;
}
function setup() {
  const [value, setValue] = createSignal(30);
  const begin = vi.fn();
  render(() => <ScrubValue value={value()} min={0} max={100} step={1} label="Depth" format={(n) => `${n}%`} onBegin={begin} onChange={setValue} />);
  return { value, begin };
}
it("scrubs one gesture and restores its value on Escape", () => {
  const { value, begin } = setup();
  screen.getByRole("button", { name: "Depth" }).dispatchEvent(pointer("pointerdown", 100));
  window.dispatchEvent(pointer("pointermove", 80));
  expect(value()).toBe(50);
  window.dispatchEvent(pointer("pointermove", 70));
  expect(value()).toBe(60);
  fireEvent.keyDown(window, { key: "Escape" });
  expect(value()).toBe(30);
  window.dispatchEvent(pointer("pointerup", 70));
  expect(begin).toHaveBeenCalledOnce();
});
it("accepts a typed value and clamps it to the musical range", async () => {
  const { value, begin } = setup();
  fireEvent.click(screen.getByRole("button", { name: "Depth" }));
  await Promise.resolve();
  const input = screen.getByRole("spinbutton", { name: "Depth" });
  fireEvent.input(input, { target: { value: "120" } });
  fireEvent.keyDown(input, { key: "Enter" });
  expect(value()).toBe(100);
  expect(begin).toHaveBeenCalledOnce();
});
it("cancels typed changes without altering the value", async () => {
  const { value, begin } = setup();
  fireEvent.click(screen.getByRole("button", { name: "Depth" }));
  await Promise.resolve();
  const input = screen.getByRole("spinbutton", { name: "Depth" });
  fireEvent.input(input, { target: { value: "90" } });
  fireEvent.keyDown(input, { key: "Escape" });
  expect(value()).toBe(30);
  expect(begin).not.toHaveBeenCalled();
});
