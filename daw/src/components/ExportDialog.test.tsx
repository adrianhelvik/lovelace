// @vitest-environment jsdom
import { fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const core = vi.hoisted(() => ({ invoke: vi.fn() }));
const dialog = vi.hoisted(() => ({ open: vi.fn(), save: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => core);
vi.mock("@tauri-apps/plugin-dialog", () => dialog);

import type { ExportReport, LoudnessReport } from "../exportSettings";
import type { Session } from "../types";
import ExportDialog from "./ExportDialog";

const session = { bpm: 120, time_signature: [4, 4], instruments: [], patterns: [], tracks: [] } as unknown as Session;

const report = (patch: Partial<ExportReport> = {}): ExportReport => ({
  path: "/out/Night Drive.wav",
  format: "wav24",
  sample_rate: 48000,
  channels: 2,
  duration_seconds: 125.5,
  integrated_lufs: -14,
  loudness_range_lu: 4,
  true_peak_dbtp: -1.4,
  gain_db: 3.2,
  ceiling_limited: false,
  ...patch,
});

const measured: LoudnessReport = {
  integrated_lufs: -18.26,
  loudness_range_lu: 6,
  true_peak_dbtp: -3.04,
  sample_peak_dbfs: -3.2,
  max_momentary_lufs: -12,
  max_short_term_lufs: -14,
  duration_seconds: 125.5,
};

const unmounts: Array<() => void> = [];
function renderDialog(loopRegion: [number, number] | null = null, onExported = vi.fn()) {
  const onClose = vi.fn();
  const view = render(() => (
    <ExportDialog session={session} loopRegion={loopRegion} projectName="Night Drive" onExported={onExported} onClose={onClose} />
  ));
  unmounts.push(view.unmount);
  return { onClose, onExported, unmount: view.unmount };
}

const pressed = (name: string | RegExp) => screen.getByRole("button", { name }).getAttribute("aria-pressed");
const calls = (command: string) => core.invoke.mock.calls.filter(([name]) => name === command);

beforeEach(() => {
  const items = new Map<string, string>();
  Object.defineProperty(window, "localStorage", { configurable: true, value: {
    getItem: (key: string) => items.get(key) ?? null,
    setItem: (key: string, value: string) => void items.set(key, value),
  } });
  core.invoke.mockImplementation((command: string, args: { path?: string; dir?: string }) => {
    if (command === "bounce_session") return Promise.resolve(report({ path: args.path! }));
    if (command === "export_stems_report") return Promise.resolve([report({ path: `${args.dir}/Bass.wav` }), report({ path: `${args.dir}/Drums.wav` })]);
    if (command === "measure_session_loudness") return Promise.resolve(measured);
    return Promise.resolve(undefined);
  });
});

afterEach(() => {
  while (unmounts.length) unmounts.pop()!();
  vi.clearAllMocks();
});

describe("ExportDialog", () => {
  it("starts on the whole song as WAV 24-bit at the mix level", () => {
    renderDialog();
    expect(pressed("Whole song")).toBe("true");
    expect(pressed("WAV 24-bit")).toBe("true");
    expect(pressed("Off")).toBe("true");
    expect(pressed("Also export stems")).toBe("false");
  });

  it("offers the loop region only when one is set", () => {
    renderDialog();
    expect(screen.queryByRole("button", { name: /Loop region/ })).toBeNull();
    while (unmounts.length) unmounts.pop()!();
    renderDialog([16, 32]);
    expect(screen.getByRole("button", { name: /Loop region/ }).textContent).toContain("bars 5–9");
  });

  it("exports the loop region as FLAC at the chosen loudness and shows what was written", async () => {
    dialog.save.mockResolvedValue("/out/Night Drive (loop region).flac");
    const { onExported } = renderDialog([16, 32]);
    fireEvent.click(screen.getByRole("button", { name: /Loop region/ }));
    fireEvent.click(screen.getByRole("button", { name: "FLAC 24-bit" }));
    fireEvent.click(screen.getByRole("button", { name: /Streaming/ }));
    fireEvent.click(screen.getByRole("button", { name: "Export…" }));

    await screen.findByText("Wrote Night Drive (loop region).flac");
    expect(dialog.save).toHaveBeenCalledWith({
      defaultPath: "Night Drive (loop region).flac",
      filters: [{ name: "FLAC Audio", extensions: ["flac"] }],
    });
    expect(calls("bounce_session")).toEqual([["bounce_session", {
      session,
      path: "/out/Night Drive (loop region).flac",
      startBeat: 16,
      endBeat: 32,
      options: { format: "flac24", normalize: { target_lufs: -14, ceiling_dbtp: -1 }, sample_rate: 44100 },
    }]]);
    const result = screen.getByRole("status", { name: "Export result" });
    expect(result.textContent).toContain("2:05.5");
    expect(result.textContent).toContain("−14.0 LUFS");
    expect(result.textContent).toContain("−1.4 dBTP");
    expect(result.textContent).toContain("+3.2 dB");
    expect(onExported).toHaveBeenCalledWith("exported Night Drive (loop region).flac");
  });

  it("says when the true-peak ceiling kept the file below the target", async () => {
    dialog.save.mockResolvedValue("/out/Night Drive.wav");
    core.invoke.mockImplementation((command: string) =>
      Promise.resolve(command === "bounce_session" ? report({ integrated_lufs: -10.6, ceiling_limited: true }) : undefined));
    renderDialog();
    fireEvent.click(screen.getByRole("button", { name: /Loud/ }));
    fireEvent.click(screen.getByRole("button", { name: "Export…" }));
    expect(await screen.findByText("The −1.0 dBTP ceiling kept the file below the −9.0 LUFS target. It reached −10.6 LUFS.")).toBeTruthy();
  });

  it("writes nothing when the save dialog is cancelled", async () => {
    dialog.save.mockResolvedValue(null);
    renderDialog();
    fireEvent.click(screen.getByRole("button", { name: "Export…" }));
    await waitFor(() => expect(dialog.save).toHaveBeenCalled());
    expect(calls("bounce_session")).toEqual([]);
    expect(screen.queryByRole("status", { name: "Export result" })).toBeNull();
  });

  it("asks for a folder and writes the stems with the same options", async () => {
    dialog.save.mockResolvedValue("/out/Night Drive.wav");
    dialog.open.mockResolvedValue("/out/stems");
    renderDialog();
    fireEvent.click(screen.getByRole("button", { name: "Also export stems" }));
    fireEvent.click(screen.getByRole("button", { name: /Broadcast/ }));
    fireEvent.click(screen.getByRole("button", { name: "Export…" }));

    expect(await screen.findByText("2 stems were written.")).toBeTruthy();
    expect(dialog.open).toHaveBeenCalledWith(expect.objectContaining({ directory: true }));
    expect(calls("export_stems_report")).toEqual([["export_stems_report", {
      session,
      dir: "/out/stems",
      options: { format: "wav24", normalize: { target_lufs: -23, ceiling_dbtp: -1 }, sample_rate: 44100 },
      choice: { tracks: true, buses: false, groups: false },
      startBeat: 0,
      endBeat: 0,
    }]]);
  });

  it("writes stems of buses and groups over the loop region at 48 kHz", async () => {
    dialog.save.mockResolvedValue("/out/Night Drive (loop region).wav");
    dialog.open.mockResolvedValue("/out/stems");
    renderDialog([8, 24]);
    fireEvent.click(screen.getByRole("button", { name: /Loop region/ }));
    fireEvent.click(screen.getByRole("button", { name: "48 kHz" }));
    fireEvent.click(screen.getByRole("button", { name: "Also export stems" }));
    fireEvent.click(screen.getByRole("button", { name: "Tracks" }));
    fireEvent.click(screen.getByRole("button", { name: "Buses" }));
    fireEvent.click(screen.getByRole("button", { name: "Groups" }));
    fireEvent.click(screen.getByRole("button", { name: "Export…" }));

    expect(await screen.findByText("2 stems were written.")).toBeTruthy();
    expect(calls("export_stems_report")).toEqual([["export_stems_report", {
      session,
      dir: "/out/stems",
      options: { format: "wav24", normalize: null, sample_rate: 48000 },
      choice: { tracks: false, buses: true, groups: true },
      startBeat: 8,
      endBeat: 24,
    }]]);
  });

  it("offers 96 kHz for WAV and FLAC, and not for MP3", () => {
    renderDialog();
    expect(screen.getByRole("button", { name: "96 kHz" }).hasAttribute("disabled")).toBe(false);
    fireEvent.click(screen.getByRole("button", { name: "MP3 320 kbit/s" }));
    expect(screen.getByRole("button", { name: "96 kHz" }).hasAttribute("disabled")).toBe(true);
  });

  it("writes nothing when the stems folder dialog is cancelled", async () => {
    dialog.save.mockResolvedValue("/out/Night Drive.wav");
    dialog.open.mockResolvedValue(null);
    renderDialog();
    fireEvent.click(screen.getByRole("button", { name: "Also export stems" }));
    fireEvent.click(screen.getByRole("button", { name: "Export…" }));
    await waitFor(() => expect(dialog.open).toHaveBeenCalled());
    expect(calls("bounce_session")).toEqual([]);
    expect(calls("export_stems_report")).toEqual([]);
  });

  it("sends a custom target and ceiling typed in the fields", async () => {
    dialog.save.mockResolvedValue("/out/Night Drive.wav");
    renderDialog();
    fireEvent.click(screen.getByRole("button", { name: "Custom" }));
    fireEvent.input(screen.getByRole("spinbutton", { name: "Target loudness in LUFS" }), { target: { value: "-16,5" } });
    fireEvent.input(screen.getByRole("spinbutton", { name: "True-peak ceiling in dBTP" }), { target: { value: "-0.5" } });
    fireEvent.click(screen.getByRole("button", { name: "Export…" }));
    await screen.findByRole("status", { name: "Export result" });
    expect((calls("bounce_session")[0]![1] as { options: unknown }).options).toEqual({ format: "wav24", normalize: { target_lufs: -16.5, ceiling_dbtp: -0.5 }, sample_rate: 44100 });
  });

  it("measures the chosen range and shows its loudness and true peak", async () => {
    renderDialog([16, 32]);
    fireEvent.click(screen.getByRole("button", { name: "Measure" }));
    expect(await screen.findByText("−18.3 LUFS")).toBeTruthy();
    expect(screen.getByText("−3.0 dBTP")).toBeTruthy();
    expect(calls("measure_session_loudness")).toEqual([["measure_session_loudness", { session }]]);

    fireEvent.click(screen.getByRole("button", { name: /Loop region/ }));
    expect(screen.queryByText("−18.3 LUFS")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Measure" }));
    await screen.findByText("−18.3 LUFS");
    expect(calls("measure_session_loudness")[1]).toEqual(["measure_session_loudness", { session, startBeat: 16, endBeat: 32 }]);
  });

  it("says why the song could not be measured", async () => {
    core.invoke.mockImplementation((command: string) => {
      if (command === "measure_session_loudness") return Promise.reject(new Error("the song has no sound in this range"));
      return Promise.resolve(undefined);
    });
    vi.spyOn(console, "error").mockImplementation(() => {});
    renderDialog();
    fireEvent.click(screen.getByRole("button", { name: "Measure" }));
    expect(await screen.findByText("Couldn't measure the song. The error says: \"the song has no sound in this range\". Try again.")).toBeTruthy();
  });

  it("opens with the settings used last time", () => {
    const first = renderDialog();
    fireEvent.click(screen.getByRole("button", { name: "FLAC 16-bit" }));
    fireEvent.click(screen.getByRole("button", { name: /Loud/ }));
    first.unmount();
    unmounts.length = 0;
    renderDialog();
    expect(pressed("FLAC 16-bit")).toBe("true");
    expect(pressed("WAV 24-bit")).toBe("false");
    expect(pressed(/Loud/)).toBe("true");
  });

  it("closes on Escape", () => {
    const { onClose } = renderDialog();
    fireEvent.keyDown(document, { key: "Escape" });
    expect(onClose).toHaveBeenCalledOnce();
  });
});
