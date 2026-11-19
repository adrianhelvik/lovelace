//! Keys and scales: which pitches a corrected note may land on.

use std::fmt;

/// The twelve pitch classes a scale allows, counted from the root of the key.
/// Bit `n` is set when the pitch `n` semitones above the root is in the scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Scale(pub u16);

impl Scale {
    pub const CHROMATIC: Scale = Scale::from_steps(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
    pub const MAJOR: Scale = Scale::from_steps(&[0, 2, 4, 5, 7, 9, 11]);
    pub const MINOR: Scale = Scale::from_steps(&[0, 2, 3, 5, 7, 8, 10]);
    pub const DORIAN: Scale = Scale::from_steps(&[0, 2, 3, 5, 7, 9, 10]);
    pub const PHRYGIAN: Scale = Scale::from_steps(&[0, 1, 3, 5, 7, 8, 10]);
    pub const LYDIAN: Scale = Scale::from_steps(&[0, 2, 4, 6, 7, 9, 11]);
    pub const MIXOLYDIAN: Scale = Scale::from_steps(&[0, 2, 4, 5, 7, 9, 10]);
    pub const LOCRIAN: Scale = Scale::from_steps(&[0, 1, 3, 5, 6, 8, 10]);
    pub const HARMONIC_MINOR: Scale = Scale::from_steps(&[0, 2, 3, 5, 7, 8, 11]);
    pub const MELODIC_MINOR: Scale = Scale::from_steps(&[0, 2, 3, 5, 7, 9, 11]);
    pub const MAJOR_PENTATONIC: Scale = Scale::from_steps(&[0, 2, 4, 7, 9]);
    pub const MINOR_PENTATONIC: Scale = Scale::from_steps(&[0, 3, 5, 7, 10]);
    pub const BLUES: Scale = Scale::from_steps(&[0, 3, 5, 6, 7, 10]);

    /// Every scale that has a name, with the name a user writes.
    pub const NAMED: &'static [(&'static str, Scale)] = &[
        ("major", Scale::MAJOR),
        ("minor", Scale::MINOR),
        ("dorian", Scale::DORIAN),
        ("phrygian", Scale::PHRYGIAN),
        ("lydian", Scale::LYDIAN),
        ("mixolydian", Scale::MIXOLYDIAN),
        ("locrian", Scale::LOCRIAN),
        ("harmonic minor", Scale::HARMONIC_MINOR),
        ("melodic minor", Scale::MELODIC_MINOR),
        ("major pentatonic", Scale::MAJOR_PENTATONIC),
        ("minor pentatonic", Scale::MINOR_PENTATONIC),
        ("blues", Scale::BLUES),
        ("chromatic", Scale::CHROMATIC),
    ];

    /// Build a scale from semitone offsets above the root.
    pub const fn from_steps(steps: &[u8]) -> Scale {
        let mut bits = 0u16;
        let mut i = 0;
        while i < steps.len() {
            bits |= 1 << (steps[i] % 12);
            i += 1;
        }
        Scale(bits)
    }

    /// True when the pitch `semitones_above_root` is in the scale. Any octave
    /// works, and so do negative offsets.
    pub fn contains(self, semitones_above_root: i32) -> bool {
        self.0 & (1 << semitones_above_root.rem_euclid(12)) != 0
    }

    /// The name a user writes for this scale, when it has one.
    pub fn name(self) -> Option<&'static str> {
        Scale::NAMED.iter().find(|(_, scale)| *scale == self).map(|(name, _)| *name)
    }
}

/// A root note and a scale, such as A minor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "String", into = "String"))]
pub struct Key {
    /// Pitch class of the root: `0` is C, `9` is A.
    pub root: u8,
    pub scale: Scale,
}

const ROOT_NAMES: [&str; 12] = ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];

impl Key {
    pub fn new(root: u8, scale: Scale) -> Self {
        Self { root: root % 12, scale }
    }

    /// Read a key such as `"A minor"`, `"F# dorian"` or `"Bb major pentatonic"`.
    /// A root alone, such as `"D"`, is a major key. Letter case and extra
    /// spaces do not matter.
    pub fn parse(text: &str) -> Option<Key> {
        let text = text.trim();
        let mut chars = text.chars();
        let letter = chars.next()?.to_ascii_uppercase();
        let mut root: i32 = match letter {
            'C' => 0,
            'D' => 2,
            'E' => 4,
            'F' => 5,
            'G' => 7,
            'A' => 9,
            'B' => 11,
            _ => return None,
        };
        let rest = chars.as_str();
        let rest = if let Some(after) = rest.strip_prefix('#') {
            root += 1;
            after
        } else if let Some(after) = rest.strip_prefix('b') {
            // "b" is a flat only when it ends the root, as in "Bb minor" and
            // "Ab". Any other "b" is left in place and fails the check below.
            if after.is_empty() || after.starts_with(char::is_whitespace) {
                root -= 1;
                after
            } else {
                rest
            }
        } else {
            rest
        };
        if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
            return None;
        }
        let scale_name = rest.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase();
        let scale = if scale_name.is_empty() {
            Scale::MAJOR
        } else {
            Scale::NAMED.iter().find(|(name, _)| *name == scale_name)?.1
        };
        Some(Key::new(root.rem_euclid(12) as u8, scale))
    }

    /// True when the MIDI note `midi` is in the key.
    pub fn contains(self, midi: i32) -> bool {
        self.scale.contains(midi - self.root as i32)
    }

    /// The pitch in the key that is nearest to `midi`, as a whole MIDI number.
    /// When two pitches are equally near, the lower one wins. A pitch that is
    /// not a finite number, or lies beyond a million semitones, comes back
    /// unchanged.
    pub fn snap(self, midi: f32) -> f32 {
        if !midi.is_finite() || midi.abs() > MAX_SNAP_MIDI {
            return midi;
        }
        let key = self.usable();
        let below_start = midi.floor() as i64;
        let above_start = midi.ceil() as i64;
        let (Some(below), Some(above)) = (key.at_or_below(below_start), key.at_or_above(above_start)) else {
            return midi.round();
        };
        let midi = midi as f64;
        if midi - below as f64 <= above as f64 - midi {
            below as f32
        } else {
            above as f32
        }
    }

    /// Walk `steps` scale steps from the in-key pitch `midi`, up for a positive
    /// number and down for a negative one. When `midi` is not in the key, the
    /// walk starts from the nearest in-key pitch below it. A step is a semitone
    /// when the scale has every pitch class.
    pub fn step(self, midi: i32, steps: i32) -> i32 {
        let key = self.usable();
        let per_octave = (key.scale.0 & ALL_PITCH_CLASSES).count_ones() as i64;
        let Some(start) = key.at_or_below(midi as i64) else {
            return midi;
        };
        let octaves = (steps as i64).div_euclid(per_octave);
        let remaining = (steps as i64).rem_euclid(per_octave);
        let mut pitch = start + octaves * 12;
        for _ in 0..remaining {
            pitch = key.at_or_above(pitch + 1).unwrap_or(pitch);
        }
        pitch.clamp(i32::MIN as i64, i32::MAX as i64) as i32
    }

    /// This key, or the chromatic scale when the scale has no pitch at all.
    fn usable(self) -> Key {
        if self.scale.0 & ALL_PITCH_CLASSES == 0 {
            Key::new(0, Scale::CHROMATIC)
        } else {
            self
        }
    }

    /// The nearest in-key pitch at or below `midi`.
    fn at_or_below(self, midi: i64) -> Option<i64> {
        (0..12).map(|distance| midi - distance).find(|&pitch| self.contains_wide(pitch))
    }

    /// The nearest in-key pitch at or above `midi`.
    fn at_or_above(self, midi: i64) -> Option<i64> {
        (0..12).map(|distance| midi + distance).find(|&pitch| self.contains_wide(pitch))
    }

    fn contains_wide(self, midi: i64) -> bool {
        self.scale.contains((midi - self.root as i64).rem_euclid(12) as i32)
    }
}

/// The twelve bits of a [`Scale`] that stand for pitch classes.
const ALL_PITCH_CLASSES: u16 = 0x0fff;

/// [`Key::snap`] leaves pitches beyond this many semitones as they are, so the
/// whole-number arithmetic cannot overflow.
const MAX_SNAP_MIDI: f32 = 1_000_000.0;

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let root = ROOT_NAMES[(self.root % 12) as usize];
        match self.scale.name() {
            Some(name) => write!(f, "{root} {name}"),
            None => write!(f, "{root} scale {:#05x}", self.scale.0),
        }
    }
}

impl From<Key> for String {
    fn from(key: Key) -> String {
        key.to_string()
    }
}

impl TryFrom<String> for Key {
    type Error = String;

    fn try_from(text: String) -> Result<Key, String> {
        Key::parse(&text).ok_or_else(|| format!("\"{text}\" is not a key. Write a root and a scale, such as \"A minor\"."))
    }
}

/// Krumhansl-Kessler major profile: how well each pitch class, counted from
/// the tonic, fits a major key.
const MAJOR_PROFILE: [f64; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];

/// Krumhansl-Kessler minor profile.
const MINOR_PROFILE: [f64; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];

/// A take needs at least this many seconds of notes for a key guess.
const MIN_KEY_SECONDS: f64 = 1.0;

/// How far a take sits from concert pitch, in semitones from `-0.5` to `0.49`.
///
/// A singer with no instrument to follow is rarely on concert pitch. All the
/// notes are then, say, 45 cents sharp. Read against concert pitch, such notes
/// fall on both sides of the middle between two semitones, so one sung pitch
/// is read as D in one bar and as D# in the next. Read against the singer's
/// own tuning, they are the same note every time.
///
/// The result is the shift, in whole cents, that puts the notes closest to
/// the pitches of `key`, or to the semitones when there is no key. Closest
/// means the smallest sum of distances, each weighted by the length of its
/// note.
///
/// A shift has to pay for itself: [`TUNING_SHIFT_COST`] of its size is added
/// to the distance of every note. A singer who is in tune but imprecise, a
/// little sharp here and a little flat there, therefore keeps an offset of
/// `0.0`. So does a take with no notes.
pub fn tuning_offset(notes: &[crate::Note], key: Option<Key>) -> f32 {
    let key = key.unwrap_or(Key::new(0, Scale::CHROMATIC));
    let usable: Vec<(f64, f32)> = notes
        .iter()
        .map(|note| (note.end - note.start, note.pitch))
        .filter(|(seconds, pitch)| pitch.is_finite() && seconds.is_finite() && *seconds > 0.0)
        .collect();
    let total_seconds: f64 = usable.iter().map(|(seconds, _)| seconds).sum();
    let distance = |offset: f32| -> f64 {
        let to_the_key: f64 = usable
            .iter()
            .map(|&(seconds, pitch)| seconds * f64::from((pitch - offset - key.snap(pitch - offset)).abs()))
            .sum();
        to_the_key + TUNING_SHIFT_COST * f64::from(offset.abs()) * total_seconds
    };
    // Smaller shifts are tried first, and a later one must be closer to win.
    let mut cents: Vec<i32> = (-50..50).collect();
    cents.sort_by_key(|cents| cents.abs());
    let mut best = (0.0f32, distance(0.0));
    for cents in cents {
        let offset = cents as f32 / 100.0;
        let candidate = distance(offset);
        if candidate < best.1 - 1e-6 {
            best = (offset, candidate);
        }
    }
    best.0
}

/// How much of its own size a tuning shift adds to the distance of every note,
/// see [`tuning_offset`]. At `0.5`, a shift of 40 cents wins when it brings
/// the notes more than 20 cents closer on average.
const TUNING_SHIFT_COST: f64 = 0.5;

/// A take needs at least this many different pitch classes for a key guess.
const MIN_KEY_PITCH_CLASSES: usize = 3;

/// Guess the key of a take from its notes. `None` when the notes cannot tell:
/// fewer than 3 different pitch classes, less than 1 second of notes in total,
/// or the same time on every pitch class.
///
/// This is the Krumhansl-Schmuckler method (Krumhansl, "Cognitive Foundations
/// of Musical Pitch", 1990). The notes make a 12-bin histogram of pitch
/// classes, weighted by duration. The histogram is correlated (Pearson) with
/// the Krumhansl-Kessler major and minor profiles, turned to each of the 12
/// roots. The best of the 24 keys wins. Only major and minor keys are guessed.
pub fn estimate_key(notes: &[crate::Note]) -> Option<Key> {
    let histogram = pitch_class_histogram(notes);
    let total_seconds: f64 = histogram.iter().sum();
    let pitch_classes = histogram.iter().filter(|&&seconds| seconds > 0.0).count();
    if total_seconds + 1e-9 < MIN_KEY_SECONDS || pitch_classes < MIN_KEY_PITCH_CLASSES {
        return None;
    }
    // Notes spread evenly over all 12 pitch classes fit no key better than
    // another. The correlation below divides by this spread.
    let mean_seconds = total_seconds / 12.0;
    let spread: f64 = histogram.iter().map(|seconds| (seconds - mean_seconds).powi(2)).sum();
    if spread.sqrt() < 1e-6 * mean_seconds {
        return None;
    }
    let mut best: Option<(f64, Key)> = None;
    for root in 0..12u8 {
        for (profile, scale) in [(&MAJOR_PROFILE, Scale::MAJOR), (&MINOR_PROFILE, Scale::MINOR)] {
            let fit = correlation(&histogram, &profile_from_root(profile, root));
            if best.is_none_or(|(best_fit, _)| fit > best_fit) {
                best = Some((fit, Key::new(root, scale)));
            }
        }
    }
    best.map(|(_, key)| key)
}

/// Seconds of note per pitch class. Each note's pitch is read against the
/// tuning of the take, see [`tuning_offset`], and rounded to the nearest
/// semitone. Notes with no length or no usable pitch add nothing.
fn pitch_class_histogram(notes: &[crate::Note]) -> [f64; 12] {
    let tuning = tuning_offset(notes, None);
    let mut histogram = [0.0; 12];
    for note in notes {
        let seconds = note.end - note.start;
        if note.pitch.is_finite() && seconds.is_finite() && seconds > 0.0 {
            histogram[((note.pitch - tuning).round() as i64).rem_euclid(12) as usize] += seconds;
        }
    }
    histogram
}

/// The profile of a key on `root`: entry `n` is how well the pitch class `n`
/// fits, counted from C.
fn profile_from_root(profile: &[f64; 12], root: u8) -> [f64; 12] {
    std::array::from_fn(|pitch_class| profile[(pitch_class + 12 - root as usize) % 12])
}

/// Pearson correlation of two series of the same length.
fn correlation(a: &[f64; 12], b: &[f64; 12]) -> f64 {
    let mean_a = a.iter().sum::<f64>() / 12.0;
    let mean_b = b.iter().sum::<f64>() / 12.0;
    let (mut covariance, mut spread_a, mut spread_b) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        covariance += (x - mean_a) * (y - mean_b);
        spread_a += (x - mean_a) * (x - mean_a);
        spread_b += (y - mean_b) * (y - mean_b);
    }
    covariance / (spread_a * spread_b).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_root_and_scale() {
        assert_eq!(Key::parse("A minor"), Some(Key::new(9, Scale::MINOR)));
        assert_eq!(Key::parse("f# dorian"), Some(Key::new(6, Scale::DORIAN)));
        assert_eq!(Key::parse("Bb  major   pentatonic"), Some(Key::new(10, Scale::MAJOR_PENTATONIC)));
    }

    #[test]
    fn a_root_alone_is_major() {
        assert_eq!(Key::parse("D"), Some(Key::new(2, Scale::MAJOR)));
        assert_eq!(Key::parse("Ab"), Some(Key::new(8, Scale::MAJOR)));
    }

    #[test]
    fn a_scale_name_that_starts_with_b_is_not_a_flat() {
        assert_eq!(Key::parse("A blues"), Some(Key::new(9, Scale::BLUES)));
        assert_eq!(Key::parse("Bb blues"), Some(Key::new(10, Scale::BLUES)));
    }

    #[test]
    fn rejects_text_that_is_not_a_key() {
        assert_eq!(Key::parse(""), None);
        assert_eq!(Key::parse("H minor"), None);
        assert_eq!(Key::parse("A sideways"), None);
        assert_eq!(Key::parse("Amin"), None);
    }

    #[test]
    fn display_round_trips_through_parse() {
        for root in 0..12 {
            for (_, scale) in Scale::NAMED {
                let key = Key::new(root, *scale);
                assert_eq!(Key::parse(&key.to_string()), Some(key));
            }
        }
    }

    #[test]
    fn contains_follows_the_scale_in_every_octave() {
        let a_minor = Key::new(9, Scale::MINOR);
        assert!(a_minor.contains(69)); // A4
        assert!(a_minor.contains(60)); // C4
        assert!(!a_minor.contains(61)); // C#4
        assert!(a_minor.contains(33)); // A1
    }

    fn note(start: f64, end: f64, pitch: f32) -> crate::Note {
        crate::Note { start, end, pitch }
    }

    /// Notes of `pitches`, one after the other, each `seconds` long.
    fn melody(pitches: &[f32], seconds: f64) -> Vec<crate::Note> {
        pitches
            .iter()
            .enumerate()
            .map(|(n, &pitch)| note(n as f64 * seconds, (n + 1) as f64 * seconds, pitch))
            .collect()
    }

    const A_MINOR: Key = Key { root: 9, scale: Scale::MINOR };
    const C_MAJOR: Key = Key { root: 0, scale: Scale::MAJOR };

    #[test]
    fn snap_puts_a_pitch_on_the_nearest_pitch_in_the_key() {
        assert_eq!(A_MINOR.snap(69.30), 69.0);
        assert_eq!(A_MINOR.snap(61.4), 62.0); // C# is not in A minor, D is nearer than C
        assert_eq!(A_MINOR.snap(60.4), 60.0);
        assert_eq!(A_MINOR.snap(71.0), 71.0);
        assert_eq!(A_MINOR.snap(-3.2), -3.0); // A below the lowest MIDI note
    }

    #[test]
    fn snap_takes_the_lower_pitch_when_two_are_equally_near() {
        assert_eq!(A_MINOR.snap(61.0), 60.0); // C# lies halfway between C and D
        assert_eq!(A_MINOR.snap(66.0), 65.0); // F# lies halfway between F and G
        assert_eq!(Key::new(0, Scale::CHROMATIC).snap(60.5), 60.0);
        assert_eq!(Key::new(0, Scale::CHROMATIC).snap(60.5001), 61.0);
    }

    #[test]
    fn snap_on_the_chromatic_scale_rounds_to_a_semitone() {
        let chromatic = Key::new(0, Scale::CHROMATIC);
        assert_eq!(chromatic.snap(60.4), 60.0);
        assert_eq!(chromatic.snap(60.6), 61.0);
        assert_eq!(chromatic.snap(-0.7), -1.0);
    }

    #[test]
    fn snap_leaves_numbers_it_cannot_use_unchanged() {
        assert!(A_MINOR.snap(f32::NAN).is_nan());
        assert_eq!(A_MINOR.snap(f32::INFINITY), f32::INFINITY);
        assert_eq!(A_MINOR.snap(1e30), 1e30);
        assert_eq!(Key::new(0, Scale(0)).snap(60.4), 60.0);
    }

    #[test]
    fn step_walks_along_the_scale() {
        assert_eq!(A_MINOR.step(69, 2), 72); // A to C
        assert_eq!(A_MINOR.step(71, 2), 74); // B to D
        assert_eq!(A_MINOR.step(72, 2), 76); // C to E
        assert_eq!(A_MINOR.step(69, -1), 67); // A to G
        assert_eq!(A_MINOR.step(69, 0), 69);
        assert_eq!(A_MINOR.step(69, 7), 81); // a whole octave of steps
        assert_eq!(A_MINOR.step(69, -7), 57);
        assert_eq!(A_MINOR.step(69, 9), 84); // A up an octave and two steps
        assert_eq!(A_MINOR.step(69, -8), 55); // A down an octave and a step
    }

    #[test]
    fn step_starts_below_a_pitch_that_is_not_in_the_key() {
        assert_eq!(A_MINOR.step(61, 1), 62); // C# starts from C
        assert_eq!(A_MINOR.step(61, 0), 60);
        assert_eq!(A_MINOR.step(61, -1), 59);
    }

    #[test]
    fn step_is_a_semitone_on_the_chromatic_scale() {
        let chromatic = Key::new(0, Scale::CHROMATIC);
        assert_eq!(chromatic.step(60, 2), 62);
        assert_eq!(chromatic.step(60, -3), 57);
    }

    #[test]
    fn step_survives_huge_numbers() {
        let far = A_MINOR.step(i32::MAX, i32::MAX);
        assert_eq!(far, i32::MAX);
        let low = A_MINOR.step(i32::MIN, i32::MIN);
        assert_eq!(low, i32::MIN);
        assert_eq!(Key::new(0, Scale(0)).step(60, 2), 62);
    }

    #[test]
    fn a_c_major_scale_run_is_in_c_major() {
        let run = melody(&[60.0, 62.0, 64.0, 65.0, 67.0, 69.0, 71.0, 72.0], 0.25);
        assert_eq!(estimate_key(&run), Some(C_MAJOR));
    }

    #[test]
    fn a_minor_melody_that_rests_on_a_is_in_a_minor() {
        let tune = melody(&[69.0, 72.0, 71.0, 69.0, 64.0, 65.0, 64.0, 62.0, 60.0, 62.0, 64.0, 69.0], 0.25);
        assert_eq!(estimate_key(&tune), Some(A_MINOR));
    }

    #[test]
    fn a_melody_keeps_its_key_when_moved_to_another_octave() {
        let tune = melody(&[81.0, 84.0, 83.0, 81.0, 52.0, 53.0, 52.0, 50.0, 48.0, 50.0, 52.0, 57.0], 0.25);
        assert_eq!(estimate_key(&tune), Some(A_MINOR));
    }

    #[test]
    fn long_notes_count_more_than_short_ones() {
        // A short run through C major, then a long G: the key is G major or C
        // major, never a key that lacks the long note's pitch class.
        let mut tune = melody(&[60.0, 62.0, 64.0, 65.0], 0.1);
        tune.push(note(0.4, 3.4, 67.0));
        let key = estimate_key(&tune).expect("enough notes");
        assert!(key.contains(67));
    }

    #[test]
    fn a_take_on_concert_pitch_has_no_tuning_offset() {
        let tune = melody(&[60.0, 62.0, 64.0, 65.0], 0.25);
        assert_eq!(tuning_offset(&tune, None), 0.0);
        assert_eq!(tuning_offset(&[], None), 0.0);
    }

    #[test]
    fn a_take_sung_sharp_has_that_tuning_offset() {
        let tune = melody(&[60.3, 62.3, 64.3, 65.3], 0.25);
        assert!((tuning_offset(&tune, None) - 0.3).abs() < 0.011);
    }

    #[test]
    fn notes_just_under_and_just_over_the_half_semitone_share_one_tuning() {
        // 45 cents sharp and 55 cents sharp are 10 cents apart. Read against
        // concert pitch, they are 45 sharp of one note and 45 flat of the next.
        let tune = melody(&[60.45, 62.55, 64.45, 65.55], 0.25);
        let offset = tuning_offset(&tune, None);
        assert!(offset.abs() >= 0.44, "the offset is {offset}");
        let read: Vec<f32> = tune.iter().map(|note| (note.pitch - offset).round()).collect();
        let whole_tone_then_whole_tone_then_semitone = [read[1] - read[0], read[2] - read[1], read[3] - read[2]];
        assert_eq!(whole_tone_then_whole_tone_then_semitone, [2.0, 2.0, 1.0]);
    }

    #[test]
    fn long_notes_weigh_more_in_the_tuning_offset() {
        let tune = vec![note(0.0, 3.0, 60.2), note(3.0, 3.1, 62.0)];
        assert!((tuning_offset(&tune, None) - 0.2).abs() < 0.011);
    }

    #[test]
    fn one_wrong_note_does_not_move_the_tuning_offset() {
        let mut tune = melody(&[60.3, 62.3, 64.3, 65.3, 67.3, 69.3], 0.25);
        tune.push(note(1.5, 1.75, 71.0));
        assert!((tuning_offset(&tune, None) - 0.3).abs() < 0.011);
    }

    #[test]
    fn the_tuning_offset_fits_the_take_to_the_key() {
        // 40 cents above C#, which C major does not have. Against semitones
        // the note is a sharp C#. In C major it can only be a flat D.
        let one_note = vec![note(0.0, 1.0, 61.4)];
        assert!((tuning_offset(&one_note, None) - 0.4).abs() < 0.011);
        assert!(tuning_offset(&one_note, Some(C_MAJOR)) <= -0.49);
    }

    #[test]
    fn a_melody_sung_40_cents_flat_keeps_its_key() {
        let flat: Vec<f32> = [69.0, 72.0, 71.0, 69.0, 64.0, 65.0, 64.0, 62.0, 60.0, 62.0, 64.0, 69.0]
            .iter()
            .map(|pitch| pitch - 0.4)
            .collect();
        assert_eq!(estimate_key(&melody(&flat, 0.25)), Some(A_MINOR));
    }

    #[test]
    fn the_same_time_on_every_pitch_class_gives_no_key() {
        let all_twelve: Vec<f32> = (60..72).map(|pitch| pitch as f32).collect();
        assert_eq!(estimate_key(&melody(&all_twelve, 0.1)), None);
    }

    #[test]
    fn too_few_pitch_classes_give_no_key() {
        let two = melody(&[60.0, 62.0, 60.0, 62.0, 60.0, 62.0, 60.0, 62.0], 0.5);
        assert_eq!(estimate_key(&two), None);
        // Octaves of one pitch class are still one pitch class.
        let octaves = melody(&[60.0, 62.0, 72.0, 74.0, 48.0, 50.0], 0.5);
        assert_eq!(estimate_key(&octaves), None);
    }

    #[test]
    fn less_than_one_second_of_notes_gives_no_key() {
        let short = melody(&[60.0, 62.0, 64.0, 65.0, 67.0], 0.19);
        assert_eq!(estimate_key(&short), None);
        let enough = melody(&[60.0, 62.0, 64.0, 65.0, 67.0], 0.2);
        assert!(estimate_key(&enough).is_some());
    }

    #[test]
    fn no_notes_or_unusable_notes_give_no_key() {
        assert_eq!(estimate_key(&[]), None);
        let unusable = [note(0.0, 5.0, f32::NAN), note(1.0, 1.0, 60.0), note(3.0, 2.0, 62.0), note(0.0, f64::NAN, 64.0)];
        assert_eq!(estimate_key(&unusable), None);
    }
}
