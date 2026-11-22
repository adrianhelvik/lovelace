// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { EffectSpec, Session } from "./types";

const tauri = await vi.hoisted(async () => (await import("./testing/fakeTauri")).createFakeTauri());
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke, isTauri: () => true }));
vi.mock("@tauri-apps/api/event", () => ({ listen: tauri.listen }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => tauri.appWindow }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(async () => null), save: vi.fn(async () => null), ask: vi.fn(async () => true), confirm: vi.fn(async () => true), message: vi.fn() }));

import App from "./App";
import { BANDS, EQUALIZER_KIND, bandParams } from "./equalizer";
import { EQ_MAX_DB, EQ_MIN_DB } from "./equalizerPicture";
import { FREQUENCY_FRAME as F } from "./frequencyPicture";
import { dbToY, freqToX, plotHeight } from "./pictureFrame";
import { migrateSessionToProject } from "./projectDocument";

Element.prototype.scrollIntoView = vi.fn();
beforeEach(() => tauri.reset());
afterEach(cleanup);

const BELL2 = 3;
const flat = () => BANDS.flatMap((band) => [band.freq, band.level, band.shape, band.on ? 1 : 0]);

/** A song with one synth track and a flat EQ on it. */
async function startWithEq() {
  const notes = [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }];
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4], instruments: [], patterns: [],
    tracks: [{ id: 1, name: "Bass", instrument: "saw(@pitch) -> adsr(0.01, 0.1, 0.8, 0.2)", volume: 1,
      effects: [{ kind: EQUALIZER_KIND, params: flat(), enabled: true }],
      clips: [{ id: 1, start_bars: 0, length_bars: 4, notes }] }],
    buses: [], master_effects: [],
  } as unknown as Session);
  tauri.respond("recents_get", ["/projects/bass.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1), { timeout: 10000 });
  await fireEvent.click(await screen.findByRole("button", { name: "Show arrangement" }));
  await fireEvent.click(await screen.findByRole("button", { name: /^Open effects for Bass/ }));
}

const trackPanel = () => screen.getByRole("region", { name: /^Track panel · / });

/** The EQ the app plays, from its latest `transport_play`. */
function playedEq(): EffectSpec {
  const calls = tauri.calls("transport_play");
  const session = (calls[calls.length - 1]![1] as { session: Session }).session;
  return session.tracks[0]!.effects!.find((e) => e.kind === EQUALIZER_KIND)!;
}

it("stores a bell's new frequency and gain from a drag of its point, and plays them", async () => {
  await startWithEq();
  await fireEvent.click(within(trackPanel()).getByRole("button", { name: /^EQ,/ }));
  const picture = trackPanel().querySelector<SVGSVGElement>("[data-effect-picture=equalizer]")!;
  // The picture fills its view box one to one, so client units are view box units.
  picture.getBoundingClientRect = () => ({ left: 0, top: 0, width: F.width, height: F.height }) as DOMRect;
  const x = freqToX(F, 1000);
  const y = dbToY(F, 0, EQ_MIN_DB, EQ_MAX_DB);
  const quarter = plotHeight(F) / 4;
  await fireEvent.pointerDown(picture, { clientX: x, clientY: y, button: 0, pointerId: 1 });
  // A quarter of the picture's height down is 12 dB down.
  await fireEvent.pointerMove(picture, { clientX: x, clientY: y + quarter, pointerId: 1 });
  await fireEvent.pointerUp(picture, { clientX: x, clientY: y + quarter, pointerId: 1 });

  const editor = trackPanel().querySelector<HTMLElement>("[data-band-editor]")!;
  expect(editor.getAttribute("data-band-editor")).toBe("Bell 2");
  expect((within(editor).getByLabelText("Gain value") as HTMLInputElement).value).toBe("-12");
  expect(within(trackPanel()).getByRole("button", { name: /^EQ, Bell 2 −12 dB/ })).toBeTruthy();

  await fireEvent.click(screen.getByRole("button", { name: /^(Play|Stop)$/ }));
  await waitFor(() => expect(tauri.calls("transport_play").length).toBeGreaterThan(0));
  expect(playedEq().params[bandParams(BELL2).level]).toBe(-12);
}, 30000);

it("switches a band on with a double-click on its point", async () => {
  await startWithEq();
  await fireEvent.click(within(trackPanel()).getByRole("button", { name: /^EQ,/ }));
  const picture = trackPanel().querySelector<SVGSVGElement>("[data-effect-picture=equalizer]")!;
  picture.getBoundingClientRect = () => ({ left: 0, top: 0, width: F.width, height: F.height }) as DOMRect;
  const lowCut = picture.querySelector("[data-band-handle='1'] circle:last-of-type")!;
  const x = Number(lowCut.getAttribute("cx"));
  const y = Number(lowCut.getAttribute("cy"));
  expect(picture.querySelector("[data-band-handle='1']")!.getAttribute("data-on")).toBe("false");
  await fireEvent.dblClick(picture, { clientX: x, clientY: y });
  expect(picture.querySelector("[data-band-handle='1']")!.getAttribute("data-on")).toBe("true");
  expect(within(trackPanel()).getByRole("button", { name: /^EQ, Low cut 40 Hz/ })).toBeTruthy();
}, 30000);
