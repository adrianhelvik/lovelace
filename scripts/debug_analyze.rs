//! Mix-truth song analysis CLI (sprint 585).
//!
//! Renders a `.lace` song (or reads a WAV) and reports the measurements needed to
//! judge mix quality: band energy vs a reference curve, loudness, stereo width,
//! and a bar-resolution arrangement time series — plus one-line verdict FLAGS.
//! `--json` emits the same data for agents to gate on.
//!
//! Usage:
//!   cargo run --bin debug_analyze -- song.lace [--json] [--section NAME] [--stems]
//!   cargo run --bin debug_analyze -- mix.wav  [--json]
//!
//! JSON schema (stable):
//!   {
//!     "sample_rate": f64, "channels": u, "stereo": bool, "bpm": f64,
//!     "loudness": { "rms_dbfs", "peak_dbfs", "crest_db" },
//!     "stereo_width": { "side_mid_db": f64|null },
//!     "centroid_mean_hz": f64,
//!     "bands": [ { "name", "low_hz", "high_hz", "rel_db", "ref_db", "dev_db",
//!                  "width_db": f64|null } ],
//!     "timeseries": [ { "bar", "rms_dbfs", "centroid_hz", "width_db": f64|null } ],
//!     "flags": [ { "code", "message" } ],
//!     "stems": [ { "track", "bands":[...], "rms_dbfs" } ]?,        // --stems
//!     "masking_hints": [ { "band", "track_a", "track_b", "overlap_db" } ]?  // --stems
//!   }

use lovelace::analysis::{analyze, Analysis, BandResult};
use lovelace::{render_to_samples_with_base, RenderConfig, DEFAULT_RNG_SEED};
use std::path::Path;

const SR: f64 = 44_100.0;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("Usage: {} <song.lace | file.wav> [--json] [--section NAME] [--stems]", args[0]);
        std::process::exit(1);
    }

    let input = &args[1];
    let mut json = false;
    let mut stems = false;
    let mut section: Option<String> = None;
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json = true,
            "--stems" => stems = true,
            "--section" if i + 1 < args.len() => {
                section = Some(args[i + 1].clone());
                i += 1;
            }
            other => {
                eprintln!("Unknown argument: {}", other);
                std::process::exit(1);
            }
        }
        i += 1;
    }

    let is_wav = Path::new(input).extension().map(|e| e.eq_ignore_ascii_case("wav")).unwrap_or(false);

    let (samples, channels, bpm, source, base_dir) = if is_wav {
        let (s, ch) = match read_wav(input) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("Error reading WAV {}: {}", input, e);
                std::process::exit(1);
            }
        };
        (s, ch, 120.0, String::new(), String::new())
    } else {
        let src = match std::fs::read_to_string(input) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("Error reading {}: {}", input, e);
                std::process::exit(1);
            }
        };
        let bpm = parse_bpm(&src).unwrap_or(120.0);
        let base = Path::new(input).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| ".".into());
        let render_src = match &section {
            Some(name) => rewrite_structure_single(&src, name),
            None => src.clone(),
        };
        let s = render_stereo(&render_src, &base);
        (s, 2usize, bpm, src, base)
    };

    let a = analyze(&samples, channels, SR, bpm);

    // --stems (only for .lace input).
    let stem_results = if stems && !is_wav {
        Some(analyze_stems(&source, &base_dir, bpm))
    } else {
        None
    };

    if json {
        print_json(&a, channels, bpm, section.as_deref(), stem_results.as_ref());
    } else {
        print_human(&a, input, channels, bpm, section.as_deref(), stem_results.as_ref());
    }
}

/// Render `.lace` source to interleaved stereo, extending to the full song tail.
fn render_stereo(source: &str, base_dir: &str) -> Vec<f32> {
    let cfg = RenderConfig {
        sample_rate: SR,
        duration_seconds: 1.0, // extended to full scheduled tail by render path
        channels: 2,
        rng_seed: Some(DEFAULT_RNG_SEED),
    };
    match render_to_samples_with_base(source, base_dir, &cfg) {
        Ok(s) => s.into_iter().map(|x| x.clamp(-1.0, 1.0)).collect(),
        Err(e) => {
            eprintln!("Error rendering: {}", e);
            std::process::exit(1);
        }
    }
}

fn parse_bpm(src: &str) -> Option<f64> {
    for line in src.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("const BPM") {
            return rest.trim_start_matches([' ', '=']).trim().parse().ok();
        }
    }
    None
}

/// Rewrite the `structure { ... }` block to reference a single section (used by
/// `--section`). This reuses the real render machinery — the runtime schedules
/// only the named section. Falls back to the original source if no structure
/// block is present.
fn rewrite_structure_single(src: &str, section: &str) -> String {
    if let (Some(open), Some(_)) = (src.find("structure"), src.find("structure").and_then(|s| src[s..].find('}'))) {
        let brace = src[open..].find('{').map(|b| open + b);
        let close = src[open..].find('}').map(|c| open + c);
        if let (Some(b), Some(c)) = (brace, close) {
            let mut out = String::with_capacity(src.len());
            out.push_str(&src[..b + 1]);
            out.push(' ');
            out.push_str(section);
            out.push(' ');
            out.push_str(&src[c..]);
            return out;
        }
    }
    eprintln!("warning: no structure block found; rendering full song for --section");
    src.to_string()
}

// ---- Stems ------------------------------------------------------------------

struct StemResult {
    track: String,
    bands: Vec<(String, f64)>, // (band name, rel_db)
    rms_dbfs: f64,
}

struct MaskingHint {
    band: String,
    track_a: String,
    track_b: String,
    overlap_db: f64,
}

/// Solo each track in turn (keep only its summand in the section) and profile it.
fn analyze_stems(source: &str, base_dir: &str, bpm: f64) -> (Vec<StemResult>, Vec<MaskingHint>) {
    let tracks = section_track_names(source);
    let mut results = Vec::new();
    for t in &tracks {
        let solo_src = rewrite_section_keep_track(source, t);
        let s = render_stereo(&solo_src, base_dir);
        let a = analyze(&s, 2, SR, bpm);
        let bands = a.bands.iter().map(|b| (b.name.to_string(), b.rel_db)).collect();
        results.push(StemResult { track: t.clone(), bands, rms_dbfs: a.rms_dbfs });
    }

    // Masking hint: within 250 Hz–2 kHz bands, two tracks whose energy overlaps
    // (both present, rel_db within 3 dB) contend for the same space. Honest and
    // simple: it flags contention, not proven masking.
    let mut hints = Vec::new();
    let mid_bands = ["mid250-500", "himid500-2k"];
    for band in mid_bands {
        for a in 0..results.len() {
            for b in (a + 1)..results.len() {
                let ea = band_rel(&results[a], band);
                let eb = band_rel(&results[b], band);
                if let (Some(ea), Some(eb)) = (ea, eb) {
                    // Both present (above −12 dB rel) and within 3 dB of each other.
                    if ea > -12.0 && eb > -12.0 && (ea - eb).abs() <= 3.0 {
                        hints.push(MaskingHint {
                            band: band.to_string(),
                            track_a: results[a].track.clone(),
                            track_b: results[b].track.clone(),
                            overlap_db: (ea - eb).abs(),
                        });
                    }
                }
            }
        }
    }
    (results, hints)
}

fn band_rel(s: &StemResult, band: &str) -> Option<f64> {
    s.bands.iter().find(|(n, _)| n == band).map(|(_, v)| *v)
}

/// Collect the track identifiers (e.g. `t_1`, `t_3_0`) referenced in the section.
fn section_track_names(src: &str) -> Vec<String> {
    let mut names = Vec::new();
    if let Some((body, _, _)) = find_section_body(src) {
        for line in body.lines() {
            let trimmed = line.trim().trim_start_matches("+ ").trim();
            // token up to ':' or whitespace
            let tok: String = trimmed
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if tok.starts_with("t_") && !names.contains(&tok) {
                names.push(tok);
            }
        }
    }
    names
}

/// Return (section body, body_start_idx, body_end_idx) for the first `section`.
fn find_section_body(src: &str) -> Option<(String, usize, usize)> {
    let kw = src.find("section ")?;
    let brace = src[kw..].find('{').map(|b| kw + b)?;
    // find matching close brace
    let mut depth = 0usize;
    let bytes = src.as_bytes();
    let mut idx = brace;
    while idx < bytes.len() {
        match bytes[idx] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((src[brace + 1..idx].to_string(), brace + 1, idx));
                }
            }
            _ => {}
        }
        idx += 1;
    }
    None
}

/// Rewrite the first section to keep only the summand for `track`.
fn rewrite_section_keep_track(src: &str, track: &str) -> String {
    if let Some((body, start, end)) = find_section_body(src) {
        let kept: Vec<String> = body
            .lines()
            .filter(|line| {
                let trimmed = line.trim().trim_start_matches("+ ").trim();
                let tok: String = trimmed
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                tok == track
            })
            .map(|line| {
                // strip a leading "+ " so the sole summand parses.
                let t = line.trim_start();
                let t = t.strip_prefix("+ ").unwrap_or(t);
                format!("  {}", t)
            })
            .collect();
        let new_body = format!("\n{}\n", kept.join("\n"));
        let mut out = String::with_capacity(src.len());
        out.push_str(&src[..start]);
        out.push_str(&new_body);
        out.push_str(&src[end..]);
        return out;
    }
    src.to_string()
}

// ---- WAV reader (16-bit PCM + 32-bit float) ---------------------------------

fn read_wav(path: &str) -> Result<(Vec<f32>, usize), String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("not a RIFF/WAVE file".into());
    }
    let mut pos = 12;
    let mut fmt: Option<(u16, u16, u16)> = None; // (audio_format, channels, bits)
    let mut data: Option<(usize, usize)> = None; // (start, len)
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let sz = u32::from_le_bytes([bytes[pos + 4], bytes[pos + 5], bytes[pos + 6], bytes[pos + 7]]) as usize;
        let body = pos + 8;
        if id == b"fmt " && body + 16 <= bytes.len() {
            let af = u16::from_le_bytes([bytes[body], bytes[body + 1]]);
            let ch = u16::from_le_bytes([bytes[body + 2], bytes[body + 3]]);
            let bits = u16::from_le_bytes([bytes[body + 14], bytes[body + 15]]);
            fmt = Some((af, ch, bits));
        } else if id == b"data" {
            data = Some((body, sz.min(bytes.len().saturating_sub(body))));
        }
        pos = body + sz + (sz & 1); // chunks are word-aligned
    }
    let (af, ch, bits) = fmt.ok_or("missing fmt chunk")?;
    let (start, len) = data.ok_or("missing data chunk")?;
    let ch = ch.max(1) as usize;
    let raw = &bytes[start..start + len];
    let samples: Vec<f32> = match (af, bits) {
        (1, 16) => raw
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
            .collect(),
        (3, 32) => raw
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect(),
        (1, 24) => raw
            .chunks_exact(3)
            .map(|b| {
                let v = ((b[2] as i32) << 16) | ((b[1] as i32) << 8) | (b[0] as i32);
                let v = (v << 8) >> 8; // sign-extend 24→32
                v as f32 / 8_388_608.0
            })
            .collect(),
        _ => return Err(format!("unsupported WAV format (fmt={}, bits={})", af, bits)),
    };
    Ok((samples, ch))
}

// ---- Output -----------------------------------------------------------------

fn print_human(
    a: &Analysis,
    input: &str,
    channels: usize,
    bpm: f64,
    section: Option<&str>,
    stems: Option<&(Vec<StemResult>, Vec<MaskingHint>)>,
) {
    println!();
    println!("{}", "=".repeat(72));
    print!("SONG ANALYSIS: {}", input);
    if let Some(s) = section {
        print!("  [section: {}]", s);
    }
    println!();
    println!("{}", "=".repeat(72));
    println!(
        "  {} render @ {:.0} Hz, {:.0} BPM",
        if a.stereo { "stereo" } else { "mono" },
        SR,
        bpm
    );
    let _ = channels;

    println!();
    println!("LOUDNESS");
    println!("  RMS   {:>7.1} dBFS", a.rms_dbfs);
    println!("  Peak  {:>7.1} dBFS", a.peak_dbfs);
    println!("  Crest {:>7.1} dB", a.crest_db);
    match a.side_mid_db {
        Some(sm) => println!("  Side/Mid {:>4.1} dB", sm),
        None => println!("  Side/Mid  n/a (mono render)"),
    }
    println!("  Spectral centroid (mean) {:.0} Hz", a.centroid_mean_hz);

    println!();
    println!("BAND ENERGY (relative to total)  vs electronic reference");
    println!(
        "  {:<12} {:>8} {:>8} {:>8}  {:>8}",
        "band", "rel dB", "ref dB", "dev dB", "width dB"
    );
    println!("  {}", "-".repeat(52));
    for b in &a.bands {
        let width = match b.width_db {
            Some(w) => format!("{:>8.1}", w),
            None => format!("{:>8}", "n/a"),
        };
        let mark = if b.dev_db < -b_tol(b) { " <" } else { "" };
        println!(
            "  {:<12} {:>8.1} {:>8.1} {:>+8.1}  {}{}",
            b.name, b.rel_db, b.ref_db, b.dev_db, width, mark
        );
    }

    println!();
    println!("FLAGS");
    if a.flags.is_empty() {
        println!("  (none fired — flags catch bad, they do not certify good)");
    } else {
        for f in &a.flags {
            println!("  [{}] {}", f.code, f.message);
        }
    }

    if let Some((results, hints)) = stems {
        println!();
        println!("STEMS (per-track band profile, rel dB)");
        print!("  {:<8}", "track");
        for b in &a.bands {
            print!(" {:>7}", short_band(b.name));
        }
        println!("   RMS");
        println!("  {}", "-".repeat(8 + a.bands.len() * 8 + 8));
        for s in results {
            print!("  {:<8}", s.track);
            for (_, v) in &s.bands {
                print!(" {:>7.1}", v);
            }
            println!("  {:>5.1}", s.rms_dbfs);
        }
        println!();
        println!("MASKING HINTS (250 Hz–2 kHz contention)");
        if hints.is_empty() {
            println!("  (none)");
        } else {
            for h in hints {
                println!(
                    "  {} vs {} overlap {:.1} dB in {}",
                    h.track_a, h.track_b, h.overlap_db, h.band
                );
            }
        }
    }

    println!();
    println!("{}", "=".repeat(72));
    println!();
}

fn b_tol(_b: &BandResult) -> f64 {
    3.0 // matches BANDS tol_db; kept local to avoid re-exporting the const
}

fn short_band(name: &str) -> &str {
    match name {
        "bass60-120" => "bass",
        "mid250-500" => "mid",
        "himid500-2k" => "himid",
        "brilliance" => "brill",
        "presence" => "presen",
        other => other,
    }
}

fn print_json(
    a: &Analysis,
    channels: usize,
    bpm: f64,
    section: Option<&str>,
    stems: Option<&(Vec<StemResult>, Vec<MaskingHint>)>,
) {
    let opt = |v: Option<f64>| v.map(|x| format!("{:.4}", x)).unwrap_or_else(|| "null".into());

    let bands: Vec<String> = a
        .bands
        .iter()
        .map(|b| {
            format!(
                "{{\"name\":\"{}\",\"low_hz\":{},\"high_hz\":{},\"rel_db\":{:.4},\"ref_db\":{:.4},\"dev_db\":{:.4},\"width_db\":{}}}",
                b.name, b.low, b.high, b.rel_db, b.ref_db, b.dev_db, opt(b.width_db)
            )
        })
        .collect();

    let ts: Vec<String> = a
        .timeseries
        .iter()
        .map(|t| {
            format!(
                "{{\"bar\":{},\"rms_dbfs\":{:.4},\"centroid_hz\":{:.2},\"width_db\":{}}}",
                t.bar, t.rms_dbfs, t.centroid_hz, opt(t.width_db)
            )
        })
        .collect();

    let flags: Vec<String> = a
        .flags
        .iter()
        .map(|f| format!("{{\"code\":\"{}\",\"message\":{}}}", f.code, json_str(&f.message)))
        .collect();

    let mut out = String::new();
    out.push('{');
    out.push_str(&format!("\"sample_rate\":{},\"channels\":{},\"stereo\":{},\"bpm\":{},", SR, channels, a.stereo, bpm));
    if let Some(s) = section {
        out.push_str(&format!("\"section\":{},", json_str(s)));
    }
    out.push_str(&format!(
        "\"loudness\":{{\"rms_dbfs\":{:.4},\"peak_dbfs\":{:.4},\"crest_db\":{:.4}}},",
        a.rms_dbfs, a.peak_dbfs, a.crest_db
    ));
    out.push_str(&format!("\"stereo_width\":{{\"side_mid_db\":{}}},", opt(a.side_mid_db)));
    out.push_str(&format!("\"centroid_mean_hz\":{:.4},", a.centroid_mean_hz));
    out.push_str(&format!("\"bands\":[{}],", bands.join(",")));
    out.push_str(&format!("\"timeseries\":[{}],", ts.join(",")));
    out.push_str(&format!("\"flags\":[{}]", flags.join(",")));

    if let Some((results, hints)) = stems {
        let stem_json: Vec<String> = results
            .iter()
            .map(|s| {
                let b: Vec<String> = s
                    .bands
                    .iter()
                    .map(|(n, v)| format!("{{\"name\":\"{}\",\"rel_db\":{:.4}}}", n, v))
                    .collect();
                format!("{{\"track\":\"{}\",\"rms_dbfs\":{:.4},\"bands\":[{}]}}", s.track, s.rms_dbfs, b.join(","))
            })
            .collect();
        let hint_json: Vec<String> = hints
            .iter()
            .map(|h| {
                format!(
                    "{{\"band\":\"{}\",\"track_a\":\"{}\",\"track_b\":\"{}\",\"overlap_db\":{:.4}}}",
                    h.band, h.track_a, h.track_b, h.overlap_db
                )
            })
            .collect();
        out.push_str(&format!(",\"stems\":[{}]", stem_json.join(",")));
        out.push_str(&format!(",\"masking_hints\":[{}]", hint_json.join(",")));
    }

    out.push('}');
    println!("{}", out);
}

fn json_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}
