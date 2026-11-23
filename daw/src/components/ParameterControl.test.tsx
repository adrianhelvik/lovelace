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

it("maps the middle of a log slider to the geometric mean of min and max", () => {
  const input = vi.fn();
  render(() => <ParameterControl label="freq" value={10} min={10} max={1000} step={1} scale="log" onInput={input} />);
  fireEvent.input(screen.getByRole("slider", { name: "freq slider" }), { target: { value: "0.5" } });
  expect(input).toHaveBeenCalledWith(100);
});

it("places a log slider by the value's ratio and keeps the field in real units", () => {
  render(() => <ParameterControl label="freq" value={100} min={10} max={1000} step={1} scale="log" onInput={() => {}} />);
  expect(Number((screen.getByRole("slider", { name: "freq slider" }) as HTMLInputElement).value)).toBeCloseTo(0.5);
  expect((screen.getByRole("spinbutton", { name: "freq value" }) as HTMLInputElement).value).toBe("100");
});

it("moves a log slider by at least one step when a small move rounds back to the same value", () => {
  const input = vi.fn();
  render(() => <ParameterControl label="cutoff" value={20} min={20} max={18000} step={10} scale="log" onInput={input} />);
  fireEvent.input(screen.getByRole("slider", { name: "cutoff slider" }), { target: { value: "0.001" } });
  expect(input).toHaveBeenCalledWith(30);
});

it("turns from a list of choices into a slider and back when the value it shows changes kind", () => {
  const [choices, setChoices] = createSignal<{ value: number; label: string }[] | undefined>([
    { value: 12, label: "12 dB/oct" }, { value: 24, label: "24 dB/oct" },
  ]);
  const [label, setLabel] = createSignal("Slope");
  render(() => <ParameterControl label={label()} value={24} min={0.1} max={48} step={0.1} choices={choices()} onInput={() => {}} />);
  expect(screen.getByRole("combobox", { name: "Slope" })).toBeTruthy();
  setLabel("Q");
  setChoices(undefined);
  expect(screen.queryByRole("combobox")).toBeNull();
  expect(screen.getByRole("slider", { name: "Q slider" })).toBeTruthy();
  setLabel("Slope");
  setChoices([{ value: 24, label: "24 dB/oct" }]);
  expect(screen.getByRole("combobox", { name: "Slope" })).toBeTruthy();
});

it("shows the range a modulator moves the value over, by octave on a log slider", () => {
  render(() => <ParameterControl label="cutoff" value={800} min={20} max={18000} step={1} scale="log" range={{ low: 400, high: 1600 }} onInput={() => {}} />);
  const band = document.querySelector<HTMLElement>("[data-mod-range]")!;
  const at = (hz: number) => Math.log(hz / 20) / Math.log(18000 / 20);
  expect(Number(band.dataset.from)).toBeCloseTo(at(400));
  expect(Number(band.dataset.to)).toBeCloseTo(at(1600));
  expect(band.getAttribute("title")).toBe("Moves from 400 to 1600");
});

it("marks the value the effect plays at, and no mark without one", () => {
  const [live, setLive] = createSignal<number | null>(null);
  render(() => <ParameterControl label="amount" value={0.5} min={0} max={1} step={0.01} range={{ low: 0.25, high: 0.75 }} live={live()} onInput={() => {}} />);
  expect(document.querySelector("[data-mod-live]")).toBeNull();
  setLive(0.7);
  expect(Number(document.querySelector<HTMLElement>("[data-mod-live]")!.dataset.at)).toBeCloseTo(0.7);
});
