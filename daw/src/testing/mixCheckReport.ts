import type { Finding, Profile, Report } from "../mixCheck";

/** A small hand-written mix check report: a loud stereo song with two stems,
 *  a true-peak check, a phase problem, a duck note and two sections. */
export function mixCheckReport(patch: Partial<Report> = {}): Report {
  return {
    schema_version: 1,
    input: { sample_rate_hz: 48000, channels: 2, frames: 48000 * 12, duration_s: 12 },
    profile: { id: "streaming", name: "Streaming" },
    findings: [
      finding({
        id: "phase-correlation",
        level: "problem",
        measured: { correlation: -0.42, correlation_min: -0.9 },
        finding: "The two channels are out of phase on the whole (correlation -0.42), so much of the song cancels in mono.",
        advice: "Robjohns: between +1 and 0 is mono-compatible.",
        sources: ["Hugh Robjohns, Sound on Sound: What are my phase correlation meters telling me"],
        cannot_judge: "Which part causes it.",
      }),
      finding({
        id: "true-peak-ceiling",
        level: "check",
        measured: { true_peak_dbtp: -0.4, ceiling_dbtp: -1 },
        finding: "The true peak is -0.4 dBTP, over the -1.0 dBTP ceiling of the Streaming profile.",
        advice: "EBU R 128 and Spotify ask for a true peak at or under -1 dBTP.",
        sources: ["EBU R 128 (2023)", "Spotify for Artists: Loudness normalization"],
        cannot_judge: "How a given codec or player handles the peaks.",
      }),
      finding({
        id: "loudness-target",
        level: "note",
        measured: { integrated_lufs: -9.6, target_lufs: -14, true_peak_dbtp: -0.4 },
        finding: "The song is -9.6 LUFS, so services that play at -14.0 LUFS turn it down by 4.4 dB.",
        advice: "A louder master is turned down, so it gains nothing.",
        sources: ["Spotify for Artists: Loudness normalization"],
        cannot_judge: "Whether the song should be this loud.",
      }),
      finding({
        id: "duck-depth",
        level: "note",
        measured: { depth_db_median: 2.5, recovery_ms_median: 180 },
        finding: "Bass dips 2.5 dB after each hit of Kick, in the 2 to 3 dB range that reads as natural.",
        advice: "Senior ducks the bass about 2 to 3 dB per kick hit.",
        sources: ["Mike Senior, Sound on Sound: Mixing bass"],
        cannot_judge: "Whether the pump grooves with the tempo.",
        stems: [{ name: "Bass", track_id: null }, { name: "Kick", track_id: 1 }],
      }),
      finding({
        id: "loudness-range",
        level: "note",
        measured: { loudness_range_lu: 4.2 },
        finding: "The loudness range is 4.2 LU and the peak-to-loudness ratio 9.2 dB.",
        advice: "No source gives a loudness range target for music.",
        sources: ["EBU Tech 3342 (loudness range)"],
        cannot_judge: "How much change the song needs.",
      }),
    ],
    level: {
      integrated_lufs: -9.64,
      max_short_term_lufs: -8.1,
      max_momentary_lufs: -7.2,
      loudness_range_lu: 4.2,
      true_peak_dbtp: -0.4,
      sample_peak_dbfs: -0.6,
      peak_to_loudness_ratio_db: 9.2,
      rms_dbfs: -11,
      crest_factor_db: 10.4,
      clipped_samples: 0,
      clip_runs: 0,
      inter_sample_overs: 0,
      headroom_db: 0.4,
    },
    tone: {
      ranges: ["sub", "bass", "low mids", "mids", "high mids", "presence", "air"].map((name) => ({
        name, low_hz: 0, high_hz: 0, level_dbfs: -20, relative_db: -8,
      })),
      tilt_db_per_octave: -0.8,
      spectral_centroid_hz: 1800,
      target: {
        tilt_target_db_per_octave: 0,
        tilt_tolerance_db_per_octave: 1.5,
        range_tolerance_db: 6,
        tilt_deviation_db_per_octave: -0.8,
        ranges: [
          { name: "sub", deviation_db: 7.5, outside_tolerance: true },
          { name: "bass", deviation_db: 3.1, outside_tolerance: false },
          { name: "low mids", deviation_db: -1, outside_tolerance: false },
          { name: "mids", deviation_db: 0.2, outside_tolerance: false },
          { name: "high mids", deviation_db: -2, outside_tolerance: false },
          { name: "presence", deviation_db: -3.5, outside_tolerance: false },
          { name: "air", deviation_db: -14, outside_tolerance: true },
        ],
        note: "A rough guide, not a target from the books.",
      },
      resonance_threshold_db: 10,
      resonances: [{ frequency_hz: 86.2, height_db: 12.44, note: "F2", cents: 4 }],
    },
    stereo: {
      correlation: -0.42,
      correlation_min: -0.9,
      side_to_mid_db: -9.1,
      balance_db: 0.2,
      mono: { mono_loss_db: 6.2 },
      low_end: { crossover_hz: 120, side_to_mid_db: -22, correlation: 0.95 },
    },
    over_time: {
      grid: "bars",
      window_s: null,
      windows: [0, 1, 2, 3, 4, 5].map((index) => ({
        index, start_s: index * 2, end_s: index * 2 + 2, loudness_lufs: index < 3 ? -14 : -9,
      })),
      sections: [
        { name: "verse", start_s: 0, end_s: 6, integrated_lufs: -14 },
        { name: "chorus", start_s: 6, end_s: 12, integrated_lufs: -9 },
      ],
    },
    gain_reduction: [],
    stems: {
      stems: [
        {
          name: "Kick", track_id: 1, integrated_lufs: -14.2, relative_to_mix_lu: -4.6, crest_factor_db: 14, true_peak_dbtp: -6.2, sample_peak_dbfs: -6.5,
          ranges: [{ name: "bass", low_hz: 60, high_hz: 250, level_dbfs: -18, relative_db: -3 }, { name: "mids", low_hz: 500, high_hz: 2000, level_dbfs: -30, relative_db: -15 }],
        },
        {
          name: "Bass", track_id: null, integrated_lufs: -15.8, relative_to_mix_lu: -6.2, crest_factor_db: 9, true_peak_dbtp: -9.8, sample_peak_dbfs: -10,
          ranges: [{ name: "sub", low_hz: 20, high_hz: 60, level_dbfs: -17, relative_db: -2 }, { name: "bass", low_hz: 60, high_hz: 250, level_dbfs: -19, relative_db: -4 }],
        },
      ],
      masking: [{ range: "bass", stem_a: "Kick", stem_b: "Bass", overlap_pct: 62, median_level_difference_db: 1.5 }],
    },
    reference: null,
    ...patch,
  };
}

function finding(f: Finding): Finding {
  return f;
}

export const mixCheckProfiles: Profile[] = [
  {
    id: "streaming",
    name: "Streaming",
    description: "A master for streaming services.",
    loudness: { target_lufs: -14, min_lufs: null, max_lufs: null },
    true_peak: { ceiling_dbtp: -1 },
    crest_factor: { min_db: 8, max_db: 15 },
  },
  {
    id: "club",
    name: "Club",
    description: "A master for a club system.",
    loudness: { target_lufs: null, min_lufs: -12, max_lufs: null },
    true_peak: { ceiling_dbtp: -0.3 },
    crest_factor: { min_db: 6, max_db: 15 },
  },
];
