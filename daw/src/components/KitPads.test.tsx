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

/** A drag from the Files tab, as a pad sees it at the drop. */
function draggedFile(path: string) {
  const data: Record<string, string> = { "application/x-lovelace-audio-file": path };
  return { types: Object.keys(data), getData: (type: string) => data[type] ?? "", dropEffect: "none" };
}

it("puts a file dropped on a pad on that pad, and keeps the drop from reaching the page", async () => {
  const { last } = renderPads();
  const snare = document.querySelector('[data-pad-pitch="38"]')!;
  const pageDrop = vi.fn();
  window.addEventListener("drop", pageDrop);
  const over = await fireEvent.dragOver(snare, { dataTransfer: draggedFile("/Samples/Snares/Rim.wav") });
  expect(over).toBe(false);
  await fireEvent.drop(snare, { dataTransfer: draggedFile("/Samples/Snares/Rim.wav") });
  window.removeEventListener("drop", pageDrop);
  expect(last().pads[1]).toMatchObject({ name: "Snare", sound: 'file("/Samples/Snares/Rim.wav")', note: 60 });
  expect(pageDrop).not.toHaveBeenCalled();
});

it("shows the name of a pad's file as its sound", () => {
  render(() => <KitPads kit={parseKit('kit {\n  C2: pad("Kick", file("/Samples/Kicks/Deep.wav"), note: C4),\n}')!} onChange={() => {}} />);
  expect(screen.getByRole("button", { name: "Change the sound of Kick" }).textContent).toBe("Deep.wav");
});

it("puts a file picked with From a file… on a pad and on a new pad", async () => {
  const onChange = vi.fn<(expression: string, discrete: boolean) => void>();
  const pickFile = vi.fn(async () => "/Samples/Kicks/Deep.wav");
  render(() => <KitPads kit={KIT} onChange={onChange} onPickFile={pickFile} />);
  await fireEvent.click(screen.getByRole("button", { name: "Change the sound of Kick" }));
  await fireEvent.click(screen.getByRole("button", { name: "From a file…" }));
  await vi.waitFor(() => expect(onChange).toHaveBeenCalled());
  expect(parseKit(onChange.mock.lastCall![0])!.pads[0]).toMatchObject({ name: "Kick", sound: 'file("/Samples/Kicks/Deep.wav")', note: 60 });

  await fireEvent.click(screen.getByRole("button", { name: "+ Add pad" }));
  await fireEvent.click(screen.getByRole("button", { name: "From a file…" }));
  await vi.waitFor(() => expect(onChange).toHaveBeenCalledTimes(2));
  expect(parseKit(onChange.mock.lastCall![0])!.pads[2]).toMatchObject({ pitch: 39, name: "Deep", sound: 'file("/Samples/Kicks/Deep.wav")', note: 60 });
});
