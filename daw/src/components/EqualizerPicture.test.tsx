// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, expect, it } from "vitest";
import { withEffectParam } from "../effects";
import { BANDS, EQUALIZER_KIND, bandParams } from "../equalizer";
import { EQUALIZER_FRAME as F } from "../equalizerPicture";
import type { EffectSpec } from "../types";
import EqualizerPicture from "./EqualizerPicture";

afterEach(cleanup);

const BELL2 = 3;
const flat = (): EffectSpec => ({ kind: EQUALIZER_KIND, params: BANDS.flatMap((b) => [b.freq, b.level, b.shape, b.on ? 1 : 0]), enabled: true });

/** The EQ in a holder that stores every change, as the Track panel does. */
function show(start: EffectSpec) {
  const [effect, setEffect] = createSignal(start);
  const automated: number[] = [];
  render(() => <EqualizerPicture effect={effect()} onParam={(param, value) => setEffect((e) => withEffectParam(e, param, value))}
    onAutomate={(param) => automated.push(param)} />);
  const svg = document.querySelector<SVGSVGElement>("[data-effect-picture=equalizer]")!;
  svg.getBoundingClientRect = () => ({ left: 0, top: 0, width: F.width, height: F.height }) as DOMRect;
  const point = (band: number) => {
    const circle = svg.querySelector(`[data-band-handle='${band + 1}'] circle:last-of-type`)!;
    return { clientX: Number(circle.getAttribute("cx")), clientY: Number(circle.getAttribute("cy")) };
  };
  return { effect, svg, point, automated };
}

const editor = () => document.querySelector<HTMLElement>("[data-band-editor]")!;

it("shows the picked band's values, and a chip picks another band", async () => {
  show(flat());
  expect(editor().getAttribute("data-band-editor")).toBe("Low cut");
  expect(within(editor()).getByLabelText("Slope")).toBeTruthy();
  await fireEvent.click(screen.getByRole("tab", { name: /^Bell 2:/ }));
  expect(editor().getAttribute("data-band-editor")).toBe("Bell 2");
  expect(within(editor()).getByLabelText("Gain value")).toBeTruthy();
  expect(screen.getByRole("tab", { name: /^Bell 2:/ }).getAttribute("aria-selected")).toBe("true");
  // The low cut's slope list gives way to the bell's Q slider.
  expect(within(editor()).queryByRole("combobox")).toBeNull();
  expect(within(editor()).getByRole("slider", { name: "Q slider" })).toBeTruthy();
});

it("sets a value from the picked band's control", async () => {
  const { effect } = show(flat());
  await fireEvent.click(screen.getByRole("tab", { name: /^Bell 2:/ }));
  const input = within(editor()).getByLabelText("Gain value") as HTMLInputElement;
  await fireEvent.focus(input);
  await fireEvent.input(input, { target: { value: "-4.5" } });
  await fireEvent.keyDown(input, { key: "Enter" });
  expect(effect().params[bandParams(BELL2).level]).toBe(-4.5);
});

it("shows the band under the pointer as a faint curve of its own", async () => {
  const { svg, point } = show(flat());
  expect(svg.querySelector("[data-band-curve]")).toBeNull();
  await fireEvent.pointerMove(svg, { ...point(BELL2), pointerId: 1 });
  expect(svg.querySelector("[data-band-curve]")!.getAttribute("data-band-curve")).toBe("4");
  await fireEvent.pointerLeave(svg);
  expect(svg.querySelector("[data-band-curve]")).toBeNull();
});

it("sets a bell's Q with the wheel over its point", async () => {
  const { svg, point, effect } = show(flat());
  await fireEvent.wheel(svg, { ...point(BELL2), deltaY: -300 });
  expect(effect().params[bandParams(BELL2).shape]).toBe(2);
  expect(editor().getAttribute("data-band-editor")).toBe("Bell 2");
});

it("sets a bell's Q with an Alt drag, and picks the band it grabs", async () => {
  const { svg, point, effect } = show(flat());
  const at = point(BELL2);
  await fireEvent.pointerDown(svg, { ...at, button: 0, pointerId: 1 });
  await fireEvent.pointerMove(svg, { clientX: at.clientX, clientY: at.clientY - 30, altKey: true, pointerId: 1 });
  await fireEvent.pointerUp(svg, { pointerId: 1 });
  expect(effect().params[bandParams(BELL2).shape]).toBe(2);
  expect(effect().params[bandParams(BELL2).freq]).toBe(1000);
});

it("turns the picked band off from its switch, and the point goes hollow", async () => {
  const { svg, effect } = show(flat());
  await fireEvent.click(screen.getByRole("tab", { name: /^Bell 2:/ }));
  await fireEvent.click(within(editor()).getByRole("button", { name: "Turn Bell 2 off" }));
  expect(effect().params[bandParams(BELL2).on]).toBe(0);
  expect(svg.querySelector("[data-band-handle='4']")!.getAttribute("data-on")).toBe("false");
});

it("locks a value a curve sets, in the picture and in its control", async () => {
  const start = flat();
  start.param_automation = { [bandParams(BELL2).level]: [{ beat: 0, value: 0 }, { beat: 4, value: -6 }] } as EffectSpec["param_automation"];
  const { svg, point, effect, automated } = show(start);
  const at = point(BELL2);
  await fireEvent.pointerDown(svg, { ...at, button: 0, pointerId: 1 });
  await fireEvent.pointerMove(svg, { clientX: at.clientX, clientY: at.clientY + 30, pointerId: 1 });
  await fireEvent.pointerUp(svg, { pointerId: 1 });
  expect(effect().params[bandParams(BELL2).level]).toBe(0);
  const gain = within(editor()).getByLabelText("Gain value").closest("[title]")!;
  expect(gain.getAttribute("title")).toBe("A curve sets this value");
  await fireEvent.click(within(editor()).getByRole("button", { name: "Show Bell 2 gain curve" }));
  expect(automated).toEqual([bandParams(BELL2).level]);
});
