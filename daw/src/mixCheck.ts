// The Mix Check panel's logic: the report types and what the panel shows.
//
// The types mirror the serde output of the engine's `analysis::Report`
// (src/analysis/*.rs). Field names are snake_case, and a missing value is
// `null`. Only the fields the panel reads are typed. The functions here are
// pure, so `components/MixCheckPanel.tsx` only lays them out.

import { failureReason } from "./failureReason";
import { single } from "./lists";
import { formatDecimal, formatDbtp, formatHz, formatLufs, formatMs } from "./units";

// --- Report types ------------------------------------------------------------

export type FindingLevel = "problem" | "check" | "note";

export interface Finding {
  /** Stable id, such as `true-peak-ceiling`. One id can appear more than once. */
  id: string;
  level: FindingLevel;
  /** The values the check used. Each key carries its unit, such as `_lufs`. */
  measured: Record<string, number>;
  finding: string;
  advice: string;
  sources: string[];
  cannot_judge: string;
  /** The stems the finding is about, with their track ids. Empty for a
   *  finding about the whole mix. Absent in a report written before the
   *  field existed. */
  stems?: FindingStem[];
}

export interface FindingStem {
  name: string;
  track_id?: number | string | null;
}

export interface LevelReport {
  integrated_lufs: number | null;
  max_short_term_lufs: number | null;
  max_momentary_lufs: number | null;
  loudness_range_lu: number;
  true_peak_dbtp: number | null;
  sample_peak_dbfs: number | null;
  peak_to_loudness_ratio_db: number | null;
  rms_dbfs: number | null;
  crest_factor_db: number | null;
  clipped_samples: number;
  clip_runs: number;
  inter_sample_overs: number;
  headroom_db: number | null;
}

export interface RangeLevel {
  name: string;
  low_hz: number;
  high_hz: number;
  level_dbfs: number | null;
  relative_db: number | null;
}

export interface Resonance {
  frequency_hz: number;
  height_db: number;
  note: string;
  cents: number;
}

export interface RangeDeviation {
  name: string;
  deviation_db: number | null;
  /** True when the range has bands inside the target's span, so it is judged. */
  judged?: boolean;
  /** Always false for a range that is not judged. */
  outside_tolerance: boolean;
}

export interface ToneReport {
  ranges: RangeLevel[];
  tilt_db_per_octave: number | null;
  spectral_centroid_hz: number | null;
  target: {
    tilt_target_db_per_octave: number;
    tilt_tolerance_db_per_octave: number;
    range_tolerance_db: number;
    tilt_deviation_db_per_octave: number | null;
    /** The band centres the target is fitted over and judged in. */
    span_low_hz?: number;
    span_high_hz?: number;
    tilt_in_span_db_per_octave?: number | null;
    ranges: RangeDeviation[];
    note: string;
  };
  resonance_threshold_db: number;
  resonances: Resonance[];
}

export interface StereoReport {
  correlation: number | null;
  correlation_min: number | null;
  side_to_mid_db: number | null;
  balance_db: number | null;
  mono: { mono_loss_db: number | null };
  low_end: { crossover_hz: number; side_to_mid_db: number | null; correlation: number | null };
}

export interface WindowStat {
  index: number;
  start_s: number;
  end_s: number;
  loudness_lufs: number | null;
}

export interface SectionStat {
  name: string;
  start_s: number;
  end_s: number;
  integrated_lufs: number | null;
}

export interface OverTimeReport {
  /** `bars` or `windows`. */
  grid: string;
  window_s: number | null;
  windows: WindowStat[];
  sections: SectionStat[];
}

export interface GainReductionSummary {
  name: string;
  stage: "master" | "bus" | "track";
  processor: "compressor" | "limiter" | "multiband" | "clipper";
  /** The track the processor sits on, for a track stage. */
  track_id?: number | string | null;
  /** The largest reduction at any sample. */
  max_db: number;
  /** The mean reduction over the whole song. */
  mean_db: number;
  p95_db: number;
  median_active_db: number | null;
  active_pct: number;
}

export interface StemSummary {
  name: string;
  /** The DAW track the stem was rendered from. The engine writes a number. */
  track_id?: number | string | null;
  integrated_lufs: number | null;
  relative_to_mix_lu: number | null;
  ranges: RangeLevel[];
  crest_factor_db: number | null;
  true_peak_dbtp: number | null;
  sample_peak_dbfs: number | null;
}

export interface MaskingCandidate {
  range: string;
  stem_a: string;
  stem_b: string;
  overlap_pct: number;
  median_level_difference_db: number;
}

export interface StemReport {
  stems: StemSummary[];
  masking: MaskingCandidate[];
}

export interface ReferenceComparison {
  reference_integrated_lufs: number | null;
  match_gain_db: number | null;
  ranges: { name: string; difference_db: number | null }[];
}

export interface Report {
  schema_version: number;
  input: { sample_rate_hz: number; channels: number; frames: number; duration_s: number };
  profile: { id: string; name: string };
  /** Problems first, then checks, then notes. */
  findings: Finding[];
  level: LevelReport;
  tone: ToneReport;
  /** `null` for a mono song. */
  stereo: StereoReport | null;
  over_time: OverTimeReport;
  gain_reduction: GainReductionSummary[];
  /** `null` when no stems were rendered. */
  stems: StemReport | null;
  /** `null` when no reference was given. */
  reference: ReferenceComparison | null;
}

export interface Profile {
  id: string;
  name: string;
  description: string;
  loudness: { target_lufs: number | null; min_lufs: number | null; max_lufs: number | null };
  true_peak: { ceiling_dbtp: number };
  crest_factor: { min_db: number | null; max_db: number | null };
}

export const DEFAULT_PROFILE_ID = "streaming";

// --- Formatting ----------------------------------------------------------------

const MINUS = "−";

/** One fixed decimal with a real minus sign. With `plus`, a positive value
 *  gets a "+". */
function fixed(value: number, plus = false): string {
  const text = value.toFixed(1);
  if (text === "-0.0" || text === "0.0") return "0.0";
  if (text.startsWith("-")) return `${MINUS}${text.slice(1)}`;
  return plus ? `+${text}` : text;
}

/** Decibels with one decimal: "−9.1 dB", or "+2.0 dB" with `plus`. */
export const formatDbValue = (db: number, plus = false) => `${fixed(db, plus)} dB`;

/** A correlation from −1 to +1 with two decimals: "+0.62". */
export function formatCorrelation(value: number): string {
  const text = value.toFixed(2);
  if (text === "-0.00" || text === "0.00") return "0.00";
  return text.startsWith("-") ? `${MINUS}${text.slice(1)}` : `+${text}`;
}

const or = (value: number | null | undefined, format: (v: number) => string) =>
  value == null || !Number.isFinite(value) ? "–" : format(value);

// --- Headline numbers ------------------------------------------------------------

export type HeadlineState = "problem" | "check" | "fine";

export interface Headline {
  key: "loudness" | "true-peak" | "loudness-range" | "crest-factor";
  label: string;
  value: string;
  /** What the profile asks for, such as "target −14.0 LUFS". Null when the
   *  profile asks for nothing. */
  target: string | null;
  state: HeadlineState;
}

/** The finding ids that concern each headline number. */
const HEADLINE_FINDINGS: Record<Headline["key"], readonly string[]> = {
  loudness: ["loudness-target"],
  "true-peak": ["true-peak-ceiling", "inter-sample-overs", "clipping", "mix-headroom"],
  "loudness-range": ["loudness-range"],
  "crest-factor": ["crest-factor"],
};

/** The worst level among `findings` with one of `ids`. A note counts as fine. */
export function worstState(findings: readonly Finding[], ids: readonly string[]): HeadlineState {
  const levels = findings.filter((f) => ids.includes(f.id)).map((f) => f.level);
  if (levels.includes("problem")) return "problem";
  if (levels.includes("check")) return "check";
  return "fine";
}

function loudnessTarget(profile: Profile | undefined): string | null {
  const loudness = profile?.loudness;
  if (!loudness) return null;
  if (loudness.target_lufs != null) return `target ${formatLufs(loudness.target_lufs)}`;
  if (loudness.min_lufs != null && loudness.max_lufs != null) return `${formatLufs(loudness.min_lufs)} to ${formatLufs(loudness.max_lufs)}`;
  if (loudness.min_lufs != null) return `at least ${formatLufs(loudness.min_lufs)}`;
  if (loudness.max_lufs != null) return `at most ${formatLufs(loudness.max_lufs)}`;
  return null;
}

function crestTarget(profile: Profile | undefined): string | null {
  const crest = profile?.crest_factor;
  if (!crest) return null;
  if (crest.min_db != null && crest.max_db != null) return `${formatDecimal(crest.min_db, 1)} to ${formatDecimal(crest.max_db, 1)} dB`;
  if (crest.min_db != null) return `at least ${formatDbValue(crest.min_db)}`;
  if (crest.max_db != null) return `at most ${formatDbValue(crest.max_db)}`;
  return null;
}

/** The four numbers at the top of the panel. `profile` is the profile the
 *  report was checked against. Without it the targets are left out. */
export function headlines(report: Report, profile: Profile | undefined): Headline[] {
  const { level, findings } = report;
  const state = (key: Headline["key"]) => worstState(findings, HEADLINE_FINDINGS[key]);
  return [
    { key: "loudness", label: "Loudness", value: formatLufs(level.integrated_lufs), target: loudnessTarget(profile), state: state("loudness") },
    {
      key: "true-peak",
      label: "True peak",
      value: formatDbtp(level.true_peak_dbtp),
      target: profile ? `ceiling ${formatDbtp(profile.true_peak.ceiling_dbtp)}` : null,
      state: state("true-peak"),
    },
    { key: "loudness-range", label: "Loudness range", value: `${fixed(level.loudness_range_lu)} LU`, target: null, state: state("loudness-range") },
    { key: "crest-factor", label: "Crest factor", value: or(level.crest_factor_db, (v) => formatDbValue(v)), target: crestTarget(profile), state: state("crest-factor") },
  ];
}

// --- Findings ------------------------------------------------------------------

export interface FindingGroups {
  problems: Finding[];
  checks: Finding[];
  notes: Finding[];
}

export function groupFindings(findings: readonly Finding[]): FindingGroups {
  return {
    problems: findings.filter((f) => f.level === "problem"),
    checks: findings.filter((f) => f.level === "check"),
    notes: findings.filter((f) => f.level === "note"),
  };
}

/** Unit tokens a measured key can carry, and how each value is written. A
 *  key can carry its unit before a statistic, as in `depth_db_median`. */
const UNIT_TOKENS: Record<string, (value: number, signed: boolean) => string> = {
  lufs: (v) => formatLufs(v),
  dbtp: (v) => formatDbtp(v),
  dbfs: (v) => `${fixed(v)} dBFS`,
  db: (v, signed) => formatDbValue(v, signed),
  lu: (v, signed) => `${fixed(v, signed)} LU`,
  hz: (v) => formatHz(v),
  ms: (v) => formatMs(v),
  pct: (v) => `${formatDecimal(v, 1)}%`,
  count: (v) => String(Math.round(v)),
};

const WORDS: Record<string, string> = {
  p25: "25th percentile",
  p75: "75th percentile",
  p95: "95th percentile",
  min: "lowest",
  max: "highest",
};

export interface MeasuredRow {
  key: string;
  label: string;
  value: string;
}

/** One measured value as a label and a value with its unit, read from the
 *  key. `true_peak_dbtp: -0.4` reads "True peak", "−0.4 dBTP". */
export function measuredRow(key: string, value: number): MeasuredRow {
  const tokens = key.split("_");
  // A difference or a deviation is written with its sign.
  const signed = tokens.some((t) => t === "difference" || t === "deviation");
  let format: (v: number) => string = (v) => (Number.isInteger(v) ? String(v) : formatDecimal(v, 2).replace("-", MINUS));
  let words = tokens;
  const perOctave = tokens.findIndex((t, i) => t === "db" && tokens[i + 1] === "per" && tokens[i + 2] === "octave");
  if (perOctave >= 0) {
    format = (v) => `${fixed(v, signed)} dB per octave`;
    words = tokens.filter((_, i) => i < perOctave || i > perOctave + 2);
  } else {
    for (const [i, token] of [...tokens.entries()].reverse()) {
      const unit = UNIT_TOKENS[token];
      if (unit) {
        format = (v) => unit(v, signed);
        words = tokens.filter((_, j) => j !== i);
        break;
      }
    }
  }
  const text = words.map((w) => WORDS[w] ?? w).join(" ");
  const label = text.charAt(0).toUpperCase() + text.slice(1);
  return { key, label, value: format(value) };
}

export function measuredRows(measured: Record<string, number>): MeasuredRow[] {
  return Object.entries(measured).map(([key, value]) => measuredRow(key, value));
}

export interface TrackRef {
  id: number;
  name: string;
  is_group?: boolean;
}

/** The track a stem was rendered from: by its track id, or else by the
 *  track's display name. Null when no track matches. */
export function trackForStem(stem: Pick<StemSummary, "name" | "track_id">, tracks: readonly TrackRef[]): number | null {
  if (stem.track_id != null) {
    const byId = tracks.find((t) => String(t.id) === String(stem.track_id));
    if (byId) return byId.id;
  }
  const playable = tracks.filter((t) => !t.is_group);
  const exact = single(playable.filter((t) => t.name === stem.name));
  if (exact) return exact.id;
  const loose = single(playable.filter((t) => t.name.trim().toLowerCase() === stem.name.trim().toLowerCase()));
  return loose ? loose.id : null;
}

export interface FindingTrack {
  name: string;
  trackId: number;
}

/** The tracks a finding concerns, for its "Show track" buttons: the stems
 *  the report lists for it, matched to the song's tracks. */
export function findingTracks(finding: Finding, tracks: readonly TrackRef[]): FindingTrack[] {
  return (finding.stems ?? []).flatMap((stem) => {
    const trackId = trackForStem(stem, tracks);
    return trackId == null ? [] : [{ name: stem.name, trackId }];
  });
}

// --- Status -----------------------------------------------------------------------

/** What the panel knows about the last check. */
export type CheckState =
  | { kind: "idle" }
  | { kind: "running" }
  /** `reference` is true when the reference file could not be read.
   *  `reason` says why and what to do, from the backend's error. */
  | { kind: "failed"; reference: boolean; reason?: string }
  | { kind: "done"; checkedAt: number };

export interface StatusInput {
  state: CheckState;
  now: number;
  /** True when the song differs from the one checked. */
  songChanged: boolean;
  /** True when the profile or the reference differs from the ones checked. */
  settingsChanged: boolean;
}

/** The one status line under the header. */
export function statusLine(input: StatusInput): string {
  const { state } = input;
  if (state.kind === "idle") return "Not checked yet. A check renders the whole song, which takes a few seconds.";
  if (state.kind === "running") return "Checking…";
  if (state.kind === "failed") return `${state.reference ? "Couldn't read the reference file." : "Couldn't check the song."}${state.reason ?? ""}`;
  if (input.songChanged) return "The song changed since this check.";
  if (input.settingsChanged) return "The profile or the reference changed since this check.";
  const minutes = Math.floor((input.now - state.checkedAt) / 60_000);
  if (minutes < 1) return "Checked just now.";
  if (minutes < 60) return `Checked ${minutes} min ago.`;
  return "Checked over an hour ago.";
}

/** The failed check's state, from the backend's error. */
export function failedCheck(error: unknown): CheckState {
  const text = error instanceof Error ? error.message : String(error);
  const reference = text.startsWith("Could not read the reference");
  return { kind: "failed", reference, reason: reference ? undefined : failureReason(error) };
}

/** A fixed text form of a session, to tell whether the song changed since a
 *  check. */
export const sessionKey = (session: unknown): string => JSON.stringify(session);

// --- Tone ---------------------------------------------------------------------------

export interface ToneRow {
  name: string;
  /** dB from the profile's line. Positive means more energy than the line. */
  fromLine: number | null;
  outsideTolerance: boolean;
  /** False for a range the profile's target gives no verdict on, such as
   *  the sub and the air for a target that covers 100 Hz to 4 kHz. */
  judged: boolean;
  /** dB from the reference after the loudness match. Null without one. */
  fromReference: number | null;
}

export function toneRows(report: Report): ToneRow[] {
  const target = new Map(report.tone.target.ranges.map((r) => [r.name, r]));
  const reference = new Map((report.reference?.ranges ?? []).map((r) => [r.name, r.difference_db]));
  return report.tone.ranges.map((range) => ({
    name: range.name,
    fromLine: target.get(range.name)?.deviation_db ?? null,
    outsideTolerance: target.get(range.name)?.outside_tolerance ?? false,
    judged: target.get(range.name)?.judged ?? true,
    fromReference: reference.get(range.name) ?? null,
  }));
}

/** How far a bar reaches each way from the centre line, in dB. */
export const TONE_SCALE_DB = 12;

/** A bar from the centre: `left` and `width` as fractions of the row. */
export function toneBar(db: number): { left: number; width: number } {
  const clamped = Math.max(-TONE_SCALE_DB, Math.min(TONE_SCALE_DB, db));
  const half = Math.abs(clamped) / TONE_SCALE_DB / 2;
  return clamped >= 0 ? { left: 0.5, width: half } : { left: 0.5 - half, width: half };
}

/** "86 Hz, +12.4 dB". */
export const resonanceLabel = (r: Resonance) => `${formatDecimal(r.frequency_hz, 0)} Hz, ${formatDbValue(r.height_db, true)}`;

// --- Stereo ---------------------------------------------------------------------------

export interface LabelledValue {
  label: string;
  value: string;
  /** What the value means, for a tooltip. */
  hint: string;
}

export function stereoRows(stereo: StereoReport): LabelledValue[] {
  return [
    {
      label: "Correlation",
      value: or(stereo.correlation, formatCorrelation),
      hint: "+1 is mono, 0 is two unrelated channels, below 0 cancels in mono.",
    },
    {
      label: "Width",
      value: or(stereo.side_to_mid_db, (v) => formatDbValue(v)),
      hint: "The side signal against the mid signal. Lower is narrower.",
    },
    {
      label: `Low end width, below ${formatDecimal(stereo.low_end.crossover_hz, 0)} Hz`,
      value: or(stereo.low_end.side_to_mid_db, (v) => formatDbValue(v)),
      hint: "The side signal against the mid signal in the low end. Lower is narrower.",
    },
  ];
}

// --- Tracks ---------------------------------------------------------------------------

export interface StemRow {
  name: string;
  trackId: number | null;
  loudness: string;
  /** The stem's true peak, taken before the master chain. */
  truePeak: string;
  /** The named range where the stem has the most level. */
  strongest: string | null;
}

export function strongestRange(stem: StemSummary): string | null {
  let best: RangeLevel | null = null;
  for (const range of stem.ranges) {
    if (range.level_dbfs == null) continue;
    if (!best || range.level_dbfs > (best.level_dbfs ?? -Infinity)) best = range;
  }
  return best?.name ?? null;
}

export function stemRows(stems: StemReport, tracks: readonly TrackRef[]): StemRow[] {
  return stems.stems.map((stem) => ({
    name: stem.name,
    trackId: trackForStem(stem, tracks),
    loudness: formatLufs(stem.integrated_lufs),
    truePeak: formatDbtp(stem.true_peak_dbtp),
    strongest: strongestRange(stem),
  }));
}

/** "Kick and Bass in the bass, 62% of the time, +1.5 dB apart". */
export function maskingLabel(m: MaskingCandidate): string {
  return `${m.stem_a} and ${m.stem_b} in the ${m.range}, ${formatDecimal(m.overlap_pct, 0)}% of the time, ${formatDbValue(m.median_level_difference_db, true)} apart`;
}

// --- Over time --------------------------------------------------------------------------

export interface ChartBar {
  x: number;
  width: number;
  y: number;
  height: number;
  /** For a tooltip: "Bar 3: −12.4 LUFS". */
  label: string;
}

export interface ChartSection {
  x: number;
  name: string;
}

export interface LoudnessChart {
  width: number;
  height: number;
  bars: ChartBar[];
  sections: ChartSection[];
  /** The LUFS values at the bottom and the top of the chart. */
  bottomLufs: number;
  topLufs: number;
  /** The profile's target as a height, or null when it is off the chart or
   *  the profile has none. */
  targetY: number | null;
}

/** How far under the loudest stretch the loudness chart reaches, in LU. */
export const CHART_RANGE_LU = 20;

/** Short-term loudness per bar or window as bars in a `width` by `height`
 *  box, with section starts. Null when no stretch has a reading. */
export function loudnessChart(report: Report, targetLufs: number | null, width: number, height: number): LoudnessChart | null {
  const windows = report.over_time.windows.filter((w) => w.loudness_lufs != null && Number.isFinite(w.loudness_lufs));
  if (windows.length === 0) return null;
  const end = Math.max(report.input.duration_s, ...report.over_time.windows.map((w) => w.end_s));
  if (!(end > 0)) return null;
  const values = windows.map((w) => w.loudness_lufs!);
  const loudest = Math.max(...values);
  const topLufs = Math.ceil(loudest + 1);
  // The scale covers the stretches within CHART_RANGE_LU of the loudest
  // one, so that a few dB between two bars can be seen. A fading tail far
  // below that sits at the bottom of the chart.
  const inRange = values.filter((v) => v >= loudest - CHART_RANGE_LU);
  const bottomLufs = Math.floor(Math.min(...inRange) - 3);
  const span = Math.max(1, topLufs - bottomLufs);
  const yOf = (lufs: number) => height - ((Math.max(bottomLufs, Math.min(topLufs, lufs)) - bottomLufs) / span) * height;
  const xOf = (s: number) => (Math.max(0, Math.min(end, s)) / end) * width;
  const unit = report.over_time.grid === "bars" ? "Bar" : "From";
  const bars = windows.map((w) => {
    const x = xOf(w.start_s);
    const y = yOf(w.loudness_lufs!);
    const place = unit === "Bar" ? `Bar ${w.index + 1}` : `From ${formatDecimal(w.start_s, 1)} s`;
    return { x, width: Math.max(0.5, xOf(w.end_s) - x - 0.5), y, height: height - y, label: `${place}: ${formatLufs(w.loudness_lufs)}` };
  });
  const sections = report.over_time.sections.map((s) => ({ x: xOf(s.start_s), name: s.name }));
  const targetY = targetLufs != null && targetLufs >= bottomLufs && targetLufs <= topLufs ? yOf(targetLufs) : null;
  return { width, height, bars, sections, bottomLufs, topLufs, targetY };
}

// --- Gain reduction ------------------------------------------------------------------------

const STAGES: Record<GainReductionSummary["stage"], string> = { master: "master", bus: "a bus", track: "a track" };
const PROCESSORS: Record<GainReductionSummary["processor"], string> = {
  compressor: "compressor",
  limiter: "limiter",
  multiband: "multiband compressor",
  clipper: "clipper",
};

export function gainReductionRow(gr: GainReductionSummary): LabelledValue {
  return {
    label: gr.name,
    value: `up to ${formatDbValue(gr.max_db)}, 95% of the time ${formatDbValue(gr.p95_db)} or less`,
    hint: `A ${PROCESSORS[gr.processor]} on ${STAGES[gr.stage]}. It reduces the level by ${formatDbValue(gr.mean_db)} on average, and by more than 0.5 dB ${formatDecimal(gr.active_pct, 0)}% of the time.`,
  };
}

/** The report as an agent reads it. */
export const reportJson = (report: Report) => JSON.stringify(report, null, 2);
