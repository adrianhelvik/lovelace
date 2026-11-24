// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, expect, it, vi } from "vitest";
import DecimalInput from "./DecimalInput";

afterEach(cleanup);

it("shows decimals with a point, whatever the system locale", () => {
  render(() => <DecimalInput aria-label="Rate" value={0.3} />);
  const field = screen.getByRole<HTMLInputElement>("spinbutton", { name: "Rate" });
  expect(field.type).toBe("text");
  expect(field.value).toBe("0.3");
});

it("turns a typed comma into a point before the change handler reads it", () => {
  const change = vi.fn();
  render(() => <DecimalInput aria-label="Rate" value={1} onChange={(event) => { change(Number(event.currentTarget.value)); }} />);
  const field = screen.getByRole<HTMLInputElement>("spinbutton", { name: "Rate" });
  fireEvent.input(field, { target: { value: "0,3" } });
  expect(field.value).toBe("0.3");
  fireEvent.change(field);
  expect(change).toHaveBeenCalledWith(0.3);
});

it("steps with the arrow keys inside its range, like a number field", () => {
  const change = vi.fn();
  render(() => <DecimalInput aria-label="Rate" value={0.95} min={0} max={1} step={0.1} onChange={(event) => { change(Number(event.currentTarget.value)); }} />);
  const field = screen.getByRole("spinbutton", { name: "Rate" });
  fireEvent.keyDown(field, { key: "ArrowUp" });
  expect(change).toHaveBeenLastCalledWith(1);
  fireEvent.keyDown(field, { key: "ArrowDown" });
  expect(change).toHaveBeenLastCalledWith(0.9);
});
