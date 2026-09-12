// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";
import { createSplitResizeController } from "./splitResizeGesture";

let dispose: (() => void) | undefined;
afterEach(() => dispose?.());

function pointer(type: string, pointerId: number, clientY: number) {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, clientY }) as PointerEvent;
  Object.defineProperty(event, "pointerId", { value: pointerId });
  return event;
}

function setup() {
  let height = 300;
  const set = vi.fn((next: number) => { height = next; });
  const controller = createSplitResizeController({ getHeight: () => height, setHeight: set, getBounds: () => ({ min: 180, max: 500 }) });
  dispose = controller.dispose;
  const separator = document.createElement("div");
  document.body.append(separator);
  separator.addEventListener("pointerdown", controller.begin);
  return { controller, separator, set, height: () => height };
}

it("tracks only the initiating pointer on the separator owner window and commits on pointer-up", () => {
  const h = setup();
  h.separator.dispatchEvent(pointer("pointerdown", 7, 400));
  window.dispatchEvent(pointer("pointermove", 8, 300));
  expect(h.height()).toBe(300);
  window.dispatchEvent(pointer("pointermove", 7, 250));
  expect(h.height()).toBe(450);
  window.dispatchEvent(pointer("pointerup", 7, 250));
  window.dispatchEvent(pointer("pointermove", 7, 200));
  expect(h.height()).toBe(450);
});

it.each(["Escape", "pointercancel", "blur", "dispose"])("rolls back and removes listeners on %s", (kind) => {
  const h = setup();
  h.separator.dispatchEvent(pointer("pointerdown", 7, 400));
  window.dispatchEvent(pointer("pointermove", 7, 300));
  expect(h.height()).toBe(400);
  if (kind === "Escape") window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
  else if (kind === "pointercancel") window.dispatchEvent(pointer("pointercancel", 7, 300));
  else if (kind === "blur") window.dispatchEvent(new Event("blur"));
  else h.controller.dispose();
  expect(h.height()).toBe(300);
  window.dispatchEvent(pointer("pointermove", 7, 200));
  expect(h.height()).toBe(300);
});

it("resizes from the keyboard and clamps both bounds", () => {
  const h = setup();
  h.controller.keydown(new KeyboardEvent("keydown", { key: "ArrowUp", cancelable: true }));
  expect(h.height()).toBe(324);
  for (let i = 0; i < 20; i++) h.controller.keydown(new KeyboardEvent("keydown", { key: "ArrowDown", cancelable: true }));
  expect(h.height()).toBe(180);
});
