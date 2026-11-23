// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from "@solidjs/testing-library";
import { afterEach, expect, it, vi } from "vitest";

import { parseKit } from "../kit";
import KitPads from "./KitPads";

afterEach(cleanup);

const KIT = parseKit(`kit {
  C2: pad("Kick", kick(0.72)),
  D2: pad("Snare", snare(0.58)),
}`)!;

function renderPads() {
  const onChange = vi.fn<(expression: string, discrete: boolean) => void>();
  const onAudition = vi.fn<(expression: string) => void>();
  render(() => <KitPads kit={KIT} onChange={onChange} onAudition={onAudition} />);
  const last = () => parseKit(onChange.mock.lastCall![0])!;
  return { onChange, onAudition, last };
}

it("lists each pad with its row, name and library sound", () => {
  renderPads();
  const pads = within(screen.getByRole("list", { name: "Pads" })).getAllByRole("listitem");
  expect(pads).toHaveLength(2);
  expect((within(pads[0]!).getByRole("textbox") as HTMLInputElement).value).toBe("Kick");
  expect(within(pads[0]!).getByRole("button", { name: "Change the sound of Kick" }).textContent).toBe("Analog Kick");
  expect(pads[1]!.textContent).toContain("D2");
});

it("renames a pad and removes a pad, each as its own undo step", async () => {
  const { onChange, last } = renderPads();
  await fireEvent.change(screen.getByRole("textbox", { name: "Name of the pad on D2" }), { target: { value: " Rim " } });
  expect(last().pads[1]!.name).toBe("Rim");
  expect(onChange.mock.lastCall![1]).toBe(true);
  await fireEvent.click(screen.getByRole("button", { name: "Remove Kick" }));
  expect(last().pads.map((p) => p.name)).toEqual(["Snare"]);
});

it("sets a pad's level and pan while the slider moves", async () => {
  const { onChange, last } = renderPads();
  await fireEvent.input(screen.getByRole("slider", { name: "Level of Snare" }), { target: { value: "-6" } });
  expect(last().pads[1]!.levelDb).toBe(-6);
  expect(onChange.mock.lastCall![1]).toBe(false);
  await fireEvent.input(screen.getByRole("slider", { name: "Pan of Kick" }), { target: { value: "-0.5" } });
  expect(last().pads[0]!.pan).toBe(-0.5);
});

it("changes a pad's sound and adds a pad from the sound picker", async () => {
  const { last } = renderPads();
  await fireEvent.click(screen.getByRole("button", { name: "Change the sound of Snare" }));
  await fireEvent.click(screen.getByRole("button", { name: /^Clap\b/ }));
  expect(last().pads[1]!.sound).toBe("clap()");

  await fireEvent.click(screen.getByRole("button", { name: "+ Add pad" }));
  await fireEvent.click(screen.getByRole("button", { name: /^Open Hat\b/ }));
  expect(last().pads.map((p) => [p.pitch, p.name, p.sound])).toEqual([
    [36, "Kick", "kick(0.72)"], [38, "Snare", "snare(0.58)"], [39, "Open Hat", "hat(0.3)"],
  ]);
});

it("plays one pad's hit", async () => {
  const { onAudition } = renderPads();
  await fireEvent.click(screen.getByRole("button", { name: "Play Snare" }));
  expect(parseKit(onAudition.mock.lastCall![0])).toEqual({ pads: [{ pitch: 60, name: "Snare", sound: "snare(0.58)", levelDb: 0, pan: 0, note: 38 }] });
});

it.each([["Change the sound of Kick"], ["+ Add pad"]])("opens the pad picker from %s on drum sounds, without whole kits", async (button) => {
  renderPads();
  await fireEvent.click(screen.getByRole("button", { name: button }));
  expect(screen.getByRole("button", { name: "Synth Drums" }).getAttribute("aria-pressed")).toBe("true");
  const choices = [...document.querySelectorAll("[data-preset-choice]")].map((el) => el.textContent ?? "");
  expect(choices.length).toBeGreaterThan(0);
  expect(choices.some((text) => /Analog Kick/.test(text))).toBe(true);
  expect(choices.some((text) => /^(GM )?drum kit/i.test(text.trim()))).toBe(false);
  await fireEvent.click(screen.getByRole("button", { name: "All" }));
  const all = [...document.querySelectorAll("[data-preset-choice]")].map((el) => el.textContent ?? "");
  expect(all.some((text) => /^(GM )?drum kit/i.test(text.trim()))).toBe(false);
});

it("keeps the mouse wheel inside the pad picker's list", async () => {
  renderPads();
  await fireEvent.click(screen.getByRole("button", { name: "Change the sound of Kick" }));
  const scroller = document.querySelector("[data-preset-choice]")!.closest<HTMLElement>(".overflow-y-auto")!;
  expect(scroller.className).toContain("overscroll-contain");
});
