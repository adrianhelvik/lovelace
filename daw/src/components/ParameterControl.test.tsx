// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, expect, it, vi } from "vitest";
import ParameterControl from "./ParameterControl";

afterEach(cleanup);

it("accepts a full exact value before clamping or snapping", () => {
  const input = vi.fn();
  render(() => <ParameterControl label="cutoff" value={20} min={20} max={18000} step={10} onInput={input} />);
  const field = screen.getByRole("spinbutton", { name: "cutoff value" });
  fireEvent.focus(field);
  fireEvent.input(field, { target: { value: "1" } });
  fireEvent.input(field, { target: { value: "10" } });
  fireEvent.input(field, { target: { value: "100" } });
  fireEvent.input(field, { target: { value: "1000" } });
  expect(input).not.toHaveBeenCalled();
  fireEvent.keyDown(field, { key: "Enter" });
  expect(input).toHaveBeenCalledWith(1000);
});

it("cancels an exact edit with Escape without bubbling or committing", () => {
  const input = vi.fn(), parent = vi.fn();
  render(() => <div onKeyDown={parent}><ParameterControl label="cutoff" value={800} min={20} max={18000} step={10} onInput={input} /></div>);
  const field = screen.getByRole("spinbutton", { name: "cutoff value" });
  fireEvent.focus(field);
  fireEvent.input(field, { target: { value: "1200" } });
  fireEvent.keyDown(field, { key: "Escape" });
  expect(input).not.toHaveBeenCalled();
  expect(parent).not.toHaveBeenCalled();
  expect((field as HTMLInputElement).value).toBe("800");
});

it("resets only from the slider gesture and follows external values while idle", () => {
  const reset = vi.fn();
  const [value, setValue] = createSignal(0.4);
  render(() => <ParameterControl label="amount" value={value()} min={0} max={1} step={0.01} onInput={setValue} onReset={reset} />);
  fireEvent.dblClick(screen.getByRole("spinbutton", { name: "amount value" }));
  expect(reset).not.toHaveBeenCalled();
  fireEvent.dblClick(screen.getByRole("slider", { name: "amount slider" }));
  expect(reset).toHaveBeenCalledOnce();
  setValue(0.75);
  expect((screen.getByRole("spinbutton", { name: "amount value" }) as HTMLInputElement).value).toBe("0.75");
});
