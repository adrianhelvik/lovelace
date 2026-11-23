//! The checks. Each [`Finding`] has a stable id, a level, the values it
//! measured, one plain sentence about what was found, the advice as the
//! range the sources give, the sources, and what the check cannot judge.
//!
//! Thresholds come from the research notes on the mixing and mastering
//! books, or from a standard. Where a threshold is ours because no source
//! gives one, the advice says so.

use std::collections::BTreeMap;

use serde::Serialize;

use super::{GainProcessor, GainReductionSeries, GainStage, Options, Report};
use super::spectrum::round2;

/// How much a finding asks for attention.
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Something that will be heard or rejected: clipping, inter-sample
    /// overs, channels that cancel.
    Problem,
    /// Outside what the sources advise. Listen and decide.
    Check,
    /// A measurement worth knowing, or a range the sources give.
    Note,
}

#[derive(Clone, Debug, Serialize)]
pub struct Finding {
    /// Stable id, such as `true-peak-ceiling`. A finding can appear more than
    /// once with the same id, for example once per duck.
    pub id: &'static str,
    pub level: Level,
    /// The values the check used. Each key ends in its unit.
    pub measured: BTreeMap<String, f64>,
    /// What was found, in one sentence.
    pub finding: String,
    /// What the sources advise, as the range they give.
    pub advice: String,
    pub sources: Vec<String>,
    /// What this check cannot judge.
    pub cannot_judge: String,
    /// The stems the finding is about, with their track ids. Empty for a
    /// finding about the whole mix.
    pub stems: Vec<FindingStem>,
}

/// A stem a finding is about.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct FindingStem {
    pub name: String,
    /// The id the caller gave the stem, such as the DAW track id.
    pub track_id: Option<u64>,
}

/// What a gain-reduction series did.
#[derive(Clone, Debug, Serialize)]
pub struct GainReductionSummary {
    pub name: String,
    pub stage: GainStage,
    pub processor: GainProcessor,
    pub track_id: Option<u64>,
    /// The largest reduction at any sample.
    pub max_db: f64,
    /// The mean reduction over the whole song.
    pub mean_db: f64,
    /// 95 % of the time the reduction is at or under this.
    pub p95_db: f64,
    /// The median while the processor reduces by more than 0.5 dB.
    pub median_active_db: Option<f64>,
    /// The share of the time the processor reduces by more than 0.5 dB.
    pub active_pct: f64,
}

pub fn summarize_gain_reduction(series: &GainReductionSeries) -> GainReductionSummary {
    let mut values: Vec<f64> = series.values_db.iter().map(|v| (*v as f64).abs()).filter(|v| v.is_finite()).collect();
    values.sort_by(f64::total_cmp);
    let at = |list: &[f64], f: f64| list.get(((list.len().max(1) - 1) as f64 * f).round() as usize).copied();
    let active: Vec<f64> = values.iter().copied().filter(|&v| v > 0.5).collect();
    let largest = series
        .peak_values_db
        .iter()
        .map(|v| (*v as f64).abs())
        .filter(|v| v.is_finite())
        .chain(values.last().copied())
        .fold(0.0, f64::max);
    GainReductionSummary {
        name: series.name.clone(),
        stage: series.stage,
        processor: series.processor,
        track_id: series.track_id,
        max_db: round2(largest),
        mean_db: round2(if values.is_empty() { 0.0 } else { values.iter().sum::<f64>() / values.len() as f64 }),
        p95_db: round2(at(&values, 0.95).unwrap_or(0.0)),
        median_active_db: at(&active, 0.5).map(round2),
        active_pct: if values.is_empty() { 0.0 } else { round2(100.0 * active.len() as f64 / values.len() as f64) },
    }
}

struct Builder {
    out: Vec<Finding>,
}

impl Builder {
    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        id: &'static str,
        level: Level,
        measured: &[(&str, Option<f64>)],
        finding: String,
        advice: &str,
        sources: &[&str],
        cannot_judge: &str,
    ) {
        self.out.push(Finding {
            id,
            level,
            measured: measured.iter().filter_map(|(k, v)| v.map(|v| (k.to_string(), v))).collect(),
            finding,
            advice: advice.to_string(),
            sources: sources.iter().map(|s| s.to_string()).collect(),
            cannot_judge: cannot_judge.to_string(),
            stems: Vec::new(),
        });
    }

    /// Marks the finding added last as being about `stems`.
    fn about(&mut self, stems: Vec<FindingStem>) {
        if let Some(last) = self.out.last_mut() {
            last.stems = stems;
        }
    }
}

const EBU_R128: &str = "EBU R 128 (2023)";
const SPOTIFY: &str = "Spotify for Artists: Loudness normalization";
const ROBJOHNS_PEAK: &str = "Hugh Robjohns, Sound on Sound: How loud should master tracks be for streaming";
const ROBJOHNS_PHASE: &str = "Hugh Robjohns, Sound on Sound: What are my phase correlation meters telling me";
const KATZ_OVERS: &str = "Bob Katz: Level practices part 1";
const KATZ_K: &str = "Bob Katz: Level practices part 2 (K-System)";
const IZOTOPE_CREST: &str = "iZotope: What is crest factor";
const IZOTOPE_TIPS: &str = "iZotope: 9 tips for mastering your own mix";
const SENIOR_BASS: &str = "Mike Senior, Sound on Sound: Mixing bass";
const SENIOR_MISTAKES: &str = "Mike Senior, Sound on Sound: Mix mistakes";
const SENIOR_DRUMS: &str = "Mike Senior, Sound on Sound: Compression fashion";
const WHITE_KICK_BASS: &str = "Paul White, Sound on Sound: Mix tips for kick and bass";
const WHITE_ESSENTIALS: &str = "Paul White, Sound on Sound: Mixing essentials";
const OWSINSKI_FREQ: &str = "Bobby Owsinski: Magic frequencies";
const MIX_COMPRESSION: &str = "Sound on Sound: How and when to use mix compression";
const FREEMAN_TIPS: &str = "Robin Freeman, Sound on Sound: 36 tips for budding engineers";
const EBU_3342: &str = "EBU Tech 3342 (loudness range)";
const SHEPHERD: &str = "Ian Shepherd, Sound on Sound: Loudness and dynamics";
const SECONDARY_MONO: &str = "Secondary sources on mono bass (Sonible and others): 80 to 175 Hz";

/// Under this overall correlation the song counts as out of phase. The
/// sources say "steady negative"; the margin keeps noise around 0 out.
pub const NEGATIVE_CORRELATION: f64 = -0.1;
/// Over this mono loss part of the sound cancels: two unrelated channels
/// of equal level lose 3 dB.
pub const MONO_LOSS_DB: f64 = 3.5;
/// Two bass stems sharing a low band raise a check when they sound in it
/// together this share of the time or more. Under it they take turns. Ours:
/// the books say who should own a range, not for how long.
pub const LOW_TOGETHER_PCT: f64 = 30.0;

/// A gain-reduction label as the subject of a sentence: "Master limiter"
/// reads "The master limiter", "Pad: compressor" reads "The compressor on Pad".
fn subject(label: &str) -> String {
    match label.split_once(": ") {
        Some((owner, kind)) => format!("The {kind} on {owner}"),
        None => format!("The {}", label.to_lowercase()),
    }
}

fn f(v: f64) -> String {
    format!("{v:.1}")
}

/// Runs every check over `report`.
pub fn check(report: &Report, options: &Options) -> Vec<Finding> {
    let mut b = Builder { out: Vec::new() };
    let stem = |name: &str| FindingStem {
        name: name.to_string(),
        track_id: report.stems.as_ref().and_then(|s| s.stems.iter().find(|x| x.name == name)).and_then(|x| x.track_id),
    };
    let level = &report.level;
    let profile = &options.profile;
    let tp = level.true_peak_dbtp;
    let integrated = level.integrated_lufs;

    // Inter-sample overs.
    if level.inter_sample_overs > 0 {
        b.add(
            "inter-sample-overs",
            Level::Problem,
            &[("inter_sample_overs_count", Some(level.inter_sample_overs as f64)), ("true_peak_dbtp", tp)],
            format!(
                "The waveform goes over full scale between samples {} times, and the true peak is {} dBTP, so a converter or a lossy encoder will clip there.",
                level.inter_sample_overs,
                tp.map_or("unknown".into(), f)
            ),
            "Keep the true peak at or under -1 dBTP (EBU R 128, Spotify). A limiter that measures true peak (it oversamples) catches these. Robjohns: 4x oversampling can still under-read by up to 0.6 dB.",
            &[EBU_R128, SPOTIFY, ROBJOHNS_PEAK],
            "Whether the distortion is audible. Short overs are often hidden by the music, but a lossy encoder can make them worse.",
        );
    }

    // Clipping.
    if level.clipped_samples > 0 {
        b.add(
            "clipping",
            if level.clip_runs > 0 { Level::Problem } else { Level::Check },
            &[("clipped_samples_count", Some(level.clipped_samples as f64)), ("clip_runs_count", Some(level.clip_runs as f64))],
            format!(
                "{} samples sit at or above full scale, in {} runs of three or more in a row.",
                level.clipped_samples, level.clip_runs
            ),
            "Bob Katz counts three samples in a row at full scale as an over (the Sony PCM-1630 rule). Turn the level down before the last stage, or let a limiter set the ceiling.",
            &[KATZ_OVERS],
            "Whether the clipping is a deliberate effect, such as a clipper used for its sound.",
        );
    }

    // True-peak ceiling.
    if let Some(peak) = tp {
        let louder_than_14 = integrated.is_some_and(|i| i > -14.0);
        let spotify_note = if profile.id == "streaming" && louder_than_14 && peak > -2.0 {
            " Spotify asks for -2 dBTP for songs louder than -14 LUFS, as this one is."
        } else {
            ""
        };
        if peak <= 0.0 && peak > profile.true_peak.ceiling_dbtp {
            b.add(
                "true-peak-ceiling",
                Level::Check,
                &[("true_peak_dbtp", tp), ("ceiling_dbtp", Some(profile.true_peak.ceiling_dbtp))],
                format!(
                    "The true peak is {} dBTP, over the {} dBTP ceiling of the {} profile.{spotify_note}",
                    f(peak),
                    f(profile.true_peak.ceiling_dbtp),
                    profile.name
                ),
                &profile.true_peak.advice,
                &profile.true_peak.sources.iter().map(String::as_str).collect::<Vec<_>>(),
                "How a given codec or player handles the peaks. The ceiling is a margin, not a sound.",
            );
        }
    }

    // Loudness against the profile.
    if let Some(i) = integrated {
        let lt = &profile.loudness;
        let sources: Vec<&str> = lt.sources.iter().map(String::as_str).collect();
        let cannot = "Whether the song should be this loud. Loudness is a choice about the music, and a louder master is not a better one once services level it.";
        if let Some(target) = lt.target_lufs {
            let measured = [("integrated_lufs", Some(i)), ("target_lufs", Some(target)), ("true_peak_dbtp", tp)];
            if i > target + 1.0 {
                b.add(
                    "loudness-target",
                    Level::Note,
                    &measured,
                    format!(
                        "The song is {} LUFS, so services that play at {} LUFS turn it down by {} dB (Apple Music, at -16 LUFS, by {} dB).",
                        f(i),
                        f(target),
                        f(i - target),
                        f(i + 16.0)
                    ),
                    &lt.advice,
                    &sources,
                    cannot,
                );
            } else if i < target - 1.0 {
                let room = tp.map(|p| profile.true_peak.ceiling_dbtp - p);
                let sentence = match room {
                    Some(room) if room < target - i => format!(
                        "The song is {} LUFS, {} dB under {} LUFS. Spotify raises a quiet song only while its true peak stays under {} dBTP, so this one can rise by {} dB and plays about {} dB quieter than other songs.",
                        f(i), f(target - i), f(target), f(profile.true_peak.ceiling_dbtp), f(room.max(0.0)), f(target - i - room.max(0.0))
                    ),
                    _ => format!(
                        "The song is {} LUFS, {} dB under {} LUFS, so services raise it to match, as far as its peaks allow.",
                        f(i), f(target - i), f(target)
                    ),
                };
                b.add("loudness-target", Level::Check, &measured, sentence, &lt.advice, &sources, cannot);
            } else {
                b.add(
                    "loudness-target",
                    Level::Note,
                    &measured,
                    format!("The song is {} LUFS, within 1 dB of the {} LUFS that most services play at.", f(i), f(target)),
                    &lt.advice,
                    &sources,
                    cannot,
                );
            }
        } else if let Some(min) = lt.min_lufs.filter(|&m| i < m) {
            b.add(
                "loudness-target",
                Level::Check,
                &[("integrated_lufs", Some(i)), ("min_lufs", Some(min))],
                format!("The song is {} LUFS, quieter than the {} LUFS the {} profile expects.", f(i), f(min), profile.name),
                &lt.advice,
                &sources,
                cannot,
            );
        } else if let Some(max) = lt.max_lufs.filter(|&m| i > m) {
            b.add(
                "loudness-target",
                Level::Check,
                &[("integrated_lufs", Some(i)), ("max_lufs", Some(max))],
                format!("The song is {} LUFS, louder than the {} LUFS the {} profile allows.", f(i), f(max), profile.name),
                &lt.advice,
                &sources,
                cannot,
            );
        } else {
            b.add(
                "loudness-target",
                Level::Note,
                &[("integrated_lufs", Some(i)), ("max_short_term_lufs", level.max_short_term_lufs)],
                format!("The song is {} LUFS, and its loudest 3 s reach {} LUFS.", f(i), level.max_short_term_lufs.map_or("unknown".into(), f)),
                &lt.advice,
                &sources,
                cannot,
            );
        }
    }

    // Headroom for a mix.
    if let (Some(target), Some(peak)) = (&profile.sample_peak, level.sample_peak_dbfs) {
        if peak > target.highest_dbfs {
            b.add(
                "mix-headroom",
                Level::Check,
                &[("sample_peak_dbfs", Some(peak)), ("highest_dbfs", Some(target.highest_dbfs))],
                format!("The peaks reach {} dBFS, which leaves less room than the {} to {} dBFS the sources advise for a mix.", f(peak), f(target.lowest_dbfs), f(target.highest_dbfs)),
                &target.advice,
                &target.sources.iter().map(String::as_str).collect::<Vec<_>>(),
                "Whether the mastering engineer minds. Some ask for more headroom, some work with less.",
            );
        }
    }

    // Crest factor.
    if let Some(crest) = level.crest_factor_db {
        let ct = &profile.crest_factor;
        let sources: Vec<&str> = ct.sources.iter().map(String::as_str).collect();
        let measured = [("crest_factor_db", Some(crest)), ("min_db", ct.min_db), ("max_db", ct.max_db)];
        if let Some(min) = ct.min_db.filter(|&m| crest < m) {
            b.add(
                "crest-factor",
                Level::Check,
                &measured,
                format!("The peaks stand {} dB above the average level, under the {} dB the sources give, so the peaks are flattened by limiting or compression.", f(crest), f(min)),
                &ct.advice,
                &sources,
                "Whether the flattening hurts this song. Katz: compare processed and bypassed at the same loudness. Listen for pumping, lost transients and a closed-in sound.",
            );
        } else if let Some(max) = ct.max_db.filter(|&m| crest > m) {
            b.add(
                "crest-factor",
                Level::Check,
                &measured,
                format!("The peaks stand {} dB above the average level, over the {} dB the sources give, so a few loud hits (often the drums) set the peak level.", f(crest), f(max)),
                &ct.advice,
                &sources,
                "Whether the peaks are the music's life or a balance problem. A sparse, dynamic arrangement can read high and sound right.",
            );
        }
    }

    // Loudness range.
    if integrated.is_some() {
        b.add(
            "loudness-range",
            Level::Note,
            &[("loudness_range_lu", Some(level.loudness_range_lu)), ("peak_to_loudness_ratio_db", level.peak_to_loudness_ratio_db)],
            format!(
                "The loudness range is {} LU and the peak-to-loudness ratio {} dB.",
                f(level.loudness_range_lu),
                level.peak_to_loudness_ratio_db.map_or("unknown".into(), f)
            ),
            "No source gives a loudness range target for music. Katz separates the change between sections (macrodynamics) from the change within them, and advises keeping both. Stereophile reports the peak-to-loudness ratio of releases falling from about 16 dB (1982 to 1984) to about 9 dB (2006 to 2008).",
            &[EBU_3342, KATZ_K, SHEPHERD],
            "How much change the song needs. A steady club track and a ballad want different ranges.",
        );
    }

    // DC offset.
    let dc_worst = level.dc_offset_dbfs.iter().flatten().copied().fold(f64::NEG_INFINITY, f64::max);
    if dc_worst > -60.0 {
        b.add(
            "dc-offset",
            Level::Check,
            &[("dc_offset_dbfs", Some(round2(dc_worst)))],
            format!("The signal is shifted off zero by {} dBFS (DC offset), which wastes headroom and can click at edits.", f(dc_worst)),
            "No source gives a limit. This check uses -60 dBFS. A high pass at a few hertz removes the offset, and so does the low cut of the EQ at 20 Hz.",
            &[],
            "Where the offset comes from. A synth with an uneven waveform, or a saturation stage, can add it.",
        );
    }

    if let Some(stereo) = &report.stereo {
        // Phase correlation.
        if let Some(c) = stereo.correlation.filter(|&c| c < NEGATIVE_CORRELATION) {
            b.add(
                "phase-correlation",
                Level::Problem,
                &[("correlation", Some(c)), ("correlation_min", stereo.correlation_min)],
                format!("The two channels are out of phase on the whole (correlation {c:.2}), so much of the song cancels in mono."),
                "Robjohns: between +1 and 0 is mono-compatible. Brief dips below 0 are rarely a problem. Steady negative values are. This check calls the whole song negative under -0.1, so measurement noise around 0 does not count.",
                &[ROBJOHNS_PHASE],
                "Which part causes it. Listen in mono, and check the stems' correlation.",
            );
        } else if stereo.longest_below_zero_ms >= 3000.0 {
            b.add(
                "phase-correlation",
                Level::Check,
                &[("longest_below_zero_ms", Some(stereo.longest_below_zero_ms)), ("correlation_min", stereo.correlation_min)],
                format!(
                    "The correlation stays below zero for {} s in one stretch, so that passage loses sound in mono.",
                    f(stereo.longest_below_zero_ms / 1000.0)
                ),
                "Robjohns: brief dips below 0 are rarely a problem, steady negative values are. The books give no length; this check calls 3 s or more steady.",
                &[ROBJOHNS_PHASE],
                "Whether the effect is wanted. A wide stereo effect can dip below zero on purpose.",
            );
        }

        // Mono loss.
        if let Some(loss) = stereo.mono.mono_loss_db.filter(|&l| l > MONO_LOSS_DB) {
            b.add(
                "mono-loss",
                Level::Check,
                &[("mono_loss_db", Some(loss))],
                format!("Folding to mono loses {} dB of loudness, more than the 3 dB that two unrelated channels lose, so part of the sound cancels.", f(loss)),
                "Senior, White and Izhaki all check the mix in mono to find phase conflicts. No source gives a number. Two unrelated channels of equal level lose 3 dB, so this check starts at 3.5 dB.",
                &[SENIOR_MISTAKES, WHITE_ESSENTIALS],
                "Whether the mono balance still works. Listen in mono: a part can stay audible at a lower level.",
            );
        }

        // Low end width.
        if let Some(width) = stereo.low_end.side_to_mid_db.filter(|&w| w > -15.0) {
            b.add(
                "low-end-width",
                Level::Check,
                &[("low_end_side_to_mid_db", Some(width)), ("crossover_hz", Some(stereo.low_end.crossover_hz)), ("low_end_correlation", stereo.low_end.correlation)],
                format!(
                    "Below {} Hz, the side signal is only {} dB under the mid signal, so the low end is wide.",
                    f(stereo.low_end.crossover_hz),
                    f(-width)
                ),
                "White: keep the bass and the lead vocal in the centre. No book gives a frequency or a number. Secondary sources put the mono point between 80 and 175 Hz. This check uses side within 15 dB of mid.",
                &[WHITE_ESSENTIALS, SECONDARY_MONO],
                "Whether the width is a problem on the systems the song is for. Vinyl cutting and club systems are strictest.",
            );
        }
    }

    // Resonances.
    if !report.tone.resonances.is_empty() {
        let top: Vec<String> = report
            .tone
            .resonances
            .iter()
            .take(3)
            .map(|r| format!("{} Hz ({}, {:+.0} cents) {} dB", f(r.frequency_hz), r.note, r.cents, f(r.height_db)))
            .collect();
        let first = &report.tone.resonances[0];
        b.add(
            "resonance",
            Level::Note,
            &[("frequency_hz", Some(first.frequency_hz)), ("height_db", Some(first.height_db)), ("threshold_db", Some(report.tone.resonance_threshold_db))],
            format!("Narrow peaks stand out of the spectrum: {}.", top.join(", ")),
            "Senior finds a resonance by sweeping a narrow cut (start at Q 8) over a looped note. A bell of the EQ with Q 8 and a negative gain is that cut. Peaks that match the song's notes are the notes themselves.",
            &[SENIOR_BASS],
            "Whether a peak is a resonance or a held note, and whether it sounds musical or harsh.",
        );
    }

    // Tone against the target, when there is no reference.
    if report.reference.is_none() {
        let t = &report.tone.target;
        let off: Vec<String> = t
            .ranges
            .iter()
            .filter(|r| r.outside_tolerance)
            .map(|r| format!("{} {:+.1} dB", r.name, r.deviation_db.unwrap_or(0.0)))
            .collect();
        let tilt_off = t.tilt_deviation_db_per_octave.is_some_and(|d| d.abs() > t.tilt_tolerance_db_per_octave);
        if !off.is_empty() || tilt_off {
            let span = format!("{} Hz to {} kHz", f(t.span_low_hz).trim_end_matches(".0"), f(t.span_high_hz / 1000.0).trim_end_matches(".0"));
            let mut sentence = format!(
                "From {span} the spectrum tilts {} dB per octave, against {} for the target",
                t.tilt_in_span_db_per_octave.map_or("unknown".into(), f),
                f(t.tilt_target_db_per_octave)
            );
            if !off.is_empty() {
                sentence.push_str(&format!(", and these ranges sit outside its {} dB tolerance: {}", f(t.range_tolerance_db), off.join(", ")));
            }
            sentence.push('.');
            b.add(
                "tonal-target",
                Level::Note,
                &[
                    ("tilt_in_span_db_per_octave", t.tilt_in_span_db_per_octave),
                    ("tilt_target_db_per_octave", Some(t.tilt_target_db_per_octave)),
                    ("span_low_hz", Some(t.span_low_hz)),
                    ("span_high_hz", Some(t.span_high_hz)),
                ],
                sentence,
                &t.note,
                &t.sources.iter().map(String::as_str).collect::<Vec<_>>(),
                "Tonal balance for this style. The target is the average of many released songs across styles, and a style can sit far from it and be right.",
            );
        }
    }

    // Reference.
    if let Some(r) = &report.reference {
        let off: Vec<String> = r
            .ranges
            .iter()
            .filter(|x| x.difference_db.is_some_and(|d| d.abs() > 3.0))
            .map(|x| format!("{} {:+.1} dB", x.name, x.difference_db.unwrap_or(0.0)))
            .collect();
        if !off.is_empty() {
            b.add(
                "reference-tone",
                Level::Check,
                &[("tilt_difference_db_per_octave", r.tilt_difference_db_per_octave), ("match_gain_db", r.match_gain_db)],
                format!("At the same loudness, the mix differs from the reference by more than 3 dB in: {}.", off.join(", ")),
                "Izhaki, Katz and others compare the mix with a reference track at the same loudness. No source gives a tolerance. This check uses 3 dB per range. Masters are brighter and louder than mixes, so compare a mix with a mix where you can.",
                &[FREEMAN_TIPS, KATZ_K],
                "Whether the reference suits this song, and whether the difference is a choice.",
            );
        }
        if let Some(d) = r.crest_factor_difference_db.filter(|d| d.abs() > 3.0) {
            b.add(
                "reference-dynamics",
                Level::Note,
                &[("crest_factor_difference_db", Some(d)), ("loudness_range_difference_lu", r.loudness_range_difference_lu)],
                format!(
                    "The mix's peaks stand {} dB {} above its average than the reference's do.",
                    f(d.abs()),
                    if d > 0.0 { "further" } else { "less far" }
                ),
                "Katz: compare at the same loudness, processed against bypassed. iZotope gives 8 to 12 dB of crest factor for masters that travel well.",
                &[KATZ_K, IZOTOPE_CREST],
                "Which amount of dynamics suits the song.",
            );
        }
    }

    // Build across sections.
    let sections = &report.over_time.sections;
    if sections.len() >= 2 {
        let levels: Vec<f64> = sections.iter().filter_map(|s| s.integrated_lufs).collect();
        if levels.len() >= 2 {
            let spread = levels.iter().copied().fold(f64::NEG_INFINITY, f64::max) - levels.iter().copied().fold(f64::INFINITY, f64::min);
            if spread < 1.0 {
                b.add(
                    "no-build",
                    Level::Note,
                    &[("section_loudness_spread_lu", Some(round2(spread)))],
                    format!("All {} sections are within {} LU of each other, so the level does not build.", levels.len(), f(spread)),
                    "Senior drops parts in a verse so the next part feels fresh. Freeman and others raise the level about 1 dB in a chorus. A build can also come from tone and density, which this check does not see.",
                    &[SENIOR_MISTAKES, FREEMAN_TIPS],
                    "Whether the song builds. Arrangement, tone and density build too, at the same level.",
                );
            }
        }
    }

    if let Some(stems) = &report.stems {
        // Masking candidates.
        let strong: Vec<_> = stems.masking.iter().filter(|m| m.overlap_pct >= 50.0 && m.median_level_difference_db.abs() <= 6.0).take(3).collect();
        if !strong.is_empty() {
            let list: Vec<String> = strong
                .iter()
                .map(|m| format!("{} and {} in the {} ({:.0} % of the time, {:+.1} dB apart)", m.stem_a, m.stem_b, m.range, m.overlap_pct, m.median_level_difference_db))
                .collect();
            let first = strong[0];
            b.add(
                "masking",
                Level::Note,
                &[("overlap_pct", Some(first.overlap_pct)), ("median_level_difference_db", Some(first.median_level_difference_db))],
                format!("These stems are strong in the same range at the same time: {}.", list.join("; ")),
                "Senior solves masking with EQ in mono first, then panning: a cut in one part's range with a bell of the EQ makes room for the other. Izhaki gives each instrument its own place in the spectrum. No book gives a masking threshold.",
                &[FREEMAN_TIPS, SENIOR_MISTAKES],
                "Whether one part hides the other. Masking is heard: two parts can share a range and both stay clear.",
            );
            let mut about: Vec<FindingStem> = Vec::new();
            for m in &strong {
                for name in [&m.stem_a, &m.stem_b] {
                    if !about.iter().any(|s| &s.name == name) {
                        about.push(stem(name));
                    }
                }
            }
            b.about(about);
        }

        // Kick and bass in the same range at the same time.
        for o in stems.low_end.overlaps.iter().filter(|o| (40.0..=125.0).contains(&o.center_hz)) {
            let share = |name: &str| {
                stems.low_end.bands.iter().find(|b| b.center_hz == o.center_hz)
                    .and_then(|b| b.shares.iter().find(|s| s.stem == name)).map_or(0.0, |s| s.share_pct)
            };
            let (a, b_share) = (share(&o.stem_a), share(&o.stem_b));
            let measured = [
                ("center_hz", Some(o.center_hz)),
                ("share_a_pct", Some(a)),
                ("share_b_pct", Some(b_share)),
                ("together_pct", Some(o.together_pct)),
            ];
            let advice = "Pick which part owns which range, or let them take turns in time. The sources disagree on who owns 60 to 80 Hz: Senior gives the bass 40 to 80 Hz in smooth styles and the kick 60 to 70 Hz in groove-driven ones; Owsinski's chart puts the kick at 80 to 100 Hz and the bass at 50 to 80 Hz; White boosts the kick at 70 to 90 Hz.";
            if o.together_pct >= LOW_TOGETHER_PCT {
                b.add(
                    "low-end-overlap",
                    Level::Check,
                    &measured,
                    format!(
                        "{} ({a:.0} %) and {} ({b_share:.0} %) share the third octave around {} Hz and sound in it together {:.0} % of the time, so neither owns it.",
                        o.stem_a, o.stem_b, f(o.center_hz), o.together_pct
                    ),
                    advice,
                    &[SENIOR_BASS, OWSINSKI_FREQ, WHITE_KICK_BASS],
                    "Which owner suits the song. Whether the overlap is heard as mud depends on the notes and the sounds.",
                );
            } else {
                b.add(
                    "low-end-overlap",
                    Level::Note,
                    &measured,
                    format!(
                        "{} and {} share the third octave around {} Hz, but they take turns: they sound in it together only {:.0} % of the time.",
                        o.stem_a, o.stem_b, f(o.center_hz), o.together_pct
                    ),
                    advice,
                    &[SENIOR_BASS, OWSINSKI_FREQ, WHITE_KICK_BASS],
                    "Whether the tails of one part still blur the next hit of the other.",
                );
            }
            b.about(vec![stem(&o.stem_a), stem(&o.stem_b)]);
        }

        // Ducks.
        for duck in &stems.ducking {
            let Some(depth) = duck.depth_db_median else { continue };
            let (level, what) = if depth > 8.0 {
                (Level::Check, "deeper than the 6 to 8 dB that gives a pumping effect")
            } else if depth >= 6.0 {
                (Level::Note, "in the 6 to 8 dB range that gives a pumping effect")
            } else if depth > 3.0 {
                (Level::Note, "between the 2 to 3 dB that reads as natural and the 6 to 8 dB of a pumping effect")
            } else if depth >= 2.0 {
                (Level::Note, "in the 2 to 3 dB range that reads as natural")
            } else {
                (Level::Note, "shallower than the 2 to 3 dB that reads as natural")
            };
            let recovery = duck.recovery_ms_median.map_or(String::new(), |r| format!(" It comes back in {} ms.", f(r)));
            let stuck = if duck.measured > 0 && duck.not_recovered * 2 > duck.measured {
                format!(" After {} of {} hits it does not come back before the next one.", duck.not_recovered, duck.measured)
            } else {
                String::new()
            };
            b.add(
                "duck-depth",
                if stuck.is_empty() { level } else { Level::Check },
                &[
                    ("depth_db_median", Some(depth)),
                    ("depth_db_p25", duck.depth_db_p25),
                    ("depth_db_p75", duck.depth_db_p75),
                    ("recovery_ms_median", duck.recovery_ms_median),
                ],
                format!("{} dips {} dB after each hit of {}, {what}.{recovery}{stuck}", duck.target, f(depth), duck.trigger),
                "Senior ducks the bass about 2 to 3 dB per kick hit and says more sounds odd. White gives about 3 dB for a natural duck. Senior gives 6 to 8 dB of gain reduction for a pumping effect. Set the release against the tempo.",
                &[SENIOR_BASS, SENIOR_DRUMS, WHITE_KICK_BASS],
                "Whether the pump grooves with the tempo, and whether the style wants it.",
            );
            let trigger = match duck.trigger_track_id {
                Some(id) => FindingStem { name: duck.trigger.clone(), track_id: Some(id) },
                None => stem(&duck.trigger),
            };
            b.about(vec![stem(&duck.target), trigger]);
        }

        // Leaders.
        if let (Some(mid_leader), Some(loudest)) = (&stems.leaders.loudest_1k_4k, &stems.leaders.loudest_overall) {
            b.add(
                "lead-part",
                Level::Note,
                &[],
                if mid_leader == loudest {
                    format!("{mid_leader} is the loudest stem, and the loudest from 1 to 4 kHz, where the ear is most sensitive.")
                } else {
                    format!("{loudest} is the loudest stem overall, and {mid_leader} the loudest from 1 to 4 kHz, where the ear is most sensitive.")
                },
                "Izhaki ranks parts by importance. Reported starting points: bring up the rhythm section first, then the lead. In dance music the kick leads with the bass slightly below.",
                &[WHITE_ESSENTIALS],
                "Which part should lead. That is an artistic choice.",
            );
            let mut about = vec![stem(loudest)];
            if mid_leader != loudest {
                about.push(stem(mid_leader));
            }
            b.about(about);
        }
    }

    // Gain reduction.
    for gr in &report.gain_reduction {
        let before = b.out.len();
        match (gr.processor, gr.stage) {
            (GainProcessor::Limiter, _) if gr.p95_db > 3.0 => b.add(
                "limiter-gain-reduction",
                Level::Check,
                &[("p95_db", Some(gr.p95_db)), ("max_db", Some(gr.max_db))],
                format!("{} reduces the level by {} dB or more 5 % of the time, and by up to {} dB.", subject(&gr.name), f(gr.p95_db), f(gr.max_db)),
                "iZotope: a limiter doing 2 to 3 dB of gain reduction. Beyond about 3 dB, listen for pumping.",
                &[IZOTOPE_TIPS],
                "Whether it sounds squashed. Some styles want a hard-working limiter.",
            ),
            (GainProcessor::Compressor | GainProcessor::Multiband, GainStage::Master | GainStage::Bus) if gr.p95_db > 4.0 => b.add(
                "bus-compression",
                Level::Check,
                &[("p95_db", Some(gr.p95_db)), ("max_db", Some(gr.max_db))],
                format!("{} reduces the level by {} dB or more 5 % of the time, and by up to {} dB.", subject(&gr.name), f(gr.p95_db), f(gr.max_db)),
                "Senior: glue compression at 2:1 with 2 to 4 dB of gain reduction. One Sound on Sound article allows 4 to 8 dB at most on the mix bus.",
                &[SENIOR_DRUMS, MIX_COMPRESSION],
                "Whether it still breathes. Listen at matched level with the compressor bypassed.",
            ),
            _ => {}
        }
        if b.out.len() > before && gr.stage == GainStage::Track {
            let name = gr.name.split(':').next().unwrap_or(&gr.name);
            b.about(vec![FindingStem { name: name.to_string(), track_id: gr.track_id }]);
        }
    }

    let mut out = b.out;
    out.sort_by_key(|f| f.level);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::signals::{interleave, pink_noise, sine};
    use crate::analysis::{analyze, profiles, Audio, Input};

    const RATE: u32 = 44_100;

    fn ids(report: &Report) -> Vec<&'static str> {
        report.findings.iter().map(|f| f.id).collect()
    }

    #[test]
    fn a_master_with_samples_at_full_scale_raises_overs_and_clipping_first() {
        let samples: Vec<f32> = (0..RATE as usize * 4).flat_map(|n| {
            let x = if n % 4 < 2 { 1.0f32 } else { -1.0 };
            [x, x]
        }).collect();
        let report = analyze(&Input::mix(Audio::new(&samples, 2, RATE)), &Options::default());
        assert_eq!(report.findings[0].level, Level::Problem);
        let found = ids(&report);
        assert!(found.contains(&"inter-sample-overs"), "{found:?}");
        assert!(found.contains(&"clipping"), "{found:?}");
    }

    #[test]
    fn a_clean_quiet_master_raises_no_problem_and_reads_as_quiet_for_streaming() {
        let frames = RATE as usize * 10;
        let l = pink_noise(frames, RATE, 0.02, 1);
        let r = pink_noise(frames, RATE, 0.02, 2);
        let mix = interleave(&l, &r);
        let report = analyze(&Input::mix(Audio::new(&mix, 2, RATE)), &Options::default());
        assert!(report.findings.iter().all(|f| f.level != Level::Problem), "{:?}", report.findings);
        let loudness = report.findings.iter().find(|f| f.id == "loudness-target").unwrap();
        assert_eq!(loudness.level, Level::Check, "{loudness:?}");
        assert!(loudness.measured["integrated_lufs"] < -20.0);
    }

    #[test]
    fn an_inverted_channel_is_a_phase_problem() {
        let frames = RATE as usize * 4;
        let a = pink_noise(frames, RATE, 0.1, 1);
        let b: Vec<f32> = a.iter().map(|x| -x).collect();
        let mix = interleave(&a, &b);
        let report = analyze(&Input::mix(Audio::new(&mix, 2, RATE)), &Options::default());
        let phase = report.findings.iter().find(|f| f.id == "phase-correlation").expect("phase finding");
        assert_eq!(phase.level, Level::Problem);
    }

    #[test]
    fn a_wide_sub_is_a_low_end_width_check() {
        let frames = RATE as usize * 4;
        let sub = sine(50.0, 0.3, 0.0, frames, RATE);
        let quarter = sine(50.0, 0.3, std::f64::consts::FRAC_PI_2, frames, RATE);
        let mix = interleave(&sub, &quarter);
        let report = analyze(&Input::mix(Audio::new(&mix, 2, RATE)), &Options::default());
        assert!(ids(&report).contains(&"low-end-width"), "{:?}", ids(&report));
    }

    #[test]
    fn a_limiter_working_harder_than_3_db_is_a_check() {
        let frames = RATE as usize * 4;
        let a = pink_noise(frames, RATE, 0.1, 1);
        let mix = interleave(&a, &a);
        let mut input = Input::mix(Audio::new(&mix, 2, RATE));
        input.gain_reduction.push(GainReductionSeries {
            name: "master limiter".into(),
            stage: GainStage::Master,
            processor: GainProcessor::Limiter,
            track_id: None,
            hop_ms: 10.0,
            values_db: vec![5.0; 400],
            peak_values_db: Vec::new(),
        });
        let report = analyze(&input, &Options::default());
        assert!(ids(&report).contains(&"limiter-gain-reduction"));
        assert_eq!(report.gain_reduction[0].p95_db, 5.0);
    }

    #[test]
    fn the_mix_profile_asks_for_headroom() {
        let tone = sine(440.0, 0.9, 0.0, RATE as usize * 4, RATE);
        let mix = interleave(&tone, &tone);
        let options = Options { profile: profiles::by_id("mix").unwrap(), ..Options::default() };
        let report = analyze(&Input::mix(Audio::new(&mix, 2, RATE)), &options);
        assert!(ids(&report).contains(&"mix-headroom"), "{:?}", ids(&report));
    }

    #[test]
    fn every_finding_says_what_it_cannot_judge() {
        let samples: Vec<f32> = (0..RATE as usize * 4).flat_map(|n| {
            let x = if n % 4 < 2 { 1.0f32 } else { -1.0 };
            [x, -x]
        }).collect();
        let report = analyze(&Input::mix(Audio::new(&samples, 2, RATE)), &Options::default());
        assert!(report.findings.len() >= 3);
        for finding in &report.findings {
            assert!(!finding.cannot_judge.is_empty() && !finding.finding.is_empty() && !finding.advice.is_empty(), "{finding:?}");
        }
    }
}
