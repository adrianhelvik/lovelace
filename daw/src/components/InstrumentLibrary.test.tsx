// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, expect, it, vi } from "vitest";
import InstrumentLibrary from "./InstrumentLibrary";

afterEach(cleanup);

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
  expect(drop).toHaveBeenCalledWith(expect.any(String), 30, 40);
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
