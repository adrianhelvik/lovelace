import { invoke } from "@tauri-apps/api/core";
import { save } from "@tauri-apps/plugin-dialog";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { bounceToWav, exportMidi, saveProjectAs, suggestedFileName } from "./project";
import type { ProjectDocument, Session } from "./types";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ save: vi.fn(), open: vi.fn() }));

const session = { bpm: 120, time_signature: [4, 4], tracks: [] } as Session;

beforeEach(() => {
  vi.mocked(save).mockReset().mockResolvedValue(null);
  vi.mocked(invoke).mockReset().mockImplementation((name) => Promise.resolve(name === "project_extension" ? "lvld" : undefined));
});

const suggested = () => vi.mocked(save).mock.calls[0]![0]!.defaultPath;

describe("save and export dialogs suggest the project's name", () => {
  it("Save As suggests the project title", async () => {
    await saveProjectAs({} as ProjectDocument, "Night Drive");
    expect(suggested()).toBe("Night Drive.lvld");
  });

  it("Export audio suggests the project title", async () => {
    await bounceToWav(session, null, "Night Drive");
    expect(suggested()).toBe("Night Drive.wav");
  });

  it("Export audio of the loop region says so in the name", async () => {
    await bounceToWav(session, [0, 8], "Night Drive");
    expect(suggested()).toBe("Night Drive (loop region).wav");
  });

  it("Export MIDI suggests the project title", async () => {
    await exportMidi(session, "Night Drive");
    expect(suggested()).toBe("Night Drive.mid");
  });
});

describe("suggestedFileName", () => {
  it("drops the extension of a saved file's name", () => {
    expect(suggestedFileName("Night Drive.lvld", "wav")).toBe("Night Drive.wav");
  });

  it("replaces characters a file name cannot hold", () => {
    expect(suggestedFileName("A/B: live", "wav")).toBe("A-B- live.wav");
  });

  it("falls back to Untitled for an empty name", () => {
    expect(suggestedFileName("  ", "lvld")).toBe("Untitled.lvld");
  });
});
