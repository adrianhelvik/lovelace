//! The report as short text for a person: findings first, then the numbers
//! grouped by what they are about. The JSON report has everything, with
//! the sources of each piece of advice.

use std::fmt::Write;

use super::findings::Level;
use super::Report;

fn n(v: Option<f64>) -> String {
    v.map_or("-".into(), |v| format!("{v:.1}"))
}

fn signed(v: Option<f64>) -> String {
    v.map_or("-".into(), |v| format!("{v:+.1}"))
}

/// Wraps `text` at about 92 columns, indenting every line after the first.
fn wrap(text: &str, indent: usize) -> String {
    let mut out = String::new();
    let mut line = 0;
    for word in text.split_whitespace() {
        if line > 0 && line + word.len() + 1 > 92 - indent {
            out.push('\n');
            out.push_str(&" ".repeat(indent));
            line = 0;
        } else if line > 0 {
            out.push(' ');
            line += 1;
        }
        out.push_str(word);
        line += word.len();
    }
    out
}

/// The text report. `title` names what was analysed.
pub fn render(report: &Report, title: &str) -> String {
    let mut o = String::new();
    let channels = if report.input.channels >= 2 { "stereo" } else { "mono" };
    let _ = writeln!(
        o,
        "{title}\n{:.1} kHz {channels}, {:.1} s, profile: {}\n",
        report.input.sample_rate_hz as f64 / 1000.0,
        report.input.duration_s,
        report.profile.name
    );

    let _ = writeln!(o, "FINDINGS");
    if report.findings.is_empty() {
        let _ = writeln!(o, "  none");
    }
    for finding in &report.findings {
        let tag = match finding.level {
            Level::Problem => "PROBLEM",
            Level::Check => "CHECK  ",
            Level::Note => "NOTE   ",
        };
        let _ = writeln!(o, "  {tag} {}", wrap(&finding.finding, 10));
        let _ = writeln!(o, "          advice: {}", wrap(&finding.advice, 18));
    }

    let l = &report.level;
    let _ = writeln!(o, "\nLEVEL");
    let _ = writeln!(
        o,
        "  integrated {} LUFS   loudest 3 s {} LUFS   loudest 400 ms {} LUFS   range {:.1} LU",
        n(l.integrated_lufs),
        n(l.max_short_term_lufs),
        n(l.max_momentary_lufs),
        l.loudness_range_lu
    );
    let _ = writeln!(
        o,
        "  true peak {} dBTP   sample peak {} dBFS   peak to loudness {} dB   crest {} dB   RMS {} dBFS",
        n(l.true_peak_dbtp),
        n(l.sample_peak_dbfs),
        n(l.peak_to_loudness_ratio_db),
        n(l.crest_factor_db),
        n(l.rms_dbfs)
    );
    let dc: Vec<String> = l.dc_offset_dbfs.iter().map(|d| n(*d)).collect();
    let _ = writeln!(
        o,
        "  clipped samples {}   inter-sample overs {}   DC {} dBFS   silence at start {:.0} ms, at end {:.0} ms   noise floor {} dBFS",
        l.clipped_samples,
        l.inter_sample_overs,
        dc.join(" / "),
        l.leading_silence_ms,
        l.trailing_silence_ms,
        n(l.noise_floor_dbfs)
    );

    let t = &report.tone;
    let _ = writeln!(o, "\nTONE   level of each range against the whole spectrum, dB (deviation from the rough target)");
    let ranges: Vec<String> = t
        .ranges
        .iter()
        .zip(&t.target.ranges)
        .map(|(r, d)| format!("{} {} ({})", r.name, n(r.relative_db), signed(d.deviation_db)))
        .collect();
    let _ = writeln!(o, "  {}", wrap(&ranges.join(" | "), 2));
    let _ = writeln!(
        o,
        "  tilt {} dB per octave in third octaves (pink noise 0)   centroid {} Hz",
        signed(t.tilt_db_per_octave),
        n(t.spectral_centroid_hz)
    );
    if !t.resonances.is_empty() {
        let peaks: Vec<String> = t.resonances.iter().take(5).map(|r| format!("{:.0} Hz {} +{:.0} dB", r.frequency_hz, r.note, r.height_db)).collect();
        let _ = writeln!(o, "  peaks: {}", peaks.join(", "));
    }

    if let Some(s) = &report.stereo {
        let _ = writeln!(o, "\nSTEREO");
        let _ = writeln!(
            o,
            "  correlation {} (lowest over {:.0} ms: {})   side/mid {} dB   mono loss {} dB   balance L-R {} dB",
            n(s.correlation),
            s.correlation_window_ms,
            n(s.correlation_min),
            n(s.side_to_mid_db),
            n(s.mono.mono_loss_db),
            signed(s.balance_db)
        );
        let ranges: Vec<String> = s.ranges.iter().map(|r| format!("{} {} / {}", r.name, n(r.correlation), n(r.side_to_mid_db))).collect();
        let _ = writeln!(o, "  correlation / side-mid dB per range: {}", wrap(&ranges.join(" | "), 4));
        let _ = writeln!(
            o,
            "  below {:.0} Hz: side/mid {} dB, correlation {}",
            s.low_end.crossover_hz,
            n(s.low_end.side_to_mid_db),
            n(s.low_end.correlation)
        );
    }

    let d = &report.dynamics;
    let crest: Vec<String> = d.ranges.iter().map(|r| format!("{} {}", r.name, n(r.crest_factor_db))).collect();
    let _ = writeln!(o, "\nDYNAMICS   crest factor per range, dB\n  {}", wrap(&crest.join(" | "), 2));

    let ot = &report.over_time;
    if !ot.windows.is_empty() {
        let unit = if ot.grid == "bars" { "bar".to_string() } else { format!("{:.0} s window", ot.window_s.unwrap_or(0.0)) };
        let values: Vec<String> = ot.windows.iter().map(|w| n(w.loudness_lufs)).collect();
        let _ = writeln!(o, "\nOVER TIME   loudness per {unit}, LUFS\n  {}", wrap(&values.join(" "), 2));
    }
    for s in &ot.sections {
        let _ = writeln!(
            o,
            "  section {} ({:.1} to {:.1} s): {} LUFS, crest {} dB, side/mid {} dB",
            s.name,
            s.start_s,
            s.end_s,
            n(s.integrated_lufs),
            n(s.crest_factor_db),
            n(s.side_to_mid_db)
        );
    }

    for gr in &report.gain_reduction {
        let _ = writeln!(o, "  gain reduction {}: 95 % of the time under {:.1} dB, max {:.1} dB, mean {:.1} dB", gr.name, gr.p95_db, gr.max_db, gr.mean_db);
    }

    if let Some(st) = &report.stems {
        let _ = writeln!(o, "\nSTEMS   taken before the master chain: LUFS, against the mix (LU), crest dB, side/mid dB, correlation, mono loss dB, centroid Hz");
        let width = st.stems.iter().map(|s| s.name.len()).max().unwrap_or(4).max(4);
        for s in &st.stems {
            let _ = writeln!(
                o,
                "  {:<width$}  {:>6} {:>6} {:>6} {:>7} {:>6} {:>6} {:>7}",
                s.name,
                n(s.integrated_lufs),
                signed(s.relative_to_mix_lu),
                n(s.crest_factor_db),
                n(s.side_to_mid_db),
                s.correlation.map_or("-".into(), |c| format!("{c:.2}")),
                n(s.mono_loss_db),
                s.spectral_centroid_hz.map_or("-".into(), |c| format!("{c:.0}"))
            );
        }
        let _ = writeln!(o, "  share of each range, %");
        let _ = write!(o, "  {:<width$} ", "");
        for row in &st.band_table {
            let _ = write!(o, "{:>9}", row.range);
        }
        let _ = writeln!(o);
        for (i, s) in st.stems.iter().enumerate() {
            let _ = write!(o, "  {:<width$} ", s.name);
            for row in &st.band_table {
                let _ = write!(o, "{:>9.0}", row.stems[i].share_pct);
            }
            let _ = writeln!(o);
        }
        if !st.low_end.bass_stems.is_empty() {
            let bass: Vec<String> = st
                .low_end
                .bass_stems
                .iter()
                .map(|b| {
                    let peaks: Vec<String> = b.peaks.iter().map(|p| format!("{:.0} Hz {}", p.frequency_hz, p.note)).collect();
                    format!("{} {:.0} % ({})", b.name, b.share_below_200_hz_pct, peaks.join(", "))
                })
                .collect();
            let _ = writeln!(o, "  under 200 Hz: {}", wrap(&bass.join("; "), 4));
            let owners: Vec<String> = st
                .low_end
                .bands
                .iter()
                .map(|b| format!("{:.0}:{}", b.center_hz, b.owner.as_deref().unwrap_or("shared")))
                .collect();
            let _ = writeln!(o, "  owner per third octave: {}", wrap(&owners.join(" "), 4));
        }
        for m in st.masking.iter().take(5) {
            let _ = writeln!(
                o,
                "  masking candidate: {} and {} in the {}, {:.0} % of the time, {:+.1} dB apart",
                m.stem_a, m.stem_b, m.range, m.overlap_pct, m.median_level_difference_db
            );
        }
        for duck in &st.ducking {
            let _ = writeln!(
                o,
                "  duck {} by {}: {} hits, depth {} dB ({} to {}), back in {} ms, not back {} ({})",
                duck.target,
                duck.trigger,
                duck.measured,
                n(duck.depth_db_median),
                n(duck.depth_db_p25),
                n(duck.depth_db_p75),
                n(duck.recovery_ms_median),
                duck.not_recovered,
                duck.method
            );
        }
    }

    if let Some(r) = &report.reference {
        let _ = writeln!(o, "\nREFERENCE   mix minus reference at the same loudness (gain {} dB)", signed(r.match_gain_db));
        let ranges: Vec<String> = r.ranges.iter().map(|x| format!("{} {}", x.name, signed(x.difference_db))).collect();
        let _ = writeln!(o, "  {}", wrap(&ranges.join(" | "), 2));
        let _ = writeln!(
            o,
            "  tilt {} dB per octave   loudness range {} LU   crest {} dB",
            signed(r.tilt_difference_db_per_octave),
            signed(r.loudness_range_difference_lu),
            signed(r.crest_factor_difference_db)
        );
    }
    o
}
