//! Shared drum-row identity for the language, runtime, and DAW importer.

/// Resolve the names accepted in `drums name { row: … }` to General MIDI
/// percussion pitches. The DAW uses the same pitches for its labelled lanes,
/// so textual and graphical edits address the same musical voice.
pub fn gm_pitch_for_name(name: &str) -> Option<u8> {
    match name.to_ascii_lowercase().as_str() {
        "kick" | "bass_drum" | "bd" => Some(36),
        "snare" | "sd" => Some(38),
        "clap" => Some(39),
        "hat" | "hihat" | "closed_hat" | "closed_hihat" | "ch" => Some(42),
        "pedal_hat" | "ph" => Some(44),
        "low_tom" | "lotom" | "lt" => Some(45),
        "open_hat" | "open_hihat" | "oh" => Some(46),
        "mid_tom" | "midtom" | "mt" => Some(47),
        "crash" => Some(49),
        "high_tom" | "hitom" | "ht" => Some(50),
        "ride" => Some(51),
        _ => None,
    }
}

/// The written name of a MIDI pitch, with sharps: 36 is `C2`, 42 is `F#2`.
pub fn pitch_name(pitch: u8) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", NAMES[pitch as usize % 12], pitch as i32 / 12 - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_names_follow_general_midi_rows() {
        assert_eq!(gm_pitch_for_name("kick"), Some(36));
        assert_eq!(gm_pitch_for_name("snare"), Some(38));
        assert_eq!(gm_pitch_for_name("hat"), Some(42));
        assert_eq!(gm_pitch_for_name("ch"), Some(42));
        assert_eq!(gm_pitch_for_name("open_hat"), Some(46));
        assert_eq!(gm_pitch_for_name("unknown"), None);
    }

    #[test]
    fn pitch_names_match_the_pattern_names() {
        assert_eq!(pitch_name(36), "C2");
        assert_eq!(pitch_name(42), "F#2");
        assert_eq!(pitch_name(60), "C4");
        assert_eq!(pitch_name(0), "C-1");
    }
}
