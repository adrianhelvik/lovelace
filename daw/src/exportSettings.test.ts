import { afterEach, describe, expect, it, vi } from "vitest";

import {
  DEFAULT_EXPORT_SETTINGS,
  EXPORT_SETTINGS_KEY,
  ceilingSentence,
  exportOptions,
  exportRange,
  fileExtension,
  fileFilter,
  formatDuration,
  loadExportSettings,
  parseExportSettings,
  reportRows,
  saveExportSettings,
  stemChoice,
  stemsSentence,
  type ExportReport,
  type ExportSettings,
} from "./exportSettings";

const settings = (patch: Partial<ExportSettings> = {}): ExportSettings => ({ ...DEFAULT_EXPORT_SETTINGS, ...patch });

const report = (patch: Partial<ExportReport> = {}): ExportReport => ({
  path: "/out/Night Drive.wav",
  format: "wav24",
  sample_rate: 48000,
  channels: 2,
  duration_seconds: 185.43,
  integrated_lufs: -14.04,
  loudness_range_lu: 5,
  true_peak_dbtp: -1.2,
  gain_db: 4.3,
  ceiling_limited: false,
  ...patch,
});

function fakeStorage(initial: Record<string, string> = {}) {
  const items = new Map(Object.entries(initial));
  return {
    items,
    getItem: (key: string) => items.get(key) ?? null,
    setItem: (key: string, value: string) => void items.set(key, value),
  };
}

afterEach(() => vi.unstubAllGlobals());

describe("export options", () => {
  it("writes WAV 24-bit at the mix level by default", () => {
    expect(exportOptions(DEFAULT_EXPORT_SETTINGS)).toEqual({ format: "wav24", normalize: null, sample_rate: 44100 });
  });

  it("sends the preset target with the ceiling", () => {
    expect(exportOptions(settings({ format: "flac16", loudness: "streaming", ceilingDbtp: -2 })))
      .toEqual({ format: "flac16", normalize: { target_lufs: -14, ceiling_dbtp: -2 }, sample_rate: 44100 });
    expect(exportOptions(settings({ loudness: "loud" })).normalize?.target_lufs).toBe(-9);
    expect(exportOptions(settings({ loudness: "broadcast" })).normalize?.target_lufs).toBe(-23);
  });

  it("sends the sample rate, and at most 48 kHz for MP3", () => {
    expect(exportOptions(settings({ sampleRate: 96000 })).sample_rate).toBe(96000);
    expect(exportOptions(settings({ format: "mp3-320", sampleRate: 96000 })).sample_rate).toBe(48000);
  });

  it("asks for the stems chosen", () => {
    expect(stemChoice(settings({ stemTracks: true, stemBuses: true, stemGroups: false })))
      .toEqual({ tracks: true, buses: true, groups: false });
  });

  it("sends the custom target only when custom is chosen", () => {
    expect(exportOptions(settings({ loudness: "custom", customLufs: -11.5 })).normalize?.target_lufs).toBe(-11.5);
    expect(exportOptions(settings({ loudness: "streaming", customLufs: -11.5 })).normalize?.target_lufs).toBe(-14);
  });
});

describe("file extension", () => {
  it("is flac for the FLAC formats and wav for WAV", () => {
    expect(fileExtension("flac16")).toBe("flac");
    expect(fileExtension("flac24")).toBe("flac");
    expect(fileExtension("wav16")).toBe("wav");
    expect(fileExtension("wav32f")).toBe("wav");
    expect(fileFilter("flac24")).toEqual({ name: "FLAC Audio", extensions: ["flac"] });
    expect(fileFilter("wav24")).toEqual({ name: "WAV Audio", extensions: ["wav"] });
  });

  it("is mp3 for the MP3 formats", () => {
    expect(fileExtension("mp3-320")).toBe("mp3");
    expect(fileFilter("mp3-192")).toEqual({ name: "MP3 Audio", extensions: ["mp3"] });
  });
});

describe("export range", () => {
  it("is the loop region only for the loop scope", () => {
    expect(exportRange("loop", [8, 24])).toEqual([8, 24]);
    expect(exportRange("song", [8, 24])).toBeNull();
  });

  it("falls back to the whole song when no usable loop region is set", () => {
    expect(exportRange("loop", null)).toBeNull();
    expect(exportRange("loop", [8, 8])).toBeNull();
  });
});

describe("remembered settings", () => {
  it("round-trips through local storage", () => {
    const storage = fakeStorage();
    vi.stubGlobal("window", { localStorage: storage });
    const chosen = settings({ scope: "loop", stems: true, format: "flac24", loudness: "custom", customLufs: -16, ceilingDbtp: -0.5,
      sampleRate: 48000, stemTracks: false, stemBuses: true, stemGroups: true });
    saveExportSettings(chosen);
    expect(loadExportSettings()).toEqual(chosen);
  });

  it("gives the defaults when storage is empty or damaged", () => {
    vi.stubGlobal("window", { localStorage: fakeStorage() });
    expect(loadExportSettings()).toEqual(DEFAULT_EXPORT_SETTINGS);
    vi.stubGlobal("window", { localStorage: fakeStorage({ [EXPORT_SETTINGS_KEY]: "{not json" }) });
    expect(loadExportSettings()).toEqual(DEFAULT_EXPORT_SETTINGS);
  });

  it("gives the defaults and does not throw when storage throws", () => {
    const throwing = {
      getItem: () => { throw new Error("blocked"); },
      setItem: () => { throw new Error("blocked"); },
    };
    vi.stubGlobal("window", { localStorage: throwing });
    expect(loadExportSettings()).toEqual(DEFAULT_EXPORT_SETTINGS);
    expect(() => saveExportSettings(DEFAULT_EXPORT_SETTINGS)).not.toThrow();
  });

  it("keeps the good fields of a damaged entry and defaults the rest", () => {
    expect(parseExportSettings({ format: "mp3", loudness: "loud", customLufs: "x", ceilingDbtp: -2, stems: "yes", sampleRate: 22050, stemBuses: "x" }))
      .toEqual(settings({ loudness: "loud", ceilingDbtp: -2 }));
  });
});

describe("result text", () => {
  it("shows length, loudness, true peak and gain", () => {
    expect(reportRows(report())).toEqual([
      { label: "Length", value: "3:05.4" },
      { label: "Loudness", value: "−14.0 LUFS" },
      { label: "True peak", value: "−1.2 dBTP" },
      { label: "Gain", value: "+4.3 dB" },
    ]);
  });

  it("writes a short length with a leading zero minute", () => {
    expect(formatDuration(4.25)).toBe("0:04.3");
    expect(formatDuration(59.97)).toBe("1:00.0");
  });

  it("says when the ceiling kept the file below the target", () => {
    const target = settings({ loudness: "loud", ceilingDbtp: -1 });
    expect(ceilingSentence(report({ ceiling_limited: true, integrated_lufs: -11.26 }), target))
      .toBe("The −1.0 dBTP ceiling kept the file below the −9.0 LUFS target. It reached −11.3 LUFS.");
  });

  it("says nothing about the ceiling when the target was reached", () => {
    expect(ceilingSentence(report(), settings({ loudness: "streaming" }))).toBeNull();
  });

  it("counts the stems", () => {
    expect(stemsSentence([report(), report(), report()])).toBe("3 stems were written.");
    expect(stemsSentence([report()])).toBe("1 stem was written.");
    expect(stemsSentence([])).toBe("No stems were written. The song has no tracks.");
  });
});
