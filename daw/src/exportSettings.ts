// The settings of the export dialog, and how they become the options of the
// `bounce_session` and `export_stems_report` commands (export.rs).

import { formatDb, formatDbtp, formatLufs } from "./units";

export type ExportFormat = "wav16" | "wav24" | "wav32f" | "flac16" | "flac24" | "mp3-320" | "mp3-256" | "mp3-192";

export interface ExportOptions {
  format?: ExportFormat;
  normalize?: { target_lufs: number; ceiling_dbtp?: number } | null;
  /** The rate the engine renders the export at. */
  sample_rate?: number;
}

/** Which stems to write. */
export interface StemChoice {
  tracks: boolean;
  buses: boolean;
  groups: boolean;
}

export type ExportRate = 44100 | 48000 | 96000;

export const EXPORT_RATES: { value: ExportRate; label: string }[] = [
  { value: 44100, label: "44.1 kHz" },
  { value: 48000, label: "48 kHz" },
  { value: 96000, label: "96 kHz" },
];

/** The highest rate a format holds. MP3 stops at 48 kHz. */
export function maxRate(format: ExportFormat): ExportRate {
  return format.startsWith("mp3") ? 48000 : 96000;
}

/** What one export wrote. Loudness and peak describe the file after the gain.
 *  Null loudness or peak means silence. */
export interface ExportReport {
  path: string;
  format: ExportFormat;
  sample_rate: number;
  channels: number;
  duration_seconds: number;
  integrated_lufs: number | null;
  loudness_range_lu: number;
  true_peak_dbtp: number | null;
  gain_db: number;
  ceiling_limited: boolean;
}

export interface LoudnessReport {
  integrated_lufs: number | null;
  loudness_range_lu: number;
  true_peak_dbtp: number | null;
  sample_peak_dbfs: number | null;
  max_momentary_lufs: number | null;
  max_short_term_lufs: number | null;
  duration_seconds: number;
}

export const EXPORT_FORMATS: { value: ExportFormat; label: string }[] = [
  { value: "wav16", label: "WAV 16-bit" },
  { value: "wav24", label: "WAV 24-bit" },
  { value: "wav32f", label: "WAV 32-bit float" },
  { value: "flac16", label: "FLAC 16-bit" },
  { value: "flac24", label: "FLAC 24-bit" },
  { value: "mp3-320", label: "MP3 320 kbit/s" },
  { value: "mp3-256", label: "MP3 256 kbit/s" },
  { value: "mp3-192", label: "MP3 192 kbit/s" },
];

export type LoudnessPreset = "streaming" | "loud" | "broadcast";
export type LoudnessChoice = "off" | LoudnessPreset | "custom";

export const LOUDNESS_PRESETS: { value: LoudnessPreset; label: string; lufs: number }[] = [
  { value: "streaming", label: "Streaming", lufs: -14 },
  { value: "loud", label: "Loud", lufs: -9 },
  { value: "broadcast", label: "Broadcast", lufs: -23 },
];

export interface ExportSettings {
  /** The whole song, or only the loop region. */
  scope: "song" | "loop";
  /** Also write stems to a folder. */
  stems: boolean;
  /** One stem per track. */
  stemTracks: boolean;
  /** One stem per bus. */
  stemBuses: boolean;
  /** One stem per group: the sum of its tracks. */
  stemGroups: boolean;
  format: ExportFormat;
  sampleRate: ExportRate;
  loudness: LoudnessChoice;
  /** The target when `loudness` is "custom". */
  customLufs: number;
  ceilingDbtp: number;
}

export const DEFAULT_EXPORT_SETTINGS: ExportSettings = {
  scope: "song",
  stems: false,
  stemTracks: true,
  stemBuses: false,
  stemGroups: false,
  format: "wav24",
  sampleRate: 44100,
  loudness: "off",
  customLufs: -14,
  ceilingDbtp: -1,
};

/** The loudness target in LUFS, or null when loudness is off. */
export function targetLufs(settings: ExportSettings): number | null {
  if (settings.loudness === "off") return null;
  if (settings.loudness === "custom") return settings.customLufs;
  return LOUDNESS_PRESETS.find((preset) => preset.value === settings.loudness)!.lufs;
}

export function exportOptions(settings: ExportSettings): ExportOptions {
  const target = targetLufs(settings);
  return {
    format: settings.format,
    normalize: target == null ? null : { target_lufs: target, ceiling_dbtp: settings.ceilingDbtp },
    sample_rate: Math.min(settings.sampleRate, maxRate(settings.format)),
  };
}

export function stemChoice(settings: ExportSettings): StemChoice {
  return { tracks: settings.stemTracks, buses: settings.stemBuses, groups: settings.stemGroups };
}

/** The file extension of a format, without the dot. */
export function fileExtension(format: ExportFormat): "wav" | "flac" | "mp3" {
  if (format.startsWith("flac")) return "flac";
  if (format.startsWith("mp3")) return "mp3";
  return "wav";
}

/** The save dialog's file type for a format. */
export function fileFilter(format: ExportFormat): { name: string; extensions: string[] } {
  const ext = fileExtension(format);
  const name = { flac: "FLAC Audio", mp3: "MP3 Audio", wav: "WAV Audio" }[ext];
  return { name, extensions: [ext] };
}

/** The beats to export: the loop region for "loop", or `null` for the whole
 *  song. A loop scope without a usable loop region means the whole song. */
export function exportRange(
  scope: ExportSettings["scope"],
  loopRegion: readonly [number, number] | null,
): [number, number] | null {
  if (scope !== "loop" || !loopRegion || !(loopRegion[1] > loopRegion[0])) return null;
  return [loopRegion[0], loopRegion[1]];
}

export const EXPORT_SETTINGS_KEY = "lovelace.exportSettings";

const FORMAT_VALUES = new Set<string>(EXPORT_FORMATS.map((format) => format.value));
const LOUDNESS_VALUES = new Set<string>(["off", "custom", ...LOUDNESS_PRESETS.map((preset) => preset.value)]);

/** Reads `value` as settings. A field that is missing or of the wrong kind
 *  takes its default, so an older or damaged entry still opens the dialog. */
export function parseExportSettings(value: unknown): ExportSettings {
  const saved = (value && typeof value === "object" ? value : {}) as Record<string, unknown>;
  const finite = (field: unknown, fallback: number) =>
    typeof field === "number" && Number.isFinite(field) ? field : fallback;
  const flag = (field: unknown, fallback: boolean) => typeof field === "boolean" ? field : fallback;
  return {
    scope: saved.scope === "loop" ? "loop" : "song",
    stems: saved.stems === true,
    stemTracks: flag(saved.stemTracks, DEFAULT_EXPORT_SETTINGS.stemTracks),
    stemBuses: flag(saved.stemBuses, DEFAULT_EXPORT_SETTINGS.stemBuses),
    stemGroups: flag(saved.stemGroups, DEFAULT_EXPORT_SETTINGS.stemGroups),
    sampleRate: EXPORT_RATES.some((rate) => rate.value === saved.sampleRate)
      ? saved.sampleRate as ExportRate
      : DEFAULT_EXPORT_SETTINGS.sampleRate,
    format: typeof saved.format === "string" && FORMAT_VALUES.has(saved.format)
      ? saved.format as ExportFormat
      : DEFAULT_EXPORT_SETTINGS.format,
    loudness: typeof saved.loudness === "string" && LOUDNESS_VALUES.has(saved.loudness)
      ? saved.loudness as LoudnessChoice
      : DEFAULT_EXPORT_SETTINGS.loudness,
    customLufs: finite(saved.customLufs, DEFAULT_EXPORT_SETTINGS.customLufs),
    ceilingDbtp: finite(saved.ceilingDbtp, DEFAULT_EXPORT_SETTINGS.ceilingDbtp),
  };
}

/** The last used settings, or the defaults when storage is empty, damaged or
 *  not available. */
export function loadExportSettings(): ExportSettings {
  try {
    const raw = window.localStorage.getItem(EXPORT_SETTINGS_KEY);
    return parseExportSettings(raw ? JSON.parse(raw) : null);
  } catch {
    return { ...DEFAULT_EXPORT_SETTINGS };
  }
}

/** Remembers the settings. Storage that refuses the write keeps the old ones. */
export function saveExportSettings(settings: ExportSettings): void {
  try {
    window.localStorage.setItem(EXPORT_SETTINGS_KEY, JSON.stringify(settings));
  } catch {
    // The dialog works the same without remembered settings.
  }
}

/** A length in seconds as minutes and seconds: "3:05.4". */
export function formatDuration(seconds: number): string {
  const tenths = Math.max(0, Math.round(seconds * 10));
  const minutes = Math.floor(tenths / 600);
  const rest = (tenths % 600) / 10;
  return `${minutes}:${rest.toFixed(1).padStart(4, "0")}`;
}

/** The rows the dialog shows for a written file. */
export function reportRows(report: ExportReport): { label: string; value: string }[] {
  return [
    { label: "Length", value: formatDuration(report.duration_seconds) },
    { label: "Loudness", value: formatLufs(report.integrated_lufs) },
    { label: "True peak", value: formatDbtp(report.true_peak_dbtp) },
    { label: "Gain", value: formatDb(Math.abs(report.gain_db) < 0.05 ? 0 : report.gain_db) },
  ];
}

/** A sentence when the true-peak ceiling held the file below its loudness
 *  target, or null when the target was reached or there was none. */
export function ceilingSentence(report: ExportReport, settings: ExportSettings): string | null {
  const target = targetLufs(settings);
  if (!report.ceiling_limited || target == null) return null;
  return `The ${formatDbtp(settings.ceilingDbtp)} ceiling kept the file below the ${formatLufs(target)} target. `
    + `It reached ${formatLufs(report.integrated_lufs)}.`;
}

/** How many stems were written, as a sentence. */
export function stemsSentence(reports: readonly ExportReport[]): string {
  const count = reports.length;
  if (count === 0) return "No stems were written. The song has no tracks.";
  return `${count} stem${count === 1 ? " was" : "s were"} written.`;
}
