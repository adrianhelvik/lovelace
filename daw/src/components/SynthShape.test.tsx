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
