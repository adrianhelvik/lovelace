//! Live MIDI keyboard input (sprint 573).
//!
//! `midi.rs` is Standard-MIDI-File *export*. This is the other direction: an
//! attached MIDI controller played in real time. We open an input port with
//! `midir`, parse each incoming message into a lean note-on/note-off event, and
//! forward it to the frontend over a Tauri event (`midi://event`). The frontend
//! then voices the armed track's instrument through the existing Web-Audio note
//! preview and — while a take is rolling — captures the events into a MIDI clip.
//!
//! ## Threading
//!
//! `midir` runs its own OS callback thread; the returned `MidiInputConnection`
//! must merely be kept alive. It is `!Send` on some backends, so — exactly like
//! `recording.rs`'s `!Send` cpal stream — we build the connection *inside* a
//! dedicated thread that parks on a stop flag and drops the connection on stop.
//! The managed state holds only the stop flag + join handle (both `Send`).
//!
//! ## Keeping the callback lean
//!
//! The MIDI callback runs on a realtime-ish thread, so it does no allocation-
//! heavy work: it parses three bytes (`parse_midi_message`, pure + unit-tested)
//! into a tiny `Copy` struct and hands it straight to `app_handle.emit`. No
//! locking, no buffering, no synthesis — all of that lives on the frontend.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use midir::{MidiInput, MidiInputPort};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

/// The Tauri event name live MIDI note events are emitted on. The frontend
/// `listen`s for this (mirrors `transport://state` et al.).
pub const MIDI_EVENT: &str = "midi://event";

/// A parsed live MIDI event, forwarded to the frontend. `Copy` and tiny so the
/// callback thread never allocates to build one. One struct carries every kind
/// we recognise (note on/off, sprint 573; control change + pitch bend, sprint
/// 574); the `kind` tag says which fields are meaningful.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct MidiEvent {
    /// `"on"` for a note-on with velocity > 0, `"off"` for a note-off (or a
    /// note-on with velocity 0, the "running-status" note-off convention),
    /// `"cc"` for a control change, `"bend"` for a pitch-bend.
    pub kind: &'static str,
    /// MIDI note number, 0..127. Meaningful for `"on"`/`"off"`; 0 otherwise.
    pub note: u8,
    /// Velocity 0..127. Meaningful for `"on"`; 0 otherwise.
    pub velocity: u8,
    /// MIDI channel 0..15 (the status byte's low nibble).
    pub channel: u8,
    /// Controller number 0..127 for a `"cc"` (e.g. 64 = sustain pedal); 0
    /// otherwise.
    pub controller: u8,
    /// Controller value 0..127 for a `"cc"` (sustain: >= 64 = down); 0 otherwise.
    pub value: u8,
    /// 14-bit pitch-bend value 0..16383 for a `"bend"` (8192 = centre / no
    /// bend); 8192 otherwise so consumers can read it unconditionally.
    pub bend: u16,
}

/// Centre value of a 14-bit pitch bend (no bend applied).
const BEND_CENTER: u16 = 8192;

impl MidiEvent {
    /// A zeroed event with the bend field parked at centre, so each parse arm
    /// only sets the handful of fields it cares about.
    const fn blank(kind: &'static str, channel: u8) -> Self {
        MidiEvent {
            kind,
            note: 0,
            velocity: 0,
            channel,
            controller: 0,
            value: 0,
            bend: BEND_CENTER,
        }
    }
}

/// Parse a raw MIDI message into an event, or `None` if it isn't one we handle
/// (aftertouch, program change, clock, sysex, …). Pure so the status/nibble
/// handling is unit-tested without any hardware:
///   - `0x9n` with velocity > 0 → note-on
///   - `0x9n` with velocity 0    → note-off (running-status convention)
///   - `0x8n`                    → note-off
///   - `0xBn`                    → control change (e.g. CC64 sustain pedal)
///   - `0xEn`                    → pitch bend (14-bit, LSB then MSB)
///   - anything else / short msg → `None`
pub fn parse_midi_message(msg: &[u8]) -> Option<MidiEvent> {
    if msg.len() < 3 {
        return None;
    }
    let status = msg[0] & 0xF0;
    let channel = msg[0] & 0x0F;
    let note = msg[1] & 0x7F;
    let velocity = msg[2] & 0x7F;
    match status {
        0x90 if velocity > 0 => Some(MidiEvent {
            note,
            velocity,
            ..MidiEvent::blank("on", channel)
        }),
        0x90 | 0x80 => Some(MidiEvent {
            note,
            ..MidiEvent::blank("off", channel)
        }),
        0xB0 => Some(MidiEvent {
            controller: note, // data byte 1 is the controller number
            value: velocity,  // data byte 2 is the controller value
            ..MidiEvent::blank("cc", channel)
        }),
        0xE0 => Some(MidiEvent {
            // 14-bit: LSB (data 1) is the low 7 bits, MSB (data 2) the high 7.
            bend: (u16::from(velocity) << 7) | u16::from(note),
            ..MidiEvent::blank("bend", channel)
        }),
        _ => None,
    }
}

/// Choose which input port name to actually open, given the user's request and
/// the ports that currently exist. Pure so the fallback order is unit-tested
/// without any hardware:
///   1. the requested port, if it still exists;
///   2. otherwise the first available port;
///   3. otherwise `None` (no MIDI inputs at all).
pub fn resolve_midi_port(requested: Option<&str>, available: &[String]) -> Option<String> {
    if let Some(req) = requested {
        if available.iter().any(|n| n == req) {
            return Some(req.to_string());
        }
    }
    available.first().cloned()
}

/// Enumerate the names of the host's MIDI input ports for the picker. Ordering
/// matches `midir`'s port order (stable within a session).
pub fn list_midi_inputs() -> Result<Vec<String>, String> {
    let input = MidiInput::new("lovelace-daw-list").map_err(|e| format!("midi init: {e}"))?;
    Ok(input
        .ports()
        .iter()
        .filter_map(|p| input.port_name(p).ok())
        .collect())
}

/// Find the `MidiInputPort` whose name matches `name` in a fresh `MidiInput`.
fn find_port(input: &MidiInput, name: &str) -> Option<MidiInputPort> {
    input
        .ports()
        .into_iter()
        .find(|p| input.port_name(p).map(|n| n == name).unwrap_or(false))
}

/// A live MIDI-input listener, managed by Tauri. At most one port is open at a
/// time. The connection lives on a parked thread (it is `!Send`); this holds
/// only the stop flag, the join handle, and the open port's name.
#[derive(Default)]
pub struct MidiListener {
    active: Mutex<Option<Handle>>,
}

struct Handle {
    stop: Arc<AtomicBool>,
    join: JoinHandle<()>,
    port_name: String,
}

impl MidiListener {
    /// Open the requested port (or the first available), forwarding note events
    /// to the frontend via `app`. Re-opening the port that is already listening
    /// is a no-op that returns its name. Returns the name of the opened port.
    pub fn start(&self, app: AppHandle, requested: Option<String>) -> Result<String, String> {
        let mut guard = self.active.lock().map_err(|e| format!("midi lock: {e}"))?;

        // Resolve the target port name from the current port list.
        let names = list_midi_inputs()?;
        let chosen = resolve_midi_port(requested.as_deref(), &names)
            .ok_or_else(|| "no MIDI input ports".to_string())?;

        if let Some(h) = guard.as_ref() {
            if h.port_name == chosen {
                return Ok(chosen); // already listening on this port
            }
            // Switching ports: tear the old connection down first.
            let h = guard.take().unwrap();
            h.stop.store(true, Ordering::Relaxed);
            let _ = h.join.join();
        }

        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = stop.clone();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let port_name = chosen.clone();

        // The connection is `!Send`; build and hold it on its own thread.
        let join = std::thread::spawn(move || {
            let input = match MidiInput::new("lovelace-daw") {
                Ok(i) => i,
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("midi init: {e}")));
                    return;
                }
            };
            let port = match find_port(&input, &port_name) {
                Some(p) => p,
                None => {
                    let _ = ready_tx.send(Err(format!("MIDI port '{port_name}' not found")));
                    return;
                }
            };
            // The callback stays lean: parse three bytes, emit. No allocation,
            // no locking (`emit` clones a small serialisable payload).
            let cb_app = app.clone();
            let conn = input.connect(
                &port,
                "lovelace-daw-in",
                move |_stamp, message, _| {
                    if let Some(ev) = parse_midi_message(message) {
                        let _ = cb_app.emit(MIDI_EVENT, ev);
                    }
                },
                (),
            );
            let _conn = match conn {
                Ok(c) => c,
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("midi connect: {e}")));
                    return;
                }
            };
            let _ = ready_tx.send(Ok(()));
            // Keep `_conn` alive until asked to stop; the callback fires on
            // midir's own thread meanwhile.
            while !thread_stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(30));
            }
            // `_conn` drops here, closing the port.
        });

        match ready_rx.recv() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                let _ = join.join();
                return Err(e);
            }
            Err(_) => {
                let _ = join.join();
                return Err("midi thread exited before signalling readiness".to_string());
            }
        }

        *guard = Some(Handle {
            stop,
            join,
            port_name: chosen.clone(),
        });
        Ok(chosen)
    }

    /// Close the open port (if any).
    pub fn stop(&self) {
        if let Ok(mut guard) = self.active.lock() {
            if let Some(h) = guard.take() {
                h.stop.store(true, Ordering::Relaxed);
                let _ = h.join.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_note_on() {
        // 0x90 = note-on ch0, note 60, velocity 100.
        assert_eq!(
            parse_midi_message(&[0x90, 60, 100]),
            Some(MidiEvent {
                note: 60,
                velocity: 100,
                ..MidiEvent::blank("on", 0)
            })
        );
        // Channel rides in the low nibble.
        assert_eq!(
            parse_midi_message(&[0x95, 64, 1]).map(|e| e.channel),
            Some(5)
        );
    }

    #[test]
    fn note_on_velocity_zero_is_a_note_off() {
        // The running-status convention: note-on with velocity 0 == note-off.
        let ev = parse_midi_message(&[0x90, 60, 0]).unwrap();
        assert_eq!(ev.kind, "off");
        assert_eq!(ev.velocity, 0);
        assert_eq!(ev.note, 60);
    }

    #[test]
    fn parses_note_off() {
        let ev = parse_midi_message(&[0x83, 72, 40]).unwrap();
        assert_eq!(ev.kind, "off");
        assert_eq!(ev.channel, 3);
        assert_eq!(ev.note, 72);
        // Velocity is normalised to 0 on a note-off (release velocity ignored).
        assert_eq!(ev.velocity, 0);
    }

    #[test]
    fn ignores_unhandled_messages() {
        assert_eq!(parse_midi_message(&[0xA0, 60, 64]), None); // poly aftertouch
        assert_eq!(parse_midi_message(&[0xC0, 5, 0]), None); // program change
        assert_eq!(parse_midi_message(&[0xF8]), None); // clock (too short)
        assert_eq!(parse_midi_message(&[]), None);
        assert_eq!(parse_midi_message(&[0x90, 60]), None); // truncated
    }

    #[test]
    fn parses_control_change() {
        // 0xB0 = CC ch0. CC64 (sustain) at value 127 (pedal down).
        let ev = parse_midi_message(&[0xB0, 64, 127]).unwrap();
        assert_eq!(ev.kind, "cc");
        assert_eq!(ev.controller, 64);
        assert_eq!(ev.value, 127);
        assert_eq!(ev.channel, 0);
        // Note/velocity aren't meaningful for a CC.
        assert_eq!(ev.note, 0);
        assert_eq!(ev.velocity, 0);
        // Channel rides in the low nibble; a stray high bit on data is masked.
        let ev = parse_midi_message(&[0xB3, 64, 0xFF]).unwrap();
        assert_eq!(ev.channel, 3);
        assert_eq!(ev.value, 0x7F);
    }

    #[test]
    fn sustain_pedal_threshold_boundaries() {
        // The 63/64 boundary the frontend keys "up vs down" on: parsing itself
        // just forwards the raw value; here we pin the values it forwards.
        assert_eq!(parse_midi_message(&[0xB0, 64, 63]).unwrap().value, 63);
        assert_eq!(parse_midi_message(&[0xB0, 64, 64]).unwrap().value, 64);
    }

    #[test]
    fn parses_pitch_bend_14bit() {
        // Centre: LSB 0, MSB 64 → 64 << 7 = 8192.
        let ev = parse_midi_message(&[0xE0, 0, 64]).unwrap();
        assert_eq!(ev.kind, "bend");
        assert_eq!(ev.bend, 8192);
        // Minimum: both data bytes 0 → 0 (max downward bend).
        assert_eq!(parse_midi_message(&[0xE0, 0, 0]).unwrap().bend, 0);
        // Maximum: LSB 127, MSB 127 → (127 << 7) | 127 = 16383 (max upward).
        assert_eq!(parse_midi_message(&[0xE0, 127, 127]).unwrap().bend, 16383);
        // Non-centre channel rides in the low nibble.
        assert_eq!(parse_midi_message(&[0xE2, 0, 64]).unwrap().channel, 2);
    }

    #[test]
    fn masks_high_bits_of_data_bytes() {
        // Data bytes should be 7-bit; a stray high bit is masked off.
        let ev = parse_midi_message(&[0x90, 0xC0, 0xFF]).unwrap();
        assert_eq!(ev.note, 0x40);
        assert_eq!(ev.velocity, 0x7F);
    }

    #[test]
    fn resolve_midi_port_fallback_order() {
        let avail = vec!["Keystation".to_string(), "IAC Bus 1".to_string()];
        // Requested present → use it.
        assert_eq!(
            resolve_midi_port(Some("IAC Bus 1"), &avail).as_deref(),
            Some("IAC Bus 1")
        );
        // Requested gone (unplugged) → first available.
        assert_eq!(
            resolve_midi_port(Some("Ghost"), &avail).as_deref(),
            Some("Keystation")
        );
        // No request → first available.
        assert_eq!(resolve_midi_port(None, &avail).as_deref(), Some("Keystation"));
        // No ports at all → None.
        assert_eq!(resolve_midi_port(Some("Anything"), &[]), None);
    }
}
