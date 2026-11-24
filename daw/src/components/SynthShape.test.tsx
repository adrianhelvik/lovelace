// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, expect, it, vi } from "vitest";
import { createSignal } from "solid-js";
import SynthShape from "./SynthShape";

afterEach(cleanup);

it("shows a kick's drive as a plain control and offers no envelope or filter", () => {
  const change = vi.fn();
  render(() => <SynthShape expression="kick(0.5)" onChange={change} />);
  expect(screen.getByRole("figure", { name: "Kick drum" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Add envelope" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Add filter" })).toBeNull();
  const field = screen.getByRole<HTMLInputElement>("spinbutton", { name: "drive value" });
  expect(field.value).toBe("0.5");
  fireEvent.input(screen.getByRole("slider", { name: "drive slider" }), { target: { value: "0.7" } });
  expect(change).toHaveBeenLastCalledWith("kick(0.7)");
});

it("shows a hi-hat's decay in seconds", () => {
  render(() => <SynthShape expression="hat(0.08)" onChange={() => {}} />);
  expect(screen.getByRole<HTMLInputElement>("spinbutton", { name: "decay value" }).value).toBe("0.08");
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

it("shows the envelope as fields to type into, in milliseconds", () => {
  const change = vi.fn();
  render(() => <SynthShape expression="saw(@pitch) -> adsr(0.01, 0.2, 0.7, 0.3)" onChange={change} />);
  expect(screen.getByRole<HTMLInputElement>("spinbutton", { name: "attack value" }).value).toBe("10");
  expect(screen.getByRole<HTMLInputElement>("spinbutton", { name: "decay value" }).value).toBe("200");
  expect(screen.getByRole<HTMLInputElement>("spinbutton", { name: "sustain value" }).value).toBe("0.7");
  expect(screen.getByRole<HTMLInputElement>("spinbutton", { name: "release value" }).value).toBe("300");
  const attack = screen.getByRole("spinbutton", { name: "attack value" });
  fireEvent.focus(attack);
  fireEvent.input(attack, { target: { value: "25" } });
  fireEvent.keyDown(attack, { key: "Enter" });
  expect(change).toHaveBeenLastCalledWith("saw(@pitch) -> adsr(0.025, 0.2, 0.7, 0.3)");
});

it("shows the filter's cutoff and resonance as fields to type into", () => {
  const change = vi.fn();
  render(() => <SynthShape expression="saw(@pitch) -> lpf(700, 0.45)" onChange={change} />);
  const cutoff = screen.getByRole("spinbutton", { name: "cutoff value" });
  expect((cutoff as HTMLInputElement).value).toBe("700");
  fireEvent.focus(cutoff);
  fireEvent.input(cutoff, { target: { value: "2000" } });
  fireEvent.keyDown(cutoff, { key: "Enter" });
  expect(change).toHaveBeenLastCalledWith("saw(@pitch) -> lpf(2000, 0.45)");
  fireEvent.input(screen.getByRole("slider", { name: "resonance slider" }), { target: { value: "0.6" } });
  expect(change).toHaveBeenLastCalledWith("saw(@pitch) -> lpf(700, 0.6)");
});

it("labels an envelope handle while the pointer is over it", () => {
  render(() => <SynthShape expression="saw(@pitch) -> adsr(0.01, 0.2, 0.7, 0.3)" onChange={() => {}} />);
  const handle = document.querySelector("[data-envelope-handle=a]")!;
  fireEvent.pointerEnter(handle);
  expect(screen.getByText("Attack 10 ms")).toBeTruthy();
  fireEvent.pointerLeave(handle);
  expect(screen.queryByText("Attack 10 ms")).toBeNull();
});

it("draws larger pictures when it has the room", () => {
  render(() => <SynthShape expression="saw(@pitch) -> adsr(0.01, 0.2, 0.7, 0.3) -> lpf(700, 0.45)" onChange={() => {}} wide />);
  const envelope = screen.getByRole("img", { name: /amplitude envelope/ });
  expect(Number(envelope.getAttribute("viewBox")!.split(" ")[2])).toBeGreaterThanOrEqual(260);
});

it("shows how far the envelope opens the filter, as a typed amount and as a shaded range", () => {
  const change = vi.fn();
  render(() => <SynthShape expression="saw(@pitch) -> lpf_env(400, 4000, 0.3)" onChange={change} />);
  const amount = screen.getByRole<HTMLInputElement>("spinbutton", { name: "env amount value" });
  expect(amount.value).toBe("4000");
  amount.focus();
  fireEvent.input(amount, { target: { value: "-300" } });
  fireEvent.keyDown(amount, { key: "Enter" });
  expect(change).toHaveBeenLastCalledWith("saw(@pitch) -> lpf_env(400, -300, 0.3)");
  const picture = screen.getByRole("img", { name: /lpf response/ });
  expect(picture.getAttribute("aria-label")).toContain("opens to 4.4 kHz at the envelope's peak");
  expect(picture.querySelector("[data-filter-range]")).toBeTruthy();
  expect(picture.querySelector("[data-filter-peak]")).toBeTruthy();
});

it("shows no amount and no range for a filter that does not move", () => {
  render(() => <SynthShape expression="saw(@pitch) -> lpf(400, 0.3)" onChange={() => {}} />);
  expect(screen.queryByRole("spinbutton", { name: /amount value/ })).toBeNull();
  expect(screen.getByRole("img", { name: /lpf response/ }).querySelector("[data-filter-range]")).toBeNull();
});

const LFO_SOUND = "saw(@pitch) -> lpf(900, 0.3) -> modulate(5hz, \"sine\", cutoff: 1) -> adsr(0.01, 0.2, 0.7, 0.3)";

function typeInto(name: string, value: string) {
  const field = screen.getByRole("spinbutton", { name });
  fireEvent.focus(field);
  fireEvent.input(field, { target: { value } });
  fireEvent.keyDown(field, { key: "Enter" });
}

it("offers an LFO for a sound without one", () => {
  const change = vi.fn();
  render(() => <SynthShape expression="saw(@pitch) -> adsr(0.01, 0.2, 0.7, 0.3)" onChange={change} />);
  fireEvent.click(screen.getByRole("button", { name: "Add LFO" }));
  expect(change).toHaveBeenLastCalledWith("saw(@pitch) -> modulate(5hz, \"sine\", pitch: 0.2) -> adsr(0.01, 0.2, 0.7, 0.3)");
});

it("shows the LFO's rate, shape and targets, each typed into text", () => {
  const change = vi.fn();
  render(() => <SynthShape expression={LFO_SOUND} onChange={change} />);
  expect(screen.getByRole("figure", { name: "LFO" })).toBeTruthy();
  expect(screen.getByRole("img", { name: /LFO wave: sine, 5 cycles in 1 second/ })).toBeTruthy();
  expect(screen.getByRole<HTMLInputElement>("spinbutton", { name: "Rate value" }).value).toBe("5");
  expect(screen.getByRole<HTMLInputElement>("spinbutton", { name: "Wobble value" }).value).toBe("1");
  expect(screen.getByRole<HTMLInputElement>("spinbutton", { name: "Vibrato value" }).value).toBe("0");
  typeInto("Rate value", "2.5");
  expect(change).toHaveBeenLastCalledWith(LFO_SOUND.replace("5hz", "2.5hz"));
  typeInto("Tremolo value", "50");
  expect(change).toHaveBeenLastCalledWith(LFO_SOUND.replace("cutoff: 1", "cutoff: 1, level: 0.5"));
  fireEvent.click(screen.getByRole("button", { name: "Triangle LFO" }));
  expect(change).toHaveBeenLastCalledWith(LFO_SOUND.replace("\"sine\"", "\"triangle\""));
  fireEvent.click(screen.getByRole("button", { name: "Sync the rate to the tempo" }));
  expect(change).toHaveBeenLastCalledWith(LFO_SOUND.replace("5hz", "1/8"));
  fireEvent.click(screen.getByRole("checkbox", { name: "Restart on each note" }));
  expect(change).toHaveBeenLastCalledWith(LFO_SOUND.replace("cutoff: 1", "cutoff: 1, retrigger: false"));
  fireEvent.click(screen.getByRole("button", { name: "Remove the LFO" }));
  expect(change).toHaveBeenLastCalledWith("saw(@pitch) -> lpf(900, 0.3) -> adsr(0.01, 0.2, 0.7, 0.3)");
});

it("shows a synced rate as a note length to pick", () => {
  const change = vi.fn();
  const sound = LFO_SOUND.replace("5hz", "1/16");
  render(() => <SynthShape expression={sound} onChange={change} />);
  const rate = screen.getByRole<HTMLSelectElement>("combobox", { name: "Rate" });
  expect(rate.selectedOptions[0]!.textContent).toBe("1/16");
  expect(screen.getByRole("img", { name: /16 cycles in 1 bar/ })).toBeTruthy();
  const quarter = [...rate.options].find((o) => o.textContent === "1/4")!;
  fireEvent.change(rate, { target: { value: quarter.value } });
  expect(change).toHaveBeenLastCalledWith(LFO_SOUND.replace("5hz", "1/4"));
});

it("shows the parts it cannot edit as text, and leaves them alone", () => {
  const change = vi.fn();
  render(() => <SynthShape expression="sine(55hz) -> lpf(160hz, 0.08) -> drive(0.8)" onChange={change} />);
  const custom = screen.getByRole("figure", { name: "Custom" });
  expect(custom.textContent).toContain("drive(0.8)");
  expect(change).not.toHaveBeenCalled();
});

const BLEND_SOUND = "saw(@pitch) -> blend(\"square\", semitones: 7, mix: 0.3) -> lpf(900, 0.3) -> adsr(0.01, 0.2, 0.7, 0.3)";

it("offers a second oscillator for an oscillator, and none for a drum", () => {
  const change = vi.fn();
  render(() => <SynthShape expression="saw(@pitch) -> adsr(0.01, 0.2, 0.7, 0.3)" onChange={change} />);
  fireEvent.click(screen.getByRole("button", { name: "Add second oscillator" }));
  expect(change).toHaveBeenLastCalledWith("saw(@pitch) -> blend(\"saw\", cents: 7, mix: 0.5) -> adsr(0.01, 0.2, 0.7, 0.3)");
  cleanup();
  render(() => <SynthShape expression="kick(0.5)" onChange={change} />);
  expect(screen.queryByRole("button", { name: "Add second oscillator" })).toBeNull();
});

it("shows the second oscillator's wave, pitch and levels, each typed into text, over a picture of the sum", () => {
  const change = vi.fn();
  render(() => <SynthShape expression={BLEND_SOUND} onChange={change} />);
  expect(screen.getByRole("figure", { name: "Second oscillator" })).toBeTruthy();
  expect(screen.getByRole("img", { name: /summed wave: saw and square 7 semitones up/ })).toBeTruthy();
  expect(screen.getByRole<HTMLInputElement>("spinbutton", { name: "Pitch value" }).value).toBe("7");
  expect(screen.getByRole<HTMLInputElement>("spinbutton", { name: "Mix value" }).value).toBe("30");
  typeInto("Fine value", "-12");
  expect(change).toHaveBeenLastCalledWith(BLEND_SOUND.replace("semitones: 7,", "semitones: 7, cents: -12,"));
  typeInto("Sub value", "40");
  expect(change).toHaveBeenLastCalledWith(BLEND_SOUND.replace("mix: 0.3", "mix: 0.3, sub: 0.4"));
  typeInto("Noise value", "5");
  expect(change).toHaveBeenLastCalledWith(BLEND_SOUND.replace("mix: 0.3", "mix: 0.3, noise: 0.05"));
  fireEvent.click(screen.getByRole("button", { name: "Second oscillator: sine" }));
  expect(change).toHaveBeenLastCalledWith(BLEND_SOUND.replace("\"square\"", "\"sine\""));
  fireEvent.click(screen.getByRole("button", { name: "Remove the second oscillator" }));
  expect(change).toHaveBeenLastCalledWith("saw(@pitch) -> lpf(900, 0.3) -> adsr(0.01, 0.2, 0.7, 0.3)");
});

it("lets you type an FM ratio and depth, held to the sliders' ranges", () => {
  const change = vi.fn();
  render(() => <SynthShape expression="fm(saw(@pitch), sine(@pitch * 0.5), 529)" onChange={change} />);
  const ratio = screen.getByRole<HTMLInputElement>("textbox", { name: "FM ratio value" });
  const depth = screen.getByRole<HTMLInputElement>("textbox", { name: "FM depth value" });
  expect(ratio.value).toBe("0.50");
  expect(depth.value).toBe("529 Hz");

  fireEvent.focus(ratio);
  fireEvent.input(ratio, { target: { value: "3.5" } });
  fireEvent.keyDown(ratio, { key: "Enter" });
  expect(change).toHaveBeenLastCalledWith("fm(saw(@pitch), sine(@pitch * 3.5), 529)");

  // Far past the top of the slider: held to its maximum, never passed through.
  fireEvent.focus(depth);
  fireEvent.input(depth, { target: { value: "90000 Hz" } });
  fireEvent.blur(depth);
  expect(change).toHaveBeenLastCalledWith("fm(saw(@pitch), sine(@pitch * 0.5), 2000)");

  // Text with no number keeps the old value.
  change.mockClear();
  fireEvent.focus(depth);
  fireEvent.input(depth, { target: { value: "loud" } });
  fireEvent.blur(depth);
  expect(change).not.toHaveBeenCalled();
});

it("resets the filter on a double click once the parent starts listening for changes", () => {
  const change = vi.fn();
  const [onChange, setOnChange] = createSignal<((expression: string) => void) | undefined>(undefined);
  render(() => <SynthShape {...{ expression: "saw(@pitch) -> lpf(700, 0.45)", get onChange() { return onChange(); } }} />);
  setOnChange(() => change);
  const picture = screen.getByRole("img", { name: /lpf response/ });
  fireEvent.dblClick(picture);
  expect(change).toHaveBeenCalledOnce();
  expect(change.mock.lastCall![0]).toMatch(/lpf\(1000, 0\.3\)/);
});
