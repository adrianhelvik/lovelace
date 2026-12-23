//! English IPA to timed sounds. The compact symbols for vowel glides are
//! internal. Diphthongs, affricates and aspirated stops each have one
//! editable index in a score.

use std::str::Chars;

use lovelace_voice::Mood;

use super::{PhoneEdit, Score, Segment, Syllable};

pub(super) const VOWELS: &str = "iɪɛæɑɒɔʊuʌəɚɜaeoAIOWY";
const SIMPLE: &str = "iɪɛæɑɒɔʊuʌəɚɜaeopbtdkɡfvθðszʃʒhmnŋlɹjwɾʔʧʤ";
const NONSYLLABIC: char = '\u{032f}';

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum LengthMark {
    ExtraShort,
    #[default]
    Normal,
    HalfLong,
    Long,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Phonation {
    #[default]
    Modal,
    Breathy,
    Creaky,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Phone<'a> {
    pub symbol: char,
    /// Byte immediately after the complete sound in its row's IPA spelling.
    pub spelling_end: usize,
    pub block: usize,
    pub word_start: bool,
    pub stress: f32,
    pub length_mark: LengthMark,
    pub phonation: Phonation,
    /// A syllabic nasal can carry a tune with the mouth still closed.
    pub syllabic: bool,
    // The internal /h/ release of the preceding stop.
    pub aspiration: bool,
    pub punctuation: Option<char>,
    pub rest: f64,
    pub edit: Option<&'a PhoneEdit>,
    /// Set by a direction like `[softly]`, until the next one.
    pub mood: Mood,
}

impl Phone<'_> {
    pub fn vowel(&self) -> bool {
        VOWELS.contains(self.symbol)
    }

    pub fn nucleus(&self) -> bool {
        self.syllabic || self.vowel()
    }

    pub fn diphthong(&self) -> bool {
        matches!(self.symbol, 'A' | 'I' | 'O' | 'W' | 'Y')
    }

    pub fn pause(&self) -> bool {
        self.symbol == ' '
    }
}

pub(super) fn parse(score: &Score) -> Result<Vec<Phone<'_>>, String> {
    let mut phones = Vec::new();
    let mut mood = Mood::default();
    for (block, segment) in score.segments.iter().enumerate() {
        match segment {
            Segment::Rest(seconds) | Segment::Inhale { seconds, .. } => {
                phones.push(pause(block, *seconds));
            }
            Segment::Syllable(syllable) => {
                let start = phones.len();
                read_block(syllable, block, &mut mood, &mut phones)
                    .map_err(|why| format!("{} {why}", score.location(block)))?;
                if phones.len() == start {
                    return Err(format!("segment {} needs a sound in ipa", block + 1));
                }
            }
        }
    }
    if !phones.iter().any(|p| !p.pause())
        && !score
            .segments
            .iter()
            .any(|s| matches!(s, Segment::Inhale { .. }))
    {
        return Err("needs at least one spoken or sung sound".into());
    }
    Ok(phones)
}

fn pause(block: usize, rest: f64) -> Phone<'static> {
    Phone {
        symbol: ' ',
        block,
        rest,
        ..Phone::default()
    }
}

fn read_block<'a>(
    syllable: &'a Syllable,
    block: usize,
    mood: &mut Mood,
    phones: &mut Vec<Phone<'a>>,
) -> Result<(), String> {
    let source = syllable.ipa.trim_end();
    let mut text = source.chars();
    let mut word_start = true;
    let mut stress = 0.0;
    let mut pending_pause = 0.0;
    let mut indices = Vec::new();
    while let Some(c) = text.next() {
        let next = text.clone().next();
        match c {
            // Another mark is extra stress: /ˈˈ/ leans on the word, /ˈˈˈ/ more.
            'ˈ' if stress >= 1.0 => {
                stress = f32::min(stress + 0.5, 2.0);
                continue;
            }
            'ˈ' | 'ˌ' => {
                stress = if c == 'ˈ' { 1.0 } else { 0.55 };
                continue;
            }
            'ː' | ':' | 'ˑ' | '\u{0306}' => {
                return Err(format!(
                    "needs a sound immediately before length mark {c:?}"
                ));
            }
            'ʰ' => {
                return Err(
                    "needs /p/, /t/, or /k/ immediately before the aspiration mark /ʰ/".into(),
                );
            }
            '\u{0329}' | '\u{030d}' => {
                return Err("needs /m/, /n/ or /ŋ/ before the syllabic mark".into());
            }
            NONSYLLABIC => {
                return Err(
                    "needs the second vowel of a diphthong immediately before the nonsyllabic mark"
                        .into(),
                );
            }
            '\u{0324}' | '\u{0330}' => {
                return Err("needs a vowel or sonorant immediately before a phonation mark".into());
            }
            c if c.is_whitespace() => {
                word_start = true;
                continue;
            }
            '[' => {
                let rest = text.as_str();
                let end = rest.find(']').ok_or("is missing ] after a direction")?;
                *mood = Mood::read(&rest[..end])?;
                text = rest[end + 1..].chars();
                word_start = true;
                continue;
            }
            // A dot inside a word divides syllables. A trailing dot ends a sentence.
            '.' if next.is_some_and(|c| !c.is_whitespace() && c != '/') => continue,
            ',' | ';' | '.' | '!' | '?' | '…' | '—' => {
                if let Some(last) = phones.last_mut().filter(|p| p.block == block) {
                    last.punctuation = Some(c);
                    pending_pause = match c {
                        ',' => 0.14,
                        ';' | '—' => 0.23,
                        '…' => 0.42,
                        _ => 0.29,
                    };
                }
                word_start = true;
                continue;
            }
            '/' => continue,
            '-' => {
                word_start = false;
                continue;
            }
            _ => {}
        }
        if pending_pause > 0.0 {
            phones.push(pause(block, pending_pause));
            pending_pause = 0.0;
        }
        let (phone, aspirated) = read_phone(c, &mut text)?;
        indices.push(phones.len());
        phones.push(Phone {
            block,
            spelling_end: source.len() - text.as_str().len(),
            word_start,
            stress: if phone.nucleus() {
                std::mem::take(&mut stress)
            } else {
                0.0
            },
            mood: *mood,
            ..phone
        });
        if aspirated {
            phones.push(Phone {
                symbol: 'h',
                block,
                length_mark: phone.length_mark,
                aspiration: true,
                ..Phone::default()
            });
        }
        word_start = false;
    }
    if stress != 0.0 {
        return Err("needs a vowel after a stress mark".into());
    }
    for edit in &syllable.phones {
        let Some(&position) = indices.get(edit.index) else {
            return Err(format!(
                "has no phone at index {}. There are {} sounds, counted from zero.",
                edit.index,
                indices.len()
            ));
        };
        if edit.offglide.is_some() && !phones[position].diphthong() {
            return Err(format!(
                "offglide on phone({}) needs a diphthong",
                edit.index
            ));
        }
        if phones[position].edit.replace(edit).is_some() {
            return Err(format!("edits phone {} twice", edit.index));
        }
        if let Some(release) = phones.get_mut(position + 1).filter(|p| p.aspiration) {
            release.edit = Some(edit);
        }
    }
    Ok(())
}

fn read_phone(c: char, text: &mut Chars<'_>) -> Result<(Phone<'static>, bool), String> {
    // Some editors compose the combining diacritic with its vowel. In both
    // spellings a marked vowel before another vowel is a separate sound.
    let (symbol, mut first_mark) = match c {
        'ă' => ('a', Some('\u{0306}')),
        'ĕ' => ('e', Some('\u{0306}')),
        'ĭ' => ('i', Some('\u{0306}')),
        'ŏ' => ('o', Some('\u{0306}')),
        'ŭ' => ('u', Some('\u{0306}')),
        'ḛ' => ('e', Some('\u{0330}')),
        'ḭ' => ('i', Some('\u{0330}')),
        'ṵ' => ('u', Some('\u{0330}')),
        'ṳ' => ('u', Some('\u{0324}')),
        _ => (read_symbol(c, text)?, None),
    };
    let mut phone = Phone {
        symbol,
        ..Phone::default()
    };
    if phone.diphthong() && text.as_str().starts_with(NONSYLLABIC) {
        text.next();
        if text.as_str().starts_with(NONSYLLABIC) {
            return Err("marks the diphthong offglide as nonsyllabic twice".into());
        }
    }
    let mut aspirated = false;
    let diacritic = |c: char| {
        matches!(
            c,
            'ʰ' | 'ː' | ':' | 'ˑ' | '\u{0306}' | '\u{0324}' | '\u{0330}' | '\u{0329}' | '\u{030d}'
        )
    };
    while let Some(mark) = first_mark.take().or_else(|| {
        if text.as_str().starts_with(diacritic) {
            text.next()
        } else {
            None
        }
    }) {
        if matches!(mark, '\u{0329}' | '\u{030d}') {
            if !matches!(symbol, 'm' | 'n' | 'ŋ') {
                return Err(format!(
                    "supports the syllabic mark on /m/, /n/ or /ŋ/, got /{symbol}/"
                ));
            }
            if phone.syllabic {
                return Err(format!("marks /{symbol}/ as syllabic twice"));
            }
            phone.syllabic = true;
            continue;
        }
        if matches!(mark, '\u{0324}' | '\u{0330}') {
            if !phone.vowel() && !"mnŋlɹwj".contains(symbol) {
                return Err(format!(
                    "needs a vowel or sonorant for phonation, got /{symbol}/"
                ));
            }
            if phone.phonation != Phonation::Modal {
                return Err(format!("has more than one phonation mark on /{symbol}/"));
            }
            phone.phonation = if mark == '\u{0324}' {
                Phonation::Breathy
            } else {
                Phonation::Creaky
            };
            continue;
        }
        if mark == 'ʰ' {
            if !matches!(symbol, 'p' | 't' | 'k') {
                return Err(format!(
                    "cannot aspirate /{symbol}/ with /ʰ/. Use /pʰ/, /tʰ/, or /kʰ/."
                ));
            }
            if aspirated {
                return Err(format!("marks aspiration twice on /{symbol}/"));
            }
            aspirated = true;
            continue;
        }
        if phone.length_mark != LengthMark::Normal {
            return Err(format!("has more than one length mark on /{symbol}/"));
        }
        phone.length_mark = match mark {
            'ˑ' => LengthMark::HalfLong,
            '\u{0306}' => LengthMark::ExtraShort,
            _ => LengthMark::Long,
        };
    }
    Ok((phone, aspirated))
}

fn read_symbol(c: char, text: &mut Chars<'_>) -> Result<char, String> {
    let next = text.clone().next();
    if matches!(next, Some('͡' | '͜')) {
        text.next();
        return pair(c, text.next())
            .ok_or_else(|| format!("has an unsupported tied sound after {c}"));
    }
    if let Some(sound) = pair(c, next) {
        text.next();
        return Ok(sound);
    }
    match c {
        'g' => Ok('ɡ'),
        'r' => Ok('ɹ'),
        'ɐ' => Ok('ʌ'),
        // eSpeak NG uses this weak vowel in words like "between".
        'ᵻ' => Ok('ɪ'),
        'ɝ' => Ok('ɚ'),
        'ɫ' => Ok('l'),
        c if SIMPLE.contains(c) => Ok(c),
        _ => Err(format!(
            "has unsupported IPA symbol {c:?}. Try English IPA such as \"stˈeɪ wɪð miː\"."
        )),
    }
}

pub(super) fn pair(first: char, second: Option<char>) -> Option<char> {
    match (first, second?) {
        ('e', 'ɪ') => Some('A'),
        ('a' | 'ɑ', 'ɪ') => Some('I'),
        ('o' | 'ə', 'ʊ') => Some('O'),
        ('a' | 'ɑ', 'ʊ') => Some('W'),
        ('ɔ', 'ɪ') => Some('Y'),
        ('t', 'ʃ') => Some('ʧ'),
        ('d', 'ʒ') => Some('ʤ'),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score(ipa: &str, phones: Vec<PhoneEdit>) -> Score {
        Score {
            segments: vec![Syllable {
                ipa: ipa.into(),
                phones,
                ..Syllable::default()
            }
            .into()],
            ..Score::default()
        }
    }

    #[test]
    fn each_aspirated_stop_shares_its_edit_with_its_release() {
        for stop in ['p', 't', 'k'] {
            let ipa = format!("/ˈ{stop}ʰɪl!/");
            let score = score(
                &ipa,
                vec![
                    PhoneEdit {
                        index: 0,
                        length: Some(0.094),
                        gain: 4.0,
                        bend: -2.0,
                        breath: Some(0.8),
                        ..PhoneEdit::default()
                    },
                    PhoneEdit {
                        index: 2,
                        length: Some(0.090),
                        ..PhoneEdit::default()
                    },
                ],
            );
            let phones = parse(&score).unwrap();
            assert_eq!(
                phones.iter().map(|p| p.symbol).collect::<String>(),
                format!("{stop}hɪl")
            );
            assert!(phones[0].word_start);
            assert!(!phones[1].word_start);
            assert!(phones[1].aspiration);
            let stop_edit = phones[0].edit.unwrap();
            assert!(std::ptr::eq(stop_edit, phones[1].edit.unwrap()));
            assert_eq!(stop_edit.gain, 4.0);
            assert_eq!(stop_edit.bend, -2.0);
            assert_eq!(stop_edit.breath, Some(0.8));
            assert_eq!(phones[2].stress, 1.0);
            assert!(phones[2].edit.is_none());
            assert_eq!(phones[3].edit.unwrap().index, 2);
            assert_eq!(phones[3].punctuation, Some('!'));
        }
    }

    #[test]
    fn a_direction_lasts_through_the_rows_after_it() {
        let mut score = score("aɪ [softly] hˈɪɹ ju.", Vec::new());
        score.segments.push(
            Syllable {
                ipa: "[very angry] nˈoʊ".into(),
                ..Syllable::default()
            }
            .into(),
        );
        score.segments.insert(
            1,
            Syllable {
                ipa: "stˈeɪ".into(),
                ..Syllable::default()
            }
            .into(),
        );
        let moods: Vec<_> = parse(&score).unwrap().iter().map(|p| (p.symbol, p.mood)).collect();
        let mood = |name| Mood::read(name).unwrap();
        let expected = [
            ("I", Mood::default()),
            ("hɪɹjustA", mood("softly")),
            ("nO", mood("very angry")),
        ];
        let expected: Vec<_> = expected
            .into_iter()
            .flat_map(|(sounds, mood)| sounds.chars().map(move |c| (c, mood)))
            .collect();
        assert_eq!(moods, expected);
    }

    #[test]
    fn an_unknown_direction_is_named_with_the_known_ones() {
        let why = parse(&score("[sofly] jˈɛs", Vec::new())).unwrap_err();
        assert!(why.contains("[sofly]") && why.contains("softly"), "{why}");
        assert!(parse(&score("[softly jˈɛs", Vec::new())).unwrap_err().contains(']'));
    }

    #[test]
    fn a_nonsyllabic_mark_keeps_the_diphthong_as_one_sound() {
        let marked = score("aʊ̯ aɪ̯ eɪ̯ ɔɪ̯ oʊ̯", Vec::new());
        let phones = parse(&marked).unwrap();
        assert_eq!(phones.iter().map(|p| p.symbol).collect::<String>(), "WIAYO");
        assert!(phones.iter().all(|p| p.nucleus()));
        for misplaced in ["̯aʊ", "a̯ʊ", "a.ʊ̯", "ʊ̯", "aʊ̯̯", "t͡ʃ̯"] {
            assert!(parse(&score(misplaced, Vec::new()))
                .unwrap_err()
                .contains("nonsyllabic"));
        }
    }

    #[test]
    fn length_marks_apply_to_complete_phones() {
        use LengthMark::{ExtraShort, HalfLong, Long, Normal};

        let score = score("/tʰˑ t͡ʃˑ eɪː aɪ: ăɪ a\u{0306}ɪ/", Vec::new());
        let phones = parse(&score).unwrap();
        let marked = phones
            .iter()
            .map(|p| (p.symbol, p.length_mark))
            .collect::<Vec<_>>();
        assert_eq!(
            marked,
            [
                ('t', HalfLong),
                ('h', HalfLong),
                ('ʧ', HalfLong),
                ('A', Long),
                ('I', Long),
                ('a', ExtraShort),
                ('ɪ', Normal),
                ('a', ExtraShort),
                ('ɪ', Normal),
            ]
        );
    }

    #[test]
    fn misplaced_and_duplicate_marks_identify_the_problem() {
        for (ipa, message) in [
            ("ʰæ", "immediately before the aspiration mark"),
            ("t ʰæ", "immediately before the aspiration mark"),
            ("mʰæ", "cannot aspirate /m/"),
            ("tʰʰæ", "marks aspiration twice on /t/"),
            ("ˑæt", "immediately before length mark"),
            ("i ː", "immediately before length mark"),
            ("iːˑ", "more than one length mark on /i/"),
        ] {
            let error = parse(&score(ipa, Vec::new())).unwrap_err();
            assert!(
                error.starts_with("segment 1 ") && error.contains(message),
                "{error}"
            );
        }
    }
}
