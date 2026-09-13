//! Standard MIDI File (format 1) export of the DAW session.
//!
//! One "conductor" track carries tempo + time signature; each session track
//! becomes its own MIDI track on its own channel (clamped to 0..15). Notes are
//! placed on the absolute timeline (clip start + note start), clamped to the
//! clip's span — the same shape that plays. Per-note velocity (0..1) maps to
//! 1..127. Muted clips are skipped; track mute/solo are mixer state, not data,
//! so they don't affect the export.

use crate::session::{clip_note_events, Session, Track};

/// Ticks per quarter note. 480 divides cleanly by 2/3/4/5/6/8 — plenty of
/// resolution for the 1/64-note grid the DAW edits at.
const TPQN: u32 = 480;

pub fn session_to_smf(session: &Session) -> Vec<u8> {
    let beats_per_bar = session.time_signature.0 as f64;
    let mut out = Vec::new();

    // Group (folder) tracks carry no notes — they're skipped so the SMF only
    // contains real instrument tracks (plus the conductor track).
    let tracks: Vec<&Track> = session.tracks.iter().filter(|t| !t.is_group).collect();

    // ---- header chunk ----
    out.extend_from_slice(b"MThd");
    out.extend_from_slice(&6u32.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes()); // format 1 (multi-track)
    out.extend_from_slice(&((tracks.len() as u16) + 1).to_be_bytes());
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

    // ---- one MIDI track per (non-folder) session track ----
    for (i, track) in tracks.iter().enumerate() {
        let channel = (i as u8) & 0x0F;
        // (tick, is_note_on, key, velocity)
        let mut raw: Vec<(u32, bool, u8, u8)> = Vec::new();
        for clip in &track.clips {
            if clip.muted {
                continue;
            }
            let clip_start = clip.start_bars * beats_per_bar;
            // `clip_note_events` already applies the per-clip transpose, loop
            // expansion, and clamping to the clip span.
            for (rel_start, len, key, vel01) in clip_note_events(clip, beats_per_bar) {
                let start = clip_start + rel_start;
                let end = start + len;
                let on = (start * TPQN as f64).round() as u32;
                let off = ((end * TPQN as f64).round() as u32).max(on + 1);
                let vel = ((vel01.clamp(0.0, 1.0) * 127.0).round() as i32).clamp(1, 127) as u8;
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

// ---------------------------------------------------------------------------
// Import: parse a Standard MIDI File into a Session.
// ---------------------------------------------------------------------------

/// A byte cursor with bounds-checked reads — keeps the parser tidy and never
/// panics on a malformed file.
struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }
    fn u8(&mut self) -> Result<u8, String> {
        let b = *self.data.get(self.pos).ok_or("unexpected end of MIDI file")?;
        self.pos += 1;
        Ok(b)
    }
    fn bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.remaining() < n {
            return Err("unexpected end of MIDI file".into());
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    fn u16(&mut self) -> Result<u16, String> {
        let b = self.bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, String> {
        let b = self.bytes(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn vlq(&mut self) -> Result<u32, String> {
        let mut v: u32 = 0;
        for _ in 0..4 {
            let b = self.u8()?;
            v = (v << 7) | (b & 0x7F) as u32;
            if b & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err("malformed variable-length quantity".into())
    }
}

struct ImportTrack {
    name: Option<String>,
    /// (start_tick, length_ticks, key, velocity 0..127)
    notes: Vec<(u32, u32, u8, u8)>,
}

const DEFAULT_INSTRUMENTS: [&str; 5] = [
    "sine(@pitch) -> adsr(0.01, 0.1, 0.7, 0.2)",
    "saw(@pitch) -> lpf(800, 0.5) -> adsr(0.01, 0.2, 0.6, 0.3)",
    "square(@pitch) -> lpf(1500, 0.4) -> adsr(0.005, 0.15, 0.5, 0.25)",
    "triangle(@pitch) -> adsr(0.05, 0.3, 0.4, 0.4)",
    "saw(@pitch) -> lpf(2000, 0.7) -> drive(0.3) -> adsr(0.01, 0.2, 0.5, 0.3)",
];

pub fn smf_to_session(data: &[u8]) -> Result<crate::session::Session, String> {
    use crate::session::{Clip, Note, Session, Track};

    let mut c = Cursor::new(data);
    if c.bytes(4)? != b"MThd" {
        return Err("not a MIDI file (missing MThd header)".into());
    }
    let header_len = c.u32()?;
    if header_len < 6 {
        return Err("invalid MIDI header".into());
    }
    let _format = c.u16()?;
    let ntrks = c.u16()? as usize;
    let division_raw = c.u16()?;
    if division_raw & 0x8000 != 0 {
        return Err("SMPTE-timed MIDI files are not supported".into());
    }
    let division = (division_raw & 0x7FFF).max(1) as f64; // ticks per quarter note
    // Skip any extra header bytes.
    if header_len > 6 {
        c.bytes(header_len as usize - 6)?;
    }

    // First tempo / time signature wins (the session is single-tempo).
    let mut us_per_quarter: u32 = 500_000; // 120 bpm
    let mut tempo_seen = false;
    let mut ts_num: u8 = 4;
    let mut ts_den: u8 = 4;
    let mut ts_seen = false;
    let mut tracks: Vec<ImportTrack> = Vec::new();

    for _ in 0..ntrks {
        if c.remaining() < 8 {
            break; // truncated file — keep what we parsed
        }
        let id = c.bytes(4)?;
        let chunk_len = c.u32()? as usize;
        if id != b"MTrk" {
            // Unknown chunk — skip it.
            c.bytes(chunk_len.min(c.remaining()))?;
            continue;
        }
        let body = c.bytes(chunk_len.min(c.remaining()))?;
        let mut tc = Cursor::new(body);
        let mut tick: u32 = 0;
        let mut running: u8 = 0;
        let mut name: Option<String> = None;
        // active note-ons: (channel, key) -> (start_tick, velocity)
        let mut active: std::collections::HashMap<(u8, u8), (u32, u8)> =
            std::collections::HashMap::new();
        let mut notes: Vec<(u32, u32, u8, u8)> = Vec::new();
        let mut ended = false;
        while tc.remaining() > 0 && !ended {
            tick = tick.wrapping_add(tc.vlq()?);
            let mut status = tc.u8()?;
            if status < 0x80 {
                // running status: this byte is actually data
                tc.pos -= 1;
                if running < 0x80 {
                    return Err("MIDI event with no status byte".into());
                }
                status = running;
            } else if status < 0xF0 {
                running = status;
            }
            match status & 0xF0 {
                0x90 => {
                    let key = tc.u8()? & 0x7F;
                    let vel = tc.u8()? & 0x7F;
                    let ch = status & 0x0F;
                    if vel > 0 {
                        active.insert((ch, key), (tick, vel));
                    } else if let Some((start, v)) = active.remove(&(ch, key)) {
                        notes.push((start, tick.saturating_sub(start), key, v));
                    }
                }
                0x80 => {
                    let key = tc.u8()? & 0x7F;
                    let _vel = tc.u8()?;
                    let ch = status & 0x0F;
                    if let Some((start, v)) = active.remove(&(ch, key)) {
                        notes.push((start, tick.saturating_sub(start), key, v));
                    }
                }
                0xA0 | 0xB0 | 0xE0 => {
                    tc.bytes(2)?;
                }
                0xC0 | 0xD0 => {
                    tc.bytes(1)?;
                }
                0xF0 => match status {
                    0xFF => {
                        let meta = tc.u8()?;
                        let len = tc.vlq()? as usize;
                        let payload = tc.bytes(len)?;
                        match meta {
                            0x2F => ended = true,
                            0x51 if payload.len() == 3 => {
                                if !tempo_seen {
                                    us_per_quarter = ((payload[0] as u32) << 16)
                                        | ((payload[1] as u32) << 8)
                                        | payload[2] as u32;
                                    tempo_seen = true;
                                }
                            }
                            0x58 if payload.len() >= 2 => {
                                if !ts_seen {
                                    ts_num = payload[0].max(1);
                                    ts_den = 1u8.checked_shl(payload[1] as u32).unwrap_or(4).max(1);
                                    ts_seen = true;
                                }
                            }
                            0x03 if name.is_none() && !payload.is_empty() => {
                                name = Some(String::from_utf8_lossy(payload).trim().to_string());
                            }
                            _ => {}
                        }
                    }
                    0xF0 | 0xF7 => {
                        let len = tc.vlq()? as usize;
                        tc.bytes(len)?;
                    }
                    _ => return Err(format!("unsupported MIDI status byte {status:#04x}")),
                },
                _ => return Err(format!("unsupported MIDI status byte {status:#04x}")),
            }
        }
        tracks.push(ImportTrack { name, notes });
    }

    let bpm = (60_000_000.0 / us_per_quarter.max(1) as f64).max(1.0);
    let beats_per_bar = ts_num as f64;

    // Build session tracks from MIDI tracks that actually have notes.
    let mut session_tracks: Vec<Track> = Vec::new();
    let mut next_clip_id: u32 = 1;
    for it in &tracks {
        if it.notes.is_empty() {
            continue;
        }
        let track_id = session_tracks.len() as u32 + 1;
        let max_end_ticks = it.notes.iter().map(|n| n.0 + n.1).max().unwrap_or(0);
        let max_end_beats = max_end_ticks as f64 / division;
        let length_bars = (max_end_beats / beats_per_bar).ceil().max(1.0);
        let notes: Vec<Note> = it
            .notes
            .iter()
            .map(|&(start, len, key, vel)| Note {
                pitch: key,
                start_beats: start as f64 / division,
                length_beats: (len.max(1) as f64 / division).max(1.0 / 64.0),
                velocity: (vel as f32 / 127.0).clamp(0.0, 1.0),
                muted: false,
                attributes: Default::default(),
                expression: None,
            })
            .collect();
        session_tracks.push(Track {
            id: track_id,
            name: it
                .name
                .clone()
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| format!("track {track_id}")),
            instrument: DEFAULT_INSTRUMENTS[(track_id as usize - 1) % DEFAULT_INSTRUMENTS.len()]
                .to_string(),
            source_synth: None,
            clips: vec![Clip {
                canvas_y: None,
                id: {
                    let id = next_clip_id;
                    next_clip_id += 1;
                    id
                },
                start_bars: 0.0,
                length_bars,
                pattern_id: None,
                loop_unit_beats: None,
                name: None,
                transpose: 0,
                loop_clip: false,
                fade_in_beats: 0.0,
                fade_out_beats: 0.0,
                gain: 1.0,
                locked: false,
                color: None,
                muted: false,
                notes,
                comment: None,
                audio: None,
            }],
            muted: false,
            solo: false,
            volume: 1.0,
            pan: 0.0,
            transpose: 0,
            effects: vec![],
            collapsed: false,
            height: None,
            locked: false,
            is_group: false,
            group_id: None,
            automation: Default::default(),
            automation_view: None,
            delay_beats: 0.0,
            solo_defeat: false,
            fx_bypass: false,
            icon: None,
            drum_view: false,
            swing: None,
            effect_chain_id: None,
            sends: Vec::new(),
            macros: Vec::new(),
                notes: None,
            color: None,
        });
    }

    if session_tracks.is_empty() {
        return Err("the MIDI file contains no notes".into());
    }

    Ok(Session {
        bpm,
        time_signature: (ts_num, ts_den),
        master_volume: 1.0,
            master_pan: 0.0,
        swing: 0.0,
        markers: vec![],
        title: None,
        author: None,
        notes: None,
        metronome_volume: 0.5,
            master_effects: vec![],
            loop_region: None,
            master_automation_view: None,
            master_fx_bypass: false,
            master_muted: false,
            imports: Vec::new(),
            preserved: Default::default(),
        instruments: Vec::new(),
            patterns: Vec::new(),
            tempo_changes: Vec::new(),
            effect_chains: Vec::new(),
            sections: Vec::new(),
            buses: Vec::new(),
            master_mix: Vec::new(),
            ducks: Vec::new(),
            graph_synths: Vec::new(),
            master_automation: std::collections::HashMap::new(),
        tracks: session_tracks,
    })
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
            master_pan: 0.0,
            swing: 0.0,
            markers: vec![],
            title: None,
            author: None,
            notes: None,
            metronome_volume: 0.5,
            master_effects: vec![],
            loop_region: None,
            master_automation_view: None,
            master_fx_bypass: false,
            master_muted: false,
            imports: Vec::new(),
            preserved: Default::default(),
            instruments: Vec::new(),
            patterns: Vec::new(),
            tempo_changes: Vec::new(),
            effect_chains: Vec::new(),
            sections: Vec::new(),
            buses: Vec::new(),
            master_mix: Vec::new(),
            ducks: Vec::new(),
            graph_synths: Vec::new(),
            master_automation: std::collections::HashMap::new(),
            tracks: vec![
                Track {
                    id: 1,
                    name: "lead".into(),
                    instrument: "saw(@pitch)".into(),
                    source_synth: None,
                    muted: false,
                    solo: false,
                    volume: 1.0,
                    pan: 0.0,
                    transpose: 0,
                    effects: vec![],
                    collapsed: false,
                    height: None,
                    locked: false,
                    is_group: false,
                    group_id: None,
                    automation: Default::default(),
                    automation_view: None,
                    delay_beats: 0.0,
                    solo_defeat: false,
                    fx_bypass: false,
                    icon: None,
                    drum_view: false,
                    swing: None,
                    effect_chain_id: None,
                    sends: Vec::new(),
                    macros: Vec::new(),
                notes: None,
                    color: None,
                    clips: vec![Clip {
                        canvas_y: None,
                        id: 1,
                        start_bars: 0.0,
                        length_bars: 1.0,
                        pattern_id: None,
                        loop_unit_beats: None,
                        name: None,
                        transpose: 0,
                        loop_clip: false,
                        fade_in_beats: 0.0,
                        fade_out_beats: 0.0,
                        gain: 1.0,
                        locked: false,
                        color: None,
                        muted: false,
                        notes: vec![
                            Note { pitch: 60, start_beats: 0.0, length_beats: 1.0, velocity: 0.8, muted: false, attributes: std::collections::BTreeMap::new(), expression: None },
                            Note { pitch: 64, start_beats: 1.0, length_beats: 0.5, velocity: 1.0, muted: false, attributes: std::collections::BTreeMap::new(), expression: None },
                            Note { pitch: 67, start_beats: 2.0, length_beats: 2.0, velocity: 0.25, muted: false, attributes: std::collections::BTreeMap::new(), expression: None },
                        ],
                        comment: None,
                        audio: None,
                    }],
                },
                Track {
                    id: 2,
                    name: "bass".into(),
                    instrument: "sine(@pitch)".into(),
                    source_synth: None,
                    muted: false,
                    solo: false,
                    volume: 1.0,
                    pan: 0.0,
                    transpose: 0,
                    effects: vec![],
                    collapsed: false,
                    height: None,
                    locked: false,
                    is_group: false,
                    group_id: None,
                    automation: Default::default(),
                    automation_view: None,
                    delay_beats: 0.0,
                    solo_defeat: false,
                    fx_bypass: false,
                    icon: None,
                    drum_view: false,
                    swing: None,
                    effect_chain_id: None,
                    sends: Vec::new(),
                    macros: Vec::new(),
                notes: None,
                    color: None,
                    clips: vec![
                        Clip {
                            canvas_y: None,
                            id: 2,
                            start_bars: 0.0,
                            length_bars: 1.0,
                            pattern_id: None,
                            loop_unit_beats: None,
                            name: None,
                            transpose: 0,
                            loop_clip: false,
                            fade_in_beats: 0.0,
                            fade_out_beats: 0.0,
                            gain: 1.0,
                            locked: false,
                            color: None,
                            muted: false,
                            notes: vec![Note { pitch: 36, start_beats: 0.0, length_beats: 4.0, velocity: 0.9, muted: false, attributes: std::collections::BTreeMap::new(), expression: None }],
                            comment: None,
                            audio: None,
                        },
                        Clip {
                            canvas_y: None,
                            id: 3,
                            start_bars: 1.0,
                            length_bars: 1.0,
                            pattern_id: None,
                            loop_unit_beats: None,
                            name: None,
                            transpose: 0,
                            loop_clip: false,
                            fade_in_beats: 0.0,
                            fade_out_beats: 0.0,
                            gain: 1.0,
                            locked: false,
                            color: None,
                            muted: true, // muted clip → its note must be skipped
                            notes: vec![Note { pitch: 38, start_beats: 0.0, length_beats: 4.0, velocity: 0.9, muted: false, attributes: std::collections::BTreeMap::new(), expression: None }],
                            comment: None,
                            audio: None,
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
            master_pan: 0.0,
            swing: 0.0,
            markers: vec![],
            title: None,
            author: None,
            notes: None,
            metronome_volume: 0.5,
            master_effects: vec![],
            loop_region: None,
            master_automation_view: None,
            master_fx_bypass: false,
            master_muted: false,
            imports: Vec::new(),
            preserved: Default::default(),
            instruments: Vec::new(),
            patterns: Vec::new(),
            tempo_changes: Vec::new(),
            effect_chains: Vec::new(),
            sections: Vec::new(),
            buses: Vec::new(),
            master_mix: Vec::new(),
            ducks: Vec::new(),
            graph_synths: Vec::new(),
            master_automation: std::collections::HashMap::new(),
            tracks: vec![Track {
                id: 1,
                name: "t".into(),
                instrument: "sine(@pitch)".into(),
                source_synth: None,
                muted: false,
                solo: false,
                volume: 1.0,
                pan: 0.0,
                transpose: 0,
                effects: vec![],
                collapsed: false,
                height: None,
                locked: false,
                is_group: false,
                group_id: None,
                automation: Default::default(),
                automation_view: None,
                delay_beats: 0.0,
                solo_defeat: false,
                fx_bypass: false,
                icon: None,
                drum_view: false,
                swing: None,
                effect_chain_id: None,
                sends: Vec::new(),
                macros: Vec::new(),
                notes: None,
                color: None,
                clips: vec![Clip {
                    canvas_y: None,
                    id: 1,
                    start_bars: 2.0,
                    length_bars: 1.0,
                    pattern_id: None,
                    loop_unit_beats: None,
                    name: None,
                    transpose: 0,
                    loop_clip: false,
                    fade_in_beats: 0.0,
                    fade_out_beats: 0.0,
                    gain: 1.0,
                    locked: false,
                    color: None,
                    muted: false,
                    notes: vec![Note { pitch: 69, start_beats: 0.5, length_beats: 0.5, velocity: 0.5, muted: false, attributes: std::collections::BTreeMap::new(), expression: None }],
                    comment: None,
                    audio: None,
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
            master_pan: 0.0,
            swing: 0.0,
            markers: vec![],
            title: None,
            author: None,
            notes: None,
            metronome_volume: 0.5,
            master_effects: vec![],
            loop_region: None,
            master_automation_view: None,
            master_fx_bypass: false,
            master_muted: false,
            imports: Vec::new(),
            preserved: Default::default(),
            instruments: Vec::new(),
            patterns: Vec::new(),
            tempo_changes: Vec::new(),
            effect_chains: Vec::new(),
            sections: Vec::new(),
            buses: Vec::new(),
            master_mix: Vec::new(),
            ducks: Vec::new(),
            graph_synths: Vec::new(),
            master_automation: std::collections::HashMap::new(),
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

    #[test]
    fn export_then_import_round_trips() {
        let original = sample_session();
        let smf = session_to_smf(&original);
        let back = smf_to_session(&smf).expect("import");
        assert!((back.bpm - 128.0).abs() < 1e-6, "bpm {}", back.bpm);
        assert_eq!(back.time_signature, (4, 4));
        // Conductor track has no notes → dropped; the two real tracks survive.
        assert_eq!(back.tracks.len(), 2);
        assert_eq!(back.tracks[0].name, "lead");
        assert_eq!(back.tracks[1].name, "bass");

        let mut lead = back.tracks[0].clips[0].notes.clone();
        lead.sort_by(|a, b| a.start_beats.partial_cmp(&b.start_beats).unwrap());
        assert_eq!(lead.len(), 3);
        assert_eq!(lead[0].pitch, 60);
        assert!((lead[0].start_beats - 0.0).abs() < 1e-6);
        assert!((lead[0].length_beats - 1.0).abs() < 1e-6);
        assert!((lead[0].velocity - 0.8).abs() < 0.01);
        assert_eq!(lead[1].pitch, 64);
        assert!((lead[1].start_beats - 1.0).abs() < 1e-6);
        assert!((lead[1].length_beats - 0.5).abs() < 1e-6);
        assert!((lead[1].velocity - 1.0).abs() < 0.01);
        assert_eq!(lead[2].pitch, 67);
        assert!((lead[2].start_beats - 2.0).abs() < 1e-6);
        assert!((lead[2].length_beats - 2.0).abs() < 1e-6);
        assert!((lead[2].velocity - 0.25).abs() < 0.01);

        let bass = &back.tracks[1].clips[0].notes;
        assert_eq!(bass.len(), 1); // the muted clip's note was never exported
        assert_eq!(bass[0].pitch, 36);
        assert!((bass[0].length_beats - 4.0).abs() < 1e-6);
    }

    #[test]
    fn imports_a_minimal_handwritten_format0_file() {
        let mut f: Vec<u8> = Vec::new();
        f.extend_from_slice(b"MThd");
        f.extend_from_slice(&6u32.to_be_bytes());
        f.extend_from_slice(&0u16.to_be_bytes()); // format 0
        f.extend_from_slice(&1u16.to_be_bytes()); // one track
        f.extend_from_slice(&96u16.to_be_bytes()); // 96 ticks per quarter
        let mut body: Vec<u8> = Vec::new();
        body.extend_from_slice(&[0x00, 0xFF, 0x51, 0x03, 0x07, 0xA1, 0x20]); // tempo = 500000 → 120 bpm
        body.extend_from_slice(&[0x00, 0x90, 60, 100]); // C4 on, vel 100
        body.extend_from_slice(&[0x60, 0x80, 60, 0]); // 96 ticks later: C4 off
        body.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]); // end of track
        f.extend_from_slice(b"MTrk");
        f.extend_from_slice(&(body.len() as u32).to_be_bytes());
        f.extend_from_slice(&body);

        let s = smf_to_session(&f).expect("import");
        assert!((s.bpm - 120.0).abs() < 1e-6);
        assert_eq!(s.tracks.len(), 1);
        let n = &s.tracks[0].clips[0].notes;
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].pitch, 60);
        assert!((n[0].start_beats - 0.0).abs() < 1e-6);
        assert!((n[0].length_beats - 1.0).abs() < 1e-6); // 96 / 96 = 1 beat
        assert!((n[0].velocity - 100.0 / 127.0).abs() < 1e-3);
    }

    #[test]
    fn import_rejects_garbage() {
        assert!(smf_to_session(b"not a midi file at all").is_err());
        assert!(smf_to_session(b"MThd\x00\x00\x00\x06").is_err()); // truncated header
        assert!(smf_to_session(&[]).is_err());
    }
}
