// @vitest-environment jsdom
import { listen } from "@tauri-apps/api/event";
import { cleanup, render, screen } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import LoudnessReadout from "./LoudnessReadout";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

type Handler = (event: { payload: unknown }) => void;

let handler: Handler | undefined;
let removed = 0;

beforeEach(() => {
  handler = undefined;
  removed = 0;
  vi.mocked(listen).mockReset().mockImplementation((name, h) => {
    if (name === "transport://loudness") handler = h as Handler;
    return Promise.resolve(() => {
      removed += 1;
    });
  });
});

afterEach(cleanup);

/** Waits for the readout to listen, then sends one loudness event. */
async function emit(momentary: number | null, shortTerm: number | null) {
  await vi.waitFor(() => expect(handler).toBeDefined());
  handler!({ payload: { momentary_lufs: momentary, short_term_lufs: shortTerm } });
}

function setup(compact = false) {
  const [playing, setPlaying] = createSignal(true);
  const view = render(() => <LoudnessReadout playing={playing()} compact={compact} />);
  return { setPlaying, view };
}

const noReading = () => screen.getByRole("group", { name: "Short-term loudness: no reading" });

describe("LoudnessReadout", () => {
  it("shows – before any reading", () => {
    setup();
    expect(noReading().textContent).toBe("–");
  });

  it("shows the short-term loudness with one decimal and the momentary loudness on the bar", async () => {
    setup();
    await emit(-12, -14.24);

    const group = screen.getByRole("group", { name: "Short-term loudness −14.2 LUFS" });
    expect(group.textContent).toBe("−14.2 LUFS");
    expect(group.title).toContain("Momentary loudness −12.0 LUFS");
    const bar = screen.getByRole("meter", { name: "Momentary loudness" });
    expect(bar.getAttribute("aria-valuetext")).toBe("−12.0 LUFS");
    expect(bar.getAttribute("aria-valuenow")).toBe("-12");
  });

  it("shows – when the master goes silent", async () => {
    setup();
    await emit(-12, -14.2);
    await emit(null, null);

    expect(noReading().textContent).toBe("–");
    expect(screen.getByRole("meter", { name: "Momentary loudness" }).getAttribute("aria-valuetext")).toBe("No reading");
  });

  it("shows – while the transport is stopped, even when an event arrives", async () => {
    const { setPlaying } = setup(true);
    setPlaying(false);
    await emit(-12, -14.2);

    expect(noReading().textContent).toBe("–");
  });

  it("clears the value when the transport stops, so the next start does not show it", async () => {
    const { setPlaying } = setup(true);
    await emit(-12, -14.2);
    setPlaying(false);
    expect(noReading().textContent).toBe("–");

    setPlaying(true);
    expect(noReading().textContent).toBe("–");
  });

  it("shares one listener between readouts and removes it when the last one unmounts", async () => {
    const first = render(() => <LoudnessReadout playing />);
    const second = render(() => <LoudnessReadout playing compact />);
    await emit(-12, -14.2);

    expect(listen).toHaveBeenCalledTimes(1);
    expect(screen.getAllByText("−14.2 LUFS")).toHaveLength(2);

    first.unmount();
    expect(removed).toBe(0);
    second.unmount();
    expect(removed).toBe(1);
  });

  it("starts from – after every readout unmounted", async () => {
    const { view } = setup();
    await emit(-12, -14.2);
    view.unmount();

    setup();
    expect(noReading().textContent).toBe("–");
  });

  it("removes a listener that registers after the readout unmounted", async () => {
    let finish: (remove: () => void) => void = () => {};
    vi.mocked(listen).mockImplementation(() => new Promise((resolve) => { finish = resolve; }));
    const remove = vi.fn();
    const { view } = setup();
    view.unmount();

    finish(remove);
    await vi.waitFor(() => expect(remove).toHaveBeenCalledTimes(1));
  });
});
