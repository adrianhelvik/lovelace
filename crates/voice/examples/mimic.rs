//! Copy a voice from a 24 kHz mono WAV file, frame by frame, as the live
//! mirror does. Nothing of the recording itself is in the result.
//!
//! mimic <in.wav> <out.wav> [semitones] [size]

use std::{error::Error, fs, path::Path};

use lovelace_voice::{between, Colour, Ear, Palette, Throat, HOP, LAG, LATENCY, SAMPLE_RATE};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, output, rest @ ..] = &args[..] else {
        return Err("usage: mimic <in.wav> <out.wav> [semitones] [size]".into());
    };
    let number = |i: usize, usual: f32| rest.get(i).map_or(Ok(usual), |x| x.parse());
    let (shift, size) = (number(0, 0.0)?, number(1, 1.0)?);
    let mut audio = read(Path::new(input))?;
    let length = audio.len();
    audio.resize(length + LAG + HOP, 0.0);
    // Judge the level of the voice before copying it.
    let mut ear = Ear::new(100.0);
    ear.hear(&audio, |_| ());
    let mut shapes = Vec::new();
    ear.hear(&audio, |shape| shapes.push(shape));
    let shapes = &shapes[(LAG / HOP - 1).min(shapes.len() - 1)..];
    let palette = Palette::default();
    let colour = Colour {
        size,
        ..Colour::default()
    };
    let mut copy = vec![0.0; length + LATENCY];
    Throat::new().render(&mut copy, |sample| {
        let shape = between(shapes, sample);
        let hz = 100.0 * (shape.pitch + shift / 12.0).exp2();
        palette.mix(&shape, &colour, hz, -14.0)
    });
    write(Path::new(output), &copy[LATENCY..])
}

fn read(path: &Path) -> Result<Vec<f32>, Box<dyn Error>> {
    let bytes = fs::read(path)?;
    let word = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    };
    let (mut at, mut format) = (12, None);
    while let (Some(id), Some(size)) = (bytes.get(at..at + 4), word(at + 4)) {
        let body = bytes.get(at + 8..(at + 8 + size as usize).min(bytes.len()));
        match (id, body) {
            (b"fmt ", Some(b)) if b.len() >= 16 => {
                format = Some((
                    b[0],
                    b[2],
                    u32::from_le_bytes([b[4], b[5], b[6], b[7]]),
                    b[14],
                ));
            }
            (b"data", Some(b)) => {
                return match format {
                    Some((1, 1, SAMPLE_RATE, 16)) => Ok(b
                        .chunks_exact(2)
                        .map(|x| f32::from(i16::from_le_bytes([x[0], x[1]])) / 32_768.0)
                        .collect()),
                    _ => Err("use a mono WAV file with 16 bits at 24 kHz".into()),
                };
            }
            _ => {}
        }
        at += 8 + size as usize + (size as usize & 1);
    }
    Err("this is not a WAV file".into())
}

fn write(path: &Path, audio: &[f32]) -> Result<(), Box<dyn Error>> {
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
