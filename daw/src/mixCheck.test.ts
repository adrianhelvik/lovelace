import { describe, expect, it } from "vitest";

import {
  failedCheck,
  findingTracks,
  gainReductionRow,
  groupFindings,
  headlines,
  loudnessChart,
  maskingLabel,
  measuredRow,
  resonanceLabel,
  sessionKey,
  statusLine,
  stemRows,
  stereoRows,
  strongestRange,
  toneBar,
  toneRows,
  trackForStem,
  type Finding,
  type StemSummary,
} from "./mixCheck";
import { mixCheckProfiles, mixCheckReport } from "./testing/mixCheckReport";

const streaming = mixCheckProfiles[0];
const tracks = [
  { id: 1, name: "Kick" },
  { id: 2, name: "Bass" },
  { id: 3, name: "Bass 2" },
];
const stem = (name: string, track_id: StemSummary["track_id"] = null): StemSummary => ({
  name, track_id, integrated_lufs: -20, relative_to_mix_lu: -5, ranges: [], crest_factor_db: 10, true_peak_dbtp: -8, sample_peak_dbfs: -8.3,
});
const sentence = (text: string): Finding => ({
  id: "x", level: "note", measured: {}, finding: text, advice: "", sources: [], cannot_judge: "",
});

describe("headlines", () => {
  it("shows the four numbers against the profile's targets", () => {
    const rows = headlines(mixCheckReport(), streaming);
    expect(rows.map((h) => [h.label, h.value, h.target])).toEqual([
      ["Loudness", "−9.6 LUFS", "target −14.0 LUFS"],
      ["True peak", "−0.4 dBTP", "ceiling −1.0 dBTP"],
      ["Loudness range", "4.2 LU", null],
      ["Crest factor", "10.4 dB", "8 to 15 dB"],
    ]);
  });

  it("colours each number by the worst finding that concerns it", () => {
    const report = mixCheckReport();
    report.findings.push({ ...report.findings[1]!, id: "inter-sample-overs", level: "problem" });
    const states = Object.fromEntries(headlines(report, streaming).map((h) => [h.key, h.state]));
    expect(states).toEqual({ loudness: "fine", "true-peak": "problem", "loudness-range": "fine", "crest-factor": "fine" });
  });

  it("reads a check on the loudness as check", () => {
    const report = mixCheckReport();
    report.findings = report.findings.map((f) => (f.id === "loudness-target" ? { ...f, level: "check" as const } : f));
    expect(headlines(report, streaming)[0]?.state).toBe("check");
  });

  it("writes a profile without a loudness target as its lowest loudness", () => {
    expect(headlines(mixCheckReport(), mixCheckProfiles[1])[0]?.target).toBe("at least −12.0 LUFS");
  });

  it("leaves the targets out when the profile is not known", () => {
    expect(headlines(mixCheckReport(), undefined).map((h) => h.target)).toEqual([null, null, null, null]);
  });

  it("shows – for a silent song", () => {
    const report = mixCheckReport();
    report.level = { ...report.level, integrated_lufs: null, true_peak_dbtp: null, crest_factor_db: null };
    expect(headlines(report, streaming).map((h) => h.value)).toEqual(["–", "–", "4.2 LU", "–"]);
  });
});

describe("groupFindings", () => {
  it("splits the findings into problems, checks and notes, keeping their order", () => {
    const groups = groupFindings(mixCheckReport().findings);
    expect(groups.problems.map((f) => f.id)).toEqual(["phase-correlation"]);
    expect(groups.checks.map((f) => f.id)).toEqual(["true-peak-ceiling"]);
    expect(groups.notes.map((f) => f.id)).toEqual(["loudness-target", "duck-depth", "loudness-range"]);
  });
});

describe("measuredRow", () => {
  it.each([
    ["integrated_lufs", -9.64, "Integrated", "−9.6 LUFS"],
    ["true_peak_dbtp", -0.4, "True peak", "−0.4 dBTP"],
    ["sample_peak_dbfs", -3, "Sample peak", "−3.0 dBFS"],
    ["crest_factor_db", 10.4, "Crest factor", "10.4 dB"],
    ["loudness_range_lu", 4.2, "Loudness range", "4.2 LU"],
    ["crossover_hz", 120, "Crossover", "120 Hz"],
    ["longest_below_zero_ms", 3200, "Longest below zero", "3200 ms"],
    ["overlap_pct", 62.5, "Overlap", "62.5%"],
    ["inter_sample_overs_count", 14, "Inter sample overs", "14"],
    ["correlation", -0.42, "Correlation", "−0.42"],
    ["depth_db_median", 2.5, "Depth median", "2.5 dB"],
    ["depth_db_p25", 2, "Depth 25th percentile", "2.0 dB"],
    ["min_db", 8, "Lowest", "8.0 dB"],
    ["tilt_db_per_octave", -0.8, "Tilt", "−0.8 dB per octave"],
    ["tilt_difference_db_per_octave", 0.5, "Tilt difference", "+0.5 dB per octave"],
    ["crest_factor_difference_db", 3.5, "Crest factor difference", "+3.5 dB"],
    ["loudness_range_difference_lu", -1, "Loudness range difference", "−1.0 LU"],
  ])("reads %s = %d as %s, %s", (key, value, label, text) => {
    expect(measuredRow(key, value)).toEqual({ key, label, value: text });
  });
});

describe("trackForStem", () => {
  it("finds the track by its id first", () => {
    expect(trackForStem(stem("Renamed", 2), tracks)).toBe(2);
  });

  it("finds the track by a track id written as text", () => {
    expect(trackForStem(stem("Renamed", "3"), tracks)).toBe(3);
  });

  it("falls back to the track's display name", () => {
    expect(trackForStem(stem("Bass"), tracks)).toBe(2);
    expect(trackForStem(stem("bass 2 "), tracks)).toBe(3);
  });

  it("finds nothing when two tracks have the name", () => {
    expect(trackForStem(stem("Pad"), [{ id: 1, name: "Pad" }, { id: 2, name: "Pad" }])).toBeNull();
  });

  it("does not pick a group track by name", () => {
    expect(trackForStem(stem("Drums"), [{ id: 9, name: "Drums", is_group: true }])).toBeNull();
  });
});

describe("findingTracks", () => {
  it("gives a duck finding both the ducked track and the trigger track", () => {
    const report = mixCheckReport();
    const duck = report.findings.find((f) => f.id === "duck-depth")!;
    expect(findingTracks(duck, tracks)).toEqual([{ name: "Bass", trackId: 2 }, { name: "Kick", trackId: 1 }]);
  });

  it("uses the stems the report lists, not the names in the sentence", () => {
    const f = { ...sentence("Kick and Bass share the third octave around 80 Hz."), stems: [{ name: "Renamed", track_id: 3 }] };
    expect(findingTracks(f, tracks)).toEqual([{ name: "Renamed", trackId: 3 }]);
  });

  it("gives no track for a finding about the whole mix", () => {
    const report = mixCheckReport();
    expect(findingTracks(report.findings[1]!, tracks)).toEqual([]);
    expect(findingTracks({ ...report.findings[1]!, stems: [] }, tracks)).toEqual([]);
  });
});

describe("statusLine", () => {
  const base = { now: 1_000_000, songChanged: false, settingsChanged: false };

  it("says that a check has not run yet", () => {
    expect(statusLine({ ...base, state: { kind: "idle" } })).toMatch(/^Not checked yet\./);
  });

  it("says Checking… while a check runs", () => {
    expect(statusLine({ ...base, state: { kind: "running" } })).toBe("Checking…");
  });

  it("says when the check failed", () => {
    expect(statusLine({ ...base, state: failedCheck(new Error("render failed")) })).toBe('Couldn\'t check the song. The error says: "render failed". Try again.');
    expect(statusLine({ ...base, state: failedCheck(new TypeError("Cannot read properties of undefined (reading 'invoke')")) }))
      .toBe("Couldn't check the song. This browser has no Lovelace engine. Open the project in the Lovelace app.");
  });

  it("says when the reference file could not be read", () => {
    const state = failedCheck("Could not read the reference /refs/a.wav: unsupported format");
    expect(statusLine({ ...base, state })).toBe("Couldn't read the reference file.");
  });

  it("says how long ago the check ran", () => {
    expect(statusLine({ ...base, state: { kind: "done", checkedAt: base.now - 20_000 } })).toBe("Checked just now.");
    expect(statusLine({ ...base, state: { kind: "done", checkedAt: base.now - 5 * 60_000 } })).toBe("Checked 5 min ago.");
    expect(statusLine({ ...base, state: { kind: "done", checkedAt: base.now - 2 * 3_600_000 } })).toBe("Checked over an hour ago.");
  });

  it("says when the song changed since the check, before anything else", () => {
    const state = { kind: "done" as const, checkedAt: base.now };
    expect(statusLine({ ...base, state, songChanged: true, settingsChanged: true })).toBe("The song changed since this check.");
    expect(statusLine({ ...base, state, settingsChanged: true })).toBe("The profile or the reference changed since this check.");
  });
});

describe("sessionKey", () => {
  it("is the same for two copies of one session and differs after an edit", () => {
    const a = { bpm: 120, tracks: [{ id: 1, volume: 0.8 }] };
    expect(sessionKey(structuredClone(a))).toBe(sessionKey(a));
    expect(sessionKey({ ...a, tracks: [{ id: 1, volume: 0.7 }] })).not.toBe(sessionKey(a));
  });
});

describe("tone", () => {
  it("shows each range's distance from the line, and no reference without one", () => {
    const rows = toneRows(mixCheckReport());
    expect(rows[0]).toEqual({ name: "sub", fromLine: 7.5, outsideTolerance: true, judged: true, fromReference: null });
    expect(rows).toHaveLength(7);
  });

  it("marks a range the profile's target gives no verdict on", () => {
    const report = mixCheckReport();
    report.tone.target.ranges[0] = { ...report.tone.target.ranges[0]!, judged: false, outside_tolerance: false };
    expect(toneRows(report)[0]!.judged).toBe(false);
    expect(toneRows(report)[1]?.judged).toBe(true);
  });

  it("adds the distance from the reference when one was loaded", () => {
    const report = mixCheckReport({
      reference: { reference_integrated_lufs: -8, match_gain_db: -1.6, ranges: [{ name: "sub", difference_db: 2.4 }] },
    });
    expect(toneRows(report)[0]?.fromReference).toBe(2.4);
    expect(toneRows(report)[1]!.fromReference).toBeNull();
  });

  it("draws a bar from the centre to the right for more energy and to the left for less", () => {
    expect(toneBar(6)).toEqual({ left: 0.5, width: 0.25 });
    expect(toneBar(-6)).toEqual({ left: 0.25, width: 0.25 });
    expect(toneBar(-40)).toEqual({ left: 0, width: 0.5 });
  });

  it("writes a resonance as its frequency and height", () => {
    expect(resonanceLabel({ frequency_hz: 86.2, height_db: 12.44, note: "F2", cents: 4 })).toBe("86 Hz, +12.4 dB");
  });
});

describe("stereoRows", () => {
  it("shows the correlation, the width and the low end's width", () => {
    expect(stereoRows(mixCheckReport().stereo!).map((r) => [r.label, r.value])).toEqual([
      ["Correlation", "−0.42"],
      ["Width", "−9.1 dB"],
      ["Low end width, below 120 Hz", "−22.0 dB"],
    ]);
  });
});

describe("stems", () => {
  it("lists each stem with its loudness, its true peak, its strongest range and its track", () => {
    const rows = stemRows(mixCheckReport().stems!, tracks);
    expect(rows).toEqual([
      { name: "Kick", trackId: 1, loudness: "−14.2 LUFS", truePeak: "−6.2 dBTP", strongest: "bass" },
      { name: "Bass", trackId: 2, loudness: "−15.8 LUFS", truePeak: "−9.8 dBTP", strongest: "sub" },
    ]);
  });

  it("has no strongest range for a silent stem", () => {
    expect(strongestRange({ ...stem("Pad"), ranges: [{ name: "sub", low_hz: 20, high_hz: 60, level_dbfs: null, relative_db: null }] })).toBeNull();
  });

  it("writes a masking pair as one line", () => {
    expect(maskingLabel(mixCheckReport().stems!.masking[0]!)).toBe("Kick and Bass in the bass, 62% of the time, +1.5 dB apart");
  });
});

describe("loudnessChart", () => {
  it("draws one bar per bar of the song, louder bars taller", () => {
    const chart = loudnessChart(mixCheckReport(), -14, 120, 60)!;
    expect(chart.bars).toHaveLength(6);
    expect(chart.bars[0]!.x).toBe(0);
    expect(chart.bars[3]?.x).toBe(60);
    expect(chart.bars[3]?.height).toBeGreaterThan(chart.bars[0]!.height);
    expect(chart.bars[0]?.label).toBe("Bar 1: −14.0 LUFS");
    expect(chart.topLufs).toBe(-8);
    expect(chart.bottomLufs).toBe(-17);
  });

  it("keeps a few dB between loud bars visible when the song ends in a quiet tail", () => {
    const report = mixCheckReport();
    const last = report.over_time.windows.length - 1;
    report.over_time.windows[last] = { ...report.over_time.windows[last]!, loudness_lufs: -80 };
    const chart = loudnessChart(report, -14, 120, 60)!;
    // The scale still ends a few dB under the quietest loud bar, so the
    // tail sits at the bottom and the loud bars differ in height.
    expect(chart.bottomLufs).toBeGreaterThan(-30);
    expect(chart.bars[last]!.height).toBe(0);
    expect(chart.bars[3]!.height - chart.bars[0]!.height).toBeGreaterThan(10);
  });

  it("marks where each section starts and where the target sits", () => {
    const chart = loudnessChart(mixCheckReport(), -14, 120, 60)!;
    expect(chart.sections).toEqual([{ x: 0, name: "verse" }, { x: 60, name: "chorus" }]);
    expect(chart.targetY).toBeCloseTo(60 - (3 / 9) * 60);
  });

  it("draws no target line when the profile has none", () => {
    expect(loudnessChart(mixCheckReport(), null, 120, 60)!.targetY).toBeNull();
  });

  it("draws nothing when no stretch of the song has a reading", () => {
    const report = mixCheckReport();
    report.over_time.windows = report.over_time.windows.map((w) => ({ ...w, loudness_lufs: null }));
    expect(loudnessChart(report, -14, 120, 60)).toBeNull();
  });
});

describe("gainReductionRow", () => {
  it("shows the deepest reduction and the reduction 95% of the time stays under", () => {
    const row = gainReductionRow({ name: "master limiter", stage: "master", processor: "limiter", max_db: 6, mean_db: 1.5, p95_db: 4.2, median_active_db: 3, active_pct: 40 });
    expect(row.label).toBe("master limiter");
    expect(row.value).toBe("up to 6.0 dB, 95% of the time 4.2 dB or less");
    expect(row.hint).toBe("A limiter on master. It reduces the level by 1.5 dB on average, and by more than 0.5 dB 40% of the time.");
  });
});
