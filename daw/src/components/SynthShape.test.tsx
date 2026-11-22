// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, expect, it, vi } from "vitest";
import SynthShape from "./SynthShape";

afterEach(cleanup);

it("shows a kick's drive as a plain control and offers no envelope or filter", async () => {
  const change = vi.fn();
  render(() => <SynthShape expression="kick(0.5)" onChange={change} />);
  expect(screen.getByRole("figure", { name: "Kick drum" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Add envelope" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Add filter" })).toBeNull();
  const field = screen.getByRole("spinbutton", { name: "drive value" }) as HTMLInputElement;
  expect(field.value).toBe("0.5");
  await fireEvent.input(screen.getByRole("slider", { name: "drive slider" }), { target: { value: "0.7" } });
  expect(change).toHaveBeenLastCalledWith("kick(0.7)");
});

it("shows a hi-hat's decay in seconds", () => {
  render(() => <SynthShape expression="hat(0.08)" onChange={() => {}} />);
  expect((screen.getByRole("spinbutton", { name: "decay value" }) as HTMLInputElement).value).toBe("0.08");
  expect(screen.queryByRole("button", { name: "Add envelope" })).toBeNull();
});

it("still offers an envelope and a filter for a bare oscillator", () => {
  render(() => <SynthShape expression="saw(@pitch)" onChange={() => {}} />);
  expect(screen.getByRole("button", { name: "Add envelope" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Add filter" })).toBeTruthy();
});

it("changes only the cutoff on a mostly sideways drag of the filter picture", () => {
  const change = vi.fn();
  render(() => <SynthShape expression="saw(@pitch) -> lpf(700, 0.45)" onChange={change} />);
  const picture = screen.getByRole("img", { name: /lpf response/ }) as unknown as SVGSVGElement;
  vi.spyOn(picture, "getBoundingClientRect").mockReturnValue({ left: 0, top: 0, right: 132, bottom: 46, width: 132, height: 46, x: 0, y: 0, toJSON: () => ({}) });
  const at = (type: string, x: number, y: number) => {
    const event = new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, clientX: x, clientY: y });
    Object.defineProperty(event, "pointerId", { value: 1 });
    picture.dispatchEvent(event);
  };
  at("pointerdown", 60, 20);
  // A press alone changes nothing. The values follow the drag, not the spot.
  expect(change).not.toHaveBeenCalled();
  at("pointermove", 80, 22);
  at("pointermove", 120, 28);
  at("pointerup", 120, 28);
  const [, cutoff, res] = /lpf\(([\d.]+), ([\d.]+)\)/.exec(change.mock.lastCall![0] as string)!;
  expect(Number(cutoff)).toBeGreaterThan(700);
  expect(Number(res)).toBe(0.45);
});
