//! Standard MIDI File (format 1) export of the DAW session.
//!
//! One "conductor" track carries tempo + time signature; each session track
//! becomes its own MIDI track on its own channel (clamped to 0..15). Notes are
//! placed on the absolute timeline (clip start + note start), clamped to the
//! clip's span — the same shape that plays. Per-note velocity (0..1) maps to
//! 1..127. Muted clips are skipped; track mute/solo are mixer state, not data,
//! so they don't affect the export.

use crate::session::Session;

/// Ticks per quarter note. 480 divides cleanly by 2/3/4/5/6/8 — plenty of
/// resolution for the 1/64-note grid the DAW edits at.
const TPQN: u32 = 480;

pub fn session_to_smf(session: &Session) -> Vec<u8> {
    let beats_per_bar = session.time_signature.0 as f64;
    let mut out = Vec::new();

    // ---- header chunk ----
    out.extend_from_slice(b"MThd");
    out.extend_from_slice(&6u32.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes()); // format 1 (multi-track)
    out.extend_from_slice(&((session.tracks.len() as u16) + 1).to_be_bytes());
    out.extend_from_slice(&(TPQN as u16).to_be_bytes());

    // ---- conductor track: tempo, time signature, name ----
    {
        let mut ev = Vec::new();
        push_vlq(&mut ev, 0);
        ev.extend_from_slice(&[0xFF, 0x51, 0x03]);
        let us_per_quarter = (60_000_000.0 / session.bpm.max(1.0)).round() as u32;
        ev.extend_from_slice(&us_per_quarter.to_be_bytes()[1..4]); // 24-bit big-endian
        push_vlq(&mut ev, 0);
        ev.extend_from_slice(&[
            0xFF,
            0x58,
            0x04,
            session.time_signature.0,
            denominator_power_of_two(session.time_signature.1),
            24, // MIDI clocks per metronome click
            8,  // 32nd-notes per quarter note
        ]);
        push_meta_text(&mut ev, 0x03, "Lovelace DAW");
        push_end_of_track(&mut ev);
        push_chunk(&mut out, b"MTrk", &ev);
    }

    // ---- one MIDI track per session track ----
    for (i, track) in session.tracks.iter().enumerate() {
        let channel = (i as u8) & 0x0F;
        // (tick, is_note_on, key, velocity)
        let mut raw: Vec<(u32, bool, u8, u8)> = Vec::new();
        for clip in &track.clips {
            if clip.muted {
                continue;
            }
            let clip_start = clip.start_bars * beats_per_bar;
            let clip_end = (clip.start_bars + clip.length_bars) * beats_per_bar;
            for n in &clip.notes {
                let start = clip_start + n.start_beats.max(0.0);
                let end = (start + n.length_beats).min(clip_end);
                if end <= start + 1e-9 {
                    continue;
                }
                let on = (start * TPQN as f64).round() as u32;
                let off = ((end * TPQN as f64).round() as u32).max(on + 1);
                let key = n.pitch.min(127);
                let vel = ((n.velocity.clamp(0.0, 1.0) * 127.0).round() as i32).clamp(1, 127) as u8;
                raw.push((on, true, key, vel));
                raw.push((off, false, key, 0));
            }
        }
        // Sort by tick; at the same tick put note-offs before note-ons so a
        // re-trigger of the same key reads correctly. (false < true)
        raw.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));

        let mut ev = Vec::new();
        push_vlq(&mut ev, 0);
        let name = if track.name.is_empty() {
            format!("Track {}", i + 1)
        } else {
            track.name.clone()
        };
        ev.push(0xFF);
        ev.push(0x03);
        push_vlq(&mut ev, name.len() as u32);
        ev.extend_from_slice(name.as_bytes());

        let mut last = 0u32;
        for (tick, is_on, key, vel) in raw {
            push_vlq(&mut ev, tick - last);
            last = tick;
            ev.push(if is_on { 0x90 | channel } else { 0x80 | channel });
            ev.push(key);
            ev.push(vel);
        }
        push_end_of_track(&mut ev);
        push_chunk(&mut out, b"MTrk", &ev);
    }

    out
}

fn push_chunk(out: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(id);
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(body);
}

fn push_end_of_track(ev: &mut Vec<u8>) {
    push_vlq(ev, 0);
    ev.extend_from_slice(&[0xFF, 0x2F, 0x00]);
}

fn push_meta_text(ev: &mut Vec<u8>, kind: u8, text: &str) {
    push_vlq(ev, 0);
    ev.push(0xFF);
    ev.push(kind);
    push_vlq(ev, text.len() as u32);
    ev.extend_from_slice(text.as_bytes());
}

/// `4 -> 2`, `8 -> 3`, `16 -> 4`, `2 -> 1`, `1 -> 0` (the SMF time-signature
/// "denominator" field is stored as a power of two).
fn denominator_power_of_two(mut d: u8) -> u8 {
    d = d.max(1);
    let mut p = 0u8;
    while d > 1 {
        d >>= 1;
        p += 1;
    }
    p
}

/// Append `value` as a MIDI variable-length quantity (7 bits/byte, big-endian,
/// high bit set on every byte but the last).
fn push_vlq(out: &mut Vec<u8>, mut value: u32) {
    let mut bytes = [0u8; 5];
    let mut i = 0usize;
    bytes[0] = (value & 0x7F) as u8;
    value >>= 7;
    while value > 0 {
        i += 1;
        bytes[i] = ((value & 0x7F) as u8) | 0x80;
        value >>= 7;
    }
    for j in (0..=i).rev() {
        out.push(bytes[j]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{Clip, Note, Session, Track};

    fn vlq(bytes: &[u8], pos: &mut usize) -> u32 {
        let mut v = 0u32;
        loop {
            let b = bytes[*pos];
            *pos += 1;
            v = (v << 7) | (b & 0x7F) as u32;
            if b & 0x80 == 0 {
                break;
            }
        }
        v
    }

    /// Walk an SMF and return (format, ntrks_declared, division, total note-on
    /// events with velocity > 0).
    fn parse_smf(data: &[u8]) -> (u16, u16, u16, usize) {
        assert_eq!(&data[0..4], b"MThd", "missing MThd");
        let hlen = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
        assert_eq!(hlen, 6);
        let format = u16::from_be_bytes([data[8], data[9]]);
        let ntrks = u16::from_be_bytes([data[10], data[11]]);
        let division = u16::from_be_bytes([data[12], data[13]]);
        let mut pos = 14usize;
        let mut note_ons = 0usize;
        let mut chunk_count = 0u16;
        while pos < data.len() {
            assert_eq!(&data[pos..pos + 4], b"MTrk", "expected MTrk at {pos}");
            let len = u32::from_be_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]]) as usize;
            let body_start = pos + 8;
            let body_end = body_start + len;
            assert!(body_end <= data.len(), "track chunk overruns file");
            chunk_count += 1;
            // Walk events with running status.
            let mut p = body_start;
            let mut running: u8 = 0;
            while p < body_end {
                let _delta = vlq(data, &mut p);
                let mut status = data[p];
                if status < 0x80 {
                    status = running; // running status: reuse last
                } else {
                    p += 1;
                    if status < 0xF0 {
                        running = status;
                    }
                }
                match status & 0xF0 {
                    0x80 => {
                        p += 2; // note off: key, vel
                    }
                    0x90 => {
                        let _key = data[p];
                        let vel = data[p + 1];
                        p += 2;
                        if vel > 0 {
                            note_ons += 1;
                        }
                    }
                    0xA0 | 0xB0 | 0xE0 => p += 2,
                    0xC0 | 0xD0 => p += 1,
                    0xF0 => {
                        if status == 0xFF {
                            let _kind = data[p];
                            p += 1;
                            let mlen = vlq(data, &mut p) as usize;
                            p += mlen;
                        } else {
                            // sysex etc. — length-prefixed
                            let slen = vlq(data, &mut p) as usize;
                            p += slen;
                        }
                    }
                    _ => panic!("unknown status byte {status:#04x} at {p}"),
                }
            }
            assert_eq!(p, body_end, "event stream didn't end exactly at chunk end");
            pos = body_end;
        }
        assert_eq!(chunk_count, ntrks, "MTrk count vs header ntrks");
        (format, ntrks, division, note_ons)
    }

    fn sample_session() -> Session {
        Session {
            bpm: 128.0,
            time_signature: (4, 4),
            master_volume: 1.0,
            tracks: vec![
                Track {
                    id: 1,
                    name: "lead".into(),
                    instrument: "saw(@pitch)".into(),
                    muted: false,
                    solo: false,
                    volume: 1.0,
                    pan: 0.0,
                    transpose: 0,
                    effects: vec![],
                    clips: vec![Clip {
                        id: 1,
                        start_bars: 0.0,
                        length_bars: 1.0,
                        name: None,
                        muted: false,
                        notes: vec![
                            Note { pitch: 60, start_beats: 0.0, length_beats: 1.0, velocity: 0.8 },
                            Note { pitch: 64, start_beats: 1.0, length_beats: 0.5, velocity: 1.0 },
                            Note { pitch: 67, start_beats: 2.0, length_beats: 2.0, velocity: 0.25 },
                        ],
                    }],
                },
                Track {
                    id: 2,
                    name: "bass".into(),
                    instrument: "sine(@pitch)".into(),
                    muted: false,
                    solo: false,
                    volume: 1.0,
                    pan: 0.0,
                    transpose: 0,
                    effects: vec![],
                    clips: vec![
                        Clip {
                            id: 2,
                            start_bars: 0.0,
                            length_bars: 1.0,
                            name: None,
                            muted: false,
                            notes: vec![Note { pitch: 36, start_beats: 0.0, length_beats: 4.0, velocity: 0.9 }],
                        },
                        Clip {
                            id: 3,
                            start_bars: 1.0,
                            length_bars: 1.0,
                            name: None,
                            muted: true, // muted clip → its note must be skipped
                            notes: vec![Note { pitch: 38, start_beats: 0.0, length_beats: 4.0, velocity: 0.9 }],
                        },
                    ],
                },
            ],
        }
    }

    #[test]
    fn exports_a_well_formed_format1_file() {
        let smf = session_to_smf(&sample_session());
        let (format, ntrks, division, note_ons) = parse_smf(&smf);
        assert_eq!(format, 1);
        assert_eq!(ntrks, 3); // conductor + 2 tracks
        assert_eq!(division, TPQN as u16);
        // 3 lead notes + 1 bass note (the muted clip's note is dropped) = 4
        assert_eq!(note_ons, 4);
    }

    #[test]
    fn note_timing_and_velocity_land_on_ticks() {
        // One track, one clip at bar 2 (= beat 8 in 4/4), one note at beat 0.5
        // within the clip, length 0.5 beats, velocity 0.5.
        let session = Session {
            bpm: 120.0,
            time_signature: (4, 4),
            master_volume: 1.0,
            tracks: vec![Track {
                id: 1,
                name: "t".into(),
                instrument: "sine(@pitch)".into(),
                muted: false,
                solo: false,
                volume: 1.0,
                pan: 0.0,
                transpose: 0,
                effects: vec![],
                clips: vec![Clip {
                    id: 1,
                    start_bars: 2.0,
                    length_bars: 1.0,
                    name: None,
                    muted: false,
                    notes: vec![Note { pitch: 69, start_beats: 0.5, length_beats: 0.5, velocity: 0.5 }],
                }],
            }],
        };
        let smf = session_to_smf(&session);
        // Locate the second MTrk (the track, not the conductor).
        let mut pos = 14usize;
        // skip conductor track
        let clen = u32::from_be_bytes([smf[pos + 4], smf[pos + 5], smf[pos + 6], smf[pos + 7]]) as usize;
        pos += 8 + clen;
        assert_eq!(&smf[pos..pos + 4], b"MTrk");
        let len = u32::from_be_bytes([smf[pos + 4], smf[pos + 5], smf[pos + 6], smf[pos + 7]]) as usize;
        let mut p = pos + 8;
        let end = p + len;
        // First event: delta 0, FF 03 (track name) — skip it.
        let _d0 = vlq(&smf, &mut p);
        assert_eq!(smf[p], 0xFF);
        assert_eq!(smf[p + 1], 0x03);
        p += 2;
        let nlen = vlq(&smf, &mut p) as usize;
        p += nlen;
        // Next: delta = note-on tick. Clip at beat 8 + note at beat 0.5 = beat
        // 8.5 → 8.5 * 480 = 4080 ticks.
        let on_delta = vlq(&smf, &mut p);
        assert_eq!(on_delta, 4080, "note-on tick");
        assert_eq!(smf[p] & 0xF0, 0x90, "note-on status");
        assert_eq!(smf[p + 1], 69, "key");
        assert_eq!(smf[p + 2], (0.5_f32 * 127.0).round() as u8, "velocity ≈ 64");
        p += 3;
        // Then: delta to note-off = 0.5 beats = 240 ticks.
        let off_delta = vlq(&smf, &mut p);
        assert_eq!(off_delta, 240, "note-off delta");
        assert_eq!(smf[p] & 0xF0, 0x80, "note-off status");
        let _ = end;
    }

    #[test]
    fn empty_session_still_valid() {
        let session = Session {
            bpm: 120.0,
            time_signature: (3, 4),
            master_volume: 1.0,
            tracks: vec![],
        };
        let smf = session_to_smf(&session);
        let (format, ntrks, _div, note_ons) = parse_smf(&smf);
        assert_eq!(format, 1);
        assert_eq!(ntrks, 1); // just the conductor
        assert_eq!(note_ons, 0);
    }

    #[test]
    fn vlq_round_numbers() {
        let mut v = Vec::new();
        push_vlq(&mut v, 0);
        assert_eq!(v, vec![0x00]);
        v.clear();
        push_vlq(&mut v, 127);
        assert_eq!(v, vec![0x7F]);
        v.clear();
        push_vlq(&mut v, 128);
        assert_eq!(v, vec![0x81, 0x00]);
        v.clear();
        push_vlq(&mut v, 0x3FFF);
        assert_eq!(v, vec![0xFF, 0x7F]);
        v.clear();
        push_vlq(&mut v, 0x4000);
        assert_eq!(v, vec![0x81, 0x80, 0x00]);
    }

    #[test]
    fn denominator_power_of_two_maps() {
        assert_eq!(denominator_power_of_two(1), 0);
        assert_eq!(denominator_power_of_two(2), 1);
        assert_eq!(denominator_power_of_two(4), 2);
        assert_eq!(denominator_power_of_two(8), 3);
        assert_eq!(denominator_power_of_two(16), 4);
    }
}
