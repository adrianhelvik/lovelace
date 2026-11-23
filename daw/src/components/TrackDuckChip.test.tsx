// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, expect, it } from "vitest";
import { parseKit } from "../kit";
import type { PadsOf } from "../trackDucks";
import type { Duck, Track } from "../types";
import TrackDuckChip from "./TrackDuckChip";

afterEach(cleanup);

const drums: Track = { id: 4, name: "Drum Kit 1", instrument: 'kit {\n  C2: pad("Kick", kick(0.72)),\n}', clips: [] };
const bass: Track = { id: 2, name: "Bass", instrument: "saw(@pitch)", clips: [] };
const duck: Duck = { trigger: "t_4", target: "t_2", trigger_pad: 36, amount_db: -6 } as Duck;
const padsOf: PadsOf = (t) => parseKit(t.instrument)?.pads ?? [];

function chipAt(top: number) {
  render(() => <TrackDuckChip duck={duck} tracks={[drums, bass]} padsOf={padsOf} onChange={() => {}} onRemove={() => {}} />);
  const chip = screen.getByRole("button", { name: /Open the duck settings/ });
  chip.getBoundingClientRect = () => ({ left: 1160, top, right: 1350, bottom: top + 20, width: 190, height: 20, x: 1160, y: top, toJSON: () => ({}) });
  return chip;
}

it("opens the duck settings whole inside the window when the chip sits at the bottom", async () => {
  const chip = chipAt(window.innerHeight - 30);
  await fireEvent.click(chip);
  const popover = screen.getByRole("dialog", { name: /^Duck from/ });
  const top = parseFloat(popover.style.top);
  const maxHeight = parseFloat(popover.style.maxHeight);
  expect(top).toBeGreaterThanOrEqual(0);
  expect(top + Math.min(220, maxHeight)).toBeLessThanOrEqual(window.innerHeight);
  expect(popover.style.overflowY || popover.className).toMatch(/auto/);
});

it("shows the pad on the chip, and keeps the kit's name in its full name", () => {
  const chip = chipAt(100);
  expect(chip.textContent).toContain("Kick");
  expect(chip.textContent).not.toContain("Drum Kit 1");
  expect(chip.getAttribute("aria-label")).toContain("Drum Kit 1 · Kick");
});
