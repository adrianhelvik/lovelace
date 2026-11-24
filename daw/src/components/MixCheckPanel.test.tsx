// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const core = vi.hoisted(() => ({ invoke: vi.fn() }));
const dialog = vi.hoisted(() => ({ open: vi.fn(), save: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => core);
vi.mock("@tauri-apps/plugin-dialog", () => dialog);

import type { Report } from "../mixCheck";
import { mixCheckProfiles, mixCheckReport } from "../testing/mixCheckReport";
import type { Session } from "../types";
import MixCheckPanel from "./MixCheckPanel";

const song = (volume = 0.8) => ({
  bpm: 120,
  time_signature: [4, 4],
  instruments: [],
  patterns: [],
  tracks: [
    { id: 1, name: "Kick", volume, clips: [] },
    { id: 2, name: "Bass", volume: 0.7, clips: [] },
  ],
}) as unknown as Session;

let answer: () => Promise<Report>;

function setup() {
  const [session, setSession] = createSignal(song());
  const onSelectTrack = vi.fn();
  render(() => <MixCheckPanel session={session()} onSelectTrack={onSelectTrack} />);
  return { setSession, onSelectTrack };
}

const checkButton = () => screen.getByRole("button", { name: "Check" });
const status = () => screen.getAllByRole("status")[0];
const analyzeCalls = () => core.invoke.mock.calls.filter(([name]) => name === "analyze_session");

async function runCheck() {
  fireEvent.click(checkButton());
  await waitFor(() => expect(status()?.textContent).toBe("Checked just now."));
}

beforeEach(() => {
  answer = () => Promise.resolve(mixCheckReport());
  core.invoke.mockImplementation(async (command: string) => {
    if (command === "analysis_profiles") return mixCheckProfiles;
    if (command === "analyze_session") return answer();
    throw new Error(`unknown command ${command}`);
  });
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("MixCheckPanel", () => {
  it("does not check the song on its own", async () => {
    setup();
    await waitFor(() => expect(screen.getByRole("option", { name: "Club" })).toBeTruthy());
    expect(analyzeCalls()).toHaveLength(0);
    expect(status()?.textContent).toMatch(/^Not checked yet\./);
  });

  it("starts on the streaming profile and checks with the profile chosen", async () => {
    setup();
    await waitFor(() => expect(screen.getByRole("option", { name: "Club" })).toBeTruthy());
    const picker = screen.getByRole<HTMLSelectElement>("combobox", { name: "Profile" });
    expect(picker.value).toBe("streaming");

    fireEvent.change(picker, { target: { value: "club" } });
    await runCheck();
    expect(analyzeCalls()[0]?.[1]).toEqual({ session: song(), profile: "club" });
  });

  it("disables Check and says Checking… while the check runs", async () => {
    let finish: (report: Report) => void = () => {};
    answer = () => new Promise((resolve) => { finish = resolve; });
    setup();
    fireEvent.click(checkButton());

    await waitFor(() => expect(status()?.textContent).toBe("Checking…"));
    expect((checkButton() as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(checkButton());
    expect(analyzeCalls()).toHaveLength(1);

    finish(mixCheckReport());
    await waitFor(() => expect(status()?.textContent).toBe("Checked just now."));
    expect((checkButton() as HTMLButtonElement).disabled).toBe(false);
  });

  it("shows a failed check with the reason it received", async () => {
    answer = () => Promise.reject(new Error("render failed: no tracks"));
    vi.spyOn(console, "error").mockImplementation(() => {});
    setup();
    fireEvent.click(checkButton());
    await waitFor(() => expect(status()?.textContent).toBe('Couldn\'t check the song. The error says: "render failed: no tracks". Try again.'));
  });

  it("shows the four headline numbers, each with its state", async () => {
    setup();
    await runCheck();
    const loudness = screen.getByLabelText("Loudness");
    expect(loudness.textContent).toContain("−9.6 LUFS");
    expect(loudness.textContent).toContain("target −14.0 LUFS");
    expect(loudness.getAttribute("data-state")).toBe("fine");
    const peak = screen.getByLabelText("True peak");
    expect(peak.textContent).toContain("ceiling −1.0 dBTP");
    expect(peak.getAttribute("data-state")).toBe("check");
    expect(screen.getByLabelText("Loudness range").textContent).toContain("4.2 LU");
    expect(screen.getByLabelText("Crest factor").textContent).toContain("10.4 dB");
  });

  it("groups the findings and keeps the notes closed until opened", async () => {
    setup();
    await runCheck();
    expect(screen.getByRole("heading", { name: "Problems 1" })).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Check 1" })).toBeTruthy();
    expect(screen.queryByText(/Bass dips 2.5 dB/)).toBeNull();

    const notes = screen.getByRole("button", { name: /Notes\s*3/ });
    expect(notes.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(notes);
    expect(screen.getByText(/Bass dips 2.5 dB/)).toBeTruthy();
  });

  it("opens a finding to show the advice, the measured values, the sources and what it cannot judge", async () => {
    setup();
    await runCheck();
    const row = screen.getByRole("button", { name: /The true peak is -0.4 dBTP/ });
    expect(screen.queryByText(/EBU R 128 and Spotify ask/)).toBeNull();
    fireEvent.click(row);

    const item = row.closest("li")!;
    expect(within(item).getByText(/EBU R 128 and Spotify ask/)).toBeTruthy();
    const measured = within(item).getByLabelText("Measured");
    expect(measured.textContent).toContain("True peak−0.4 dBTP");
    expect(measured.textContent).toContain("Ceiling−1.0 dBTP");
    expect(within(item).getByLabelText("Sources").textContent).toContain("EBU R 128 (2023)");
    expect(within(item).getByText(/How a given codec or player handles the peaks/)).toBeTruthy();
    expect(within(item).queryByRole("button", { name: /Show track/ })).toBeNull();
  });

  it("selects a track that a finding mentions", async () => {
    const { onSelectTrack } = setup();
    await runCheck();
    fireEvent.click(screen.getByRole("button", { name: /Notes/ }));
    fireEvent.click(screen.getByRole("button", { name: /Bass dips 2.5 dB/ }));

    fireEvent.click(screen.getByRole("button", { name: "Show track Bass" }));
    expect(onSelectTrack).toHaveBeenLastCalledWith(2);
    fireEvent.click(screen.getByRole("button", { name: "Show track Kick" }));
    expect(onSelectTrack).toHaveBeenLastCalledWith(1);
  });

  it("says when the song changed since the check, and not when it is the same again", async () => {
    const { setSession } = setup();
    await runCheck();
    setSession(song(0.5));
    expect(status()?.textContent).toBe("The song changed since this check.");
    setSession(song());
    expect(status()?.textContent).toBe("Checked just now.");
  });

  it("says when the profile changed since the check", async () => {
    setup();
    await runCheck();
    fireEvent.change(screen.getByRole("combobox", { name: "Profile" }), { target: { value: "club" } });
    expect(status()?.textContent).toBe("The profile or the reference changed since this check.");
  });

  it("checks against a reference file and can clear it", async () => {
    dialog.open.mockResolvedValue("/music/refs/Other Song.wav");
    setup();
    fireEvent.click(screen.getByRole("button", { name: "Reference…" }));
    await waitFor(() => expect(screen.getByText("Other Song.wav")).toBeTruthy());

    await runCheck();
    expect(analyzeCalls()[0]?.[1]).toEqual({ session: song(), profile: "streaming", referencePath: "/music/refs/Other Song.wav" });

    fireEvent.click(screen.getByRole("button", { name: "Clear the reference" }));
    expect(screen.queryByText("Other Song.wav")).toBeNull();
  });

  it("shows the tone, the stereo values, the tracks and the loudness over time", async () => {
    setup();
    await runCheck();
    expect(screen.getByRole("img", { name: "sub: +7.5 dB from the line" })).toBeTruthy();
    expect(screen.getByText("86 Hz, +12.4 dB")).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Stereo" })).toBeTruthy();
    expect(screen.getByText("Low end width, below 120 Hz")).toBeTruthy();
    expect(screen.getByText("Kick and Bass in the bass, 62% of the time, +1.5 dB apart")).toBeTruthy();
    expect(screen.getByRole("img", { name: "Loudness per bar" })).toBeTruthy();
    expect(screen.getByText("chorus")).toBeTruthy();
  });

  it("selects a track from its row in Tracks", async () => {
    const { onSelectTrack } = setup();
    await runCheck();
    const tracks = screen.getByRole("heading", { name: "Tracks" }).parentElement!;
    fireEvent.click(within(tracks).getByRole("button", { name: /Kick/ }));
    expect(onSelectTrack).toHaveBeenCalledWith(1);
  });

  it("leaves out the parts a mono song without stems has no data for", async () => {
    answer = () => Promise.resolve(mixCheckReport({ stereo: null, stems: null, reference: null, gain_reduction: [] }));
    setup();
    await runCheck();
    expect(screen.queryByRole("heading", { name: "Stereo" })).toBeNull();
    expect(screen.queryByRole("heading", { name: "Tracks" })).toBeNull();
    expect(screen.queryByRole("heading", { name: "Gain reduction" })).toBeNull();
    expect(screen.queryByText(/from the reference/)).toBeNull();
    expect(screen.getByRole("heading", { name: "Tone" })).toBeTruthy();
  });

  it("shows one row per gain-reduction series", async () => {
    answer = () => Promise.resolve(mixCheckReport({
      gain_reduction: [{ name: "master limiter", stage: "master", processor: "limiter", max_db: 6, mean_db: 1.5, p95_db: 4.2, median_active_db: 3, active_pct: 40 }],
    }));
    setup();
    await runCheck();
    expect(screen.getByRole("heading", { name: "Gain reduction" })).toBeTruthy();
    expect(screen.getByText("up to 6.0 dB, 95% of the time 4.2 dB or less")).toBeTruthy();
  });

  it("copies the report as JSON", async () => {
    const writeText = vi.fn<(text: string) => Promise<void>>(() => Promise.resolve());
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
    setup();
    const copy = screen.getByRole<HTMLButtonElement>("button", { name: "Copy report as JSON" });
    expect(copy.disabled).toBe(true);
    await runCheck();

    fireEvent.click(copy);
    await waitFor(() => expect(screen.getByText("Copied the report.")).toBeTruthy());
    expect(JSON.parse(writeText.mock.calls[0]![0])).toEqual(mixCheckReport());
  });

  it("says why the report could not be copied", async () => {
    const refused = Object.assign(new Error("Document is not focused."), { name: "NotAllowedError" });
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: vi.fn(() => Promise.reject(refused)) } });
    vi.spyOn(console, "error").mockImplementation(() => {});
    setup();
    await runCheck();
    fireEvent.click(screen.getByRole("button", { name: "Copy report as JSON" }));
    await waitFor(() => expect(screen.getByText(/^Couldn't copy the report\. The browser did not allow it/)).toBeTruthy());
  });
});
