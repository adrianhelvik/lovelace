//! Say something and write it to a file, or a whole list of things.
//!
//! say <voice> <out.wav> <text...>
//! say <voice> <directory> --lines <file>, with a name, a tab and text on each line.

use std::{error::Error, fs, path::Path};

use lovelace_voice::live::{Line, Player};
use lovelace_voice::{Voice, LATENCY, SAMPLE_RATE};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [name, target, rest @ ..] = &args[..] else {
        return Err("usage: say <voice> <out.wav> <text...>".into());
    };
    let voice = Voice::named(name)?;
    if let [flag, list] = rest {
        if flag == "--lines" {
            fs::create_dir_all(target)?;
            for line in fs::read_to_string(list)?.lines() {
                if let Some((name, text)) = line.split_once('\t') {
                    say(voice, text, &Path::new(target).join(format!("{name}.wav")))?;
                }
            }
            return Ok(());
        }
    }
    let text = rest.join(" ");
    println!("{}", voice.ipa(&voice.read_text(&text)));
    say(voice, &text, Path::new(target))
}

fn say(voice: &Voice, text: &str, path: &Path) -> Result<(), Box<dyn Error>> {
    let line = Line::new(voice, &voice.read_text(text));
    let samples = line.spoken.samples() + LATENCY + SAMPLE_RATE as usize / 10;
    let mut player = Player::new(voice);
    player.load(line);
    player.speak(false);
    let mut audio = vec![0.0; samples];
    player.render(&mut audio);
    let bytes = (audio.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + audio.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(2 * SAMPLE_RATE).to_le_bytes());
    out.extend_from_slice(b"\x02\0\x10\0data");
    out.extend_from_slice(&bytes.to_le_bytes());
    for x in audio {
        out.extend_from_slice(&((x.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes());
    }
    Ok(fs::write(path, out)?)
}
