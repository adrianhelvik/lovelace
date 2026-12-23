//! Speak lines of IPA in a measured voice.
//! measured_voice <voice> <lines.tsv> <directory>, with a name, a tab and IPA on each line.

use std::{env, fs, path::Path, time::Instant};

use lovelace_vocal::synthesis::{render, Score, Segment, Syllable, Voice, SAMPLE_RATE};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    let [voice, lines, directory] = &args[..] else {
        return Err("usage: measured_voice <voice> <lines.tsv> <directory>".into());
    };
    fs::create_dir_all(directory)?;
    let (mut seconds, mut busy) = (0.0, 0.0);
    for line in fs::read_to_string(lines)?.lines() {
        let Some((name, ipa)) = line.split_once('\t') else {
            continue;
        };
        let score = Score {
            segments: vec![Segment::from(Syllable {
                ipa: ipa.into(),
                ..Syllable::default()
            })],
            voice: Voice {
                model: voice.clone(),
                ..Voice::default()
            },
            ..Score::default()
        };
        let start = Instant::now();
        let audio = render(&score).map_err(|why| format!("{name}: {why}"))?;
        busy += start.elapsed().as_secs_f64();
        seconds += audio.len() as f64 / f64::from(SAMPLE_RATE);
        write(&Path::new(directory).join(format!("{name}.wav")), &audio)?;
    }
    println!("{seconds:.1} s of speech in {busy:.2} s");
    Ok(())
}

fn write(path: &Path, audio: &[f32]) -> std::io::Result<()> {
    let bytes = (audio.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + audio.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(2 * SAMPLE_RATE).to_le_bytes());
    out.extend_from_slice(b"\x02\0\x10\0data");
    out.extend_from_slice(&bytes.to_le_bytes());
    for &x in audio {
        out.extend_from_slice(&((x.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes());
    }
    fs::write(path, out)
}
