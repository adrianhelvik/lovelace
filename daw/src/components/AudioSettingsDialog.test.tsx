// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { createRoot } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(), isTauri: () => false }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

import { BROWSER_OUTPUTS, createAudioSettings, type AudioSettingsApi } from "../audioSettings";
import AudioSettingsDialog from "./AudioSettingsDialog";

const inputs = [{ name: "Built-in Microphone", is_default: true }, { name: "Studio Interface", is_default: false }];

function standIn(): AudioSettingsApi {
  return createRoot(() => createAudioSettings(null));
}

describe("Audio settings dialog", () => {
  afterEach(cleanup);

  it("shows the output, its rate and buffer, and the latencies", async () => {
    const audio = standIn();
    render(() => <AudioSettingsDialog audio={audio} inputDevices={inputs} inputDevice={null} onSelectInputDevice={() => {}} onClose={() => {}} />);
    const output = await screen.findByLabelText("Output") as HTMLSelectElement;
    await waitFor(() => expect(output.options.length).toBe(1 + BROWSER_OUTPUTS.length));

    expect(output.options[0]!.text).toBe("System output (Built-in Output)");
    expect(screen.getByText("13.2 ms")).toBeTruthy();
    expect(screen.getByText("5.8 ms")).toBeTruthy();
    expect(screen.getByText("Lovelace mixes at 44.1 kHz. The output converts it to 48 kHz.")).toBeTruthy();
  });

  it("opens the chosen output at once, at the chosen rate and buffer", async () => {
    const audio = standIn();
    render(() => <AudioSettingsDialog audio={audio} inputDevices={inputs} inputDevice={null} onSelectInputDevice={() => {}} onClose={() => {}} />);
    const output = await screen.findByLabelText("Output") as HTMLSelectElement;
    await waitFor(() => expect(output.options.length).toBe(3));
    fireEvent.change(output, { target: { value: "Studio Interface" } });
    await waitFor(() => expect(audio.status().device).toBe("Studio Interface"));
    const rate = screen.getByLabelText("Sample rate") as HTMLSelectElement;
    fireEvent.change(rate, { target: { value: "96000" } });
    const buffer = screen.getByLabelText("Buffer") as HTMLSelectElement;
    expect([...buffer.options].map((o) => o.text)).toContain("64 samples · 0.7 ms");
    fireEvent.change(buffer, { target: { value: "64" } });
    await waitFor(() => expect(audio.status()).toMatchObject({ sampleRate: 96_000, bufferFrames: 64 }));
  });

  it("keeps a Record offset within 200 ms either way", async () => {
    const audio = standIn();
    render(() => <AudioSettingsDialog audio={audio} inputDevices={inputs} inputDevice={null} onSelectInputDevice={() => {}} onClose={() => {}} />);
    const offset = screen.getByLabelText("Record offset in ms") as HTMLInputElement;
    fireEvent.change(offset, { target: { value: "450" } });
    await waitFor(() => expect(audio.status().settings.recordOffsetMs).toBe(200));
  });

  it("picks the input recording uses", async () => {
    const chosen = vi.fn();
    const audio = standIn();
    render(() => <AudioSettingsDialog audio={audio} inputDevices={inputs} inputDevice={null} onSelectInputDevice={chosen} onClose={() => {}} />);
    fireEvent.change(screen.getByLabelText("Input"), { target: { value: "Studio Interface" } });
    expect(chosen).toHaveBeenCalledWith("Studio Interface");
  });
});
