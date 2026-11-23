import { afterEach, describe, expect, it, vi } from "vitest";

const dialog = vi.hoisted(() => ({ open: vi.fn(), save: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => dialog);

import { bounceToWav, pickSampleFile, pickWavetableFile } from "./project";

afterEach(() => vi.clearAllMocks());

describe("file pickers", () => {
  it("offers every audio format the engine plays when picking a sample or an audio clip", async () => {
    dialog.open.mockResolvedValue("/takes/lead.mp3");
    expect(await pickSampleFile()).toBe("/takes/lead.mp3");
    expect(dialog.open).toHaveBeenCalledWith(expect.objectContaining({ filters: [{ name: "Audio", extensions: ["wav", "mp3", "flac", "aif", "aiff"] }] }));
  });

  it("offers only WAV when picking a wavetable", async () => {
    dialog.open.mockResolvedValue(null);
    expect(await pickWavetableFile()).toBeNull();
    expect(dialog.open).toHaveBeenCalledWith(expect.objectContaining({ filters: [{ name: "WAV Audio", extensions: ["wav"] }] }));
  });

  it("bounces to WAV only", async () => {
    dialog.save.mockResolvedValue(null);
    expect(await bounceToWav({ bpm: 120, time_signature: [4, 4], instruments: [], patterns: [], tracks: [] }, null, "Song 1")).toBeNull();
    expect(dialog.save).toHaveBeenCalledWith(expect.objectContaining({ filters: [{ name: "WAV Audio", extensions: ["wav"] }] }));
  });
});
