//! Turn ordinary text into sounds. Most words come from the CMU
//! Pronouncing Dictionary. A word it lacks is built from known parts, or
//! read by rule. Text between slashes is IPA, for when spelling won't do.

use std::sync::OnceLock;

use crate::{Mood, Sound, Voice};

/// Little words that are usually said without an accent.
const FUNCTION: &str = " a an the of to in on at by for from with and or but if as is was were be been am are it its he she his her him they them their we our us you your i me my that this these those had has have do did does not no so than then there which who whom what when where will would could should can may might must ";

struct Dictionary {
    codes: Vec<&'static str>,
    entries: &'static [u8],
    /// Every 64th word, and where it starts.
    index: Vec<(String, usize)>,
}

const EVERY: usize = 64;

impl Dictionary {
    fn get() -> &'static Self {
        static DICTIONARY: OnceLock<Dictionary> = OnceLock::new();
        DICTIONARY.get_or_init(|| {
            let bytes: &[u8] = include_bytes!("../voices/english.words");
            let count = usize::from(bytes[8]);
            let mut at = 9;
            let codes = (0..count)
                .map(|_| {
                    let length = bytes[at..].iter().position(|&b| b == 0).expect("a sound name");
                    let code = std::str::from_utf8(&bytes[at..at + length]).expect("a sound name");
                    at += length + 1;
                    code
                })
                .collect();
            let mut dictionary = Self {
                codes,
                entries: &bytes[at..],
                index: Vec::new(),
            };
            let mut index = Vec::new();
            let mut at = 0;
            let mut word = Vec::new();
            for count in 0.. {
                let start = at;
                let Some(_) = dictionary.next(&mut at, &mut word) else {
                    break;
                };
                if count % EVERY == 0 {
                    index.push((String::from_utf8_lossy(&word).into_owned(), start));
                }
            }
            dictionary.index = index;
            dictionary
        })
    }

    /// Read one entry into `word` and return its sounds.
    fn next(&self, at: &mut usize, word: &mut Vec<u8>) -> Option<&'static [u8]> {
        let &head = self.entries.get(*at)?;
        let (shared, rest) = (usize::from(head >> 4), usize::from(head & 15));
        word.truncate(shared);
        word.extend_from_slice(&self.entries[*at + 1..*at + 1 + rest]);
        let start = *at + 1 + rest;
        let length = 1 + self.entries[start..].iter().position(|b| b & 0x80 != 0)?;
        *at = start + length;
        Some(&self.entries[start..start + length])
    }

    fn look(&self, word: &str) -> Option<Vec<String>> {
        let block = self
            .index
            .partition_point(|(first, _)| first.as_str() <= word)
            .checked_sub(1)?;
        let mut at = self.index[block].1;
        let mut current = Vec::new();
        for _ in 0..EVERY {
            let sounds = self.next(&mut at, &mut current)?;
            if current == word.as_bytes() {
                return Some(
                    sounds
                        .iter()
                        .map(|&b| self.codes[usize::from(b & 0x7f)].to_owned())
                        .collect(),
                );
            }
        }
        None
    }
}

/// Sounds of a word in ARPABET, with a stress digit on each vowel.
fn pronounce(word: &str) -> Vec<String> {
    let dictionary = Dictionary::get();
    let mut sounds = dictionary
        .look(word)
        .or_else(|| ending(dictionary, word))
        .or_else(|| compound(dictionary, word))
        .unwrap_or_else(|| spell(word));
    // The dictionary has “here” and “near” with two vowels. They rhyme.
    for i in 1..sounds.len() {
        if sounds[i] == "r" && sounds[i - 1].starts_with("iy") {
            sounds[i - 1].replace_range(..2, "ih");
        }
    }
    sounds
}

fn owned(sounds: &[&str]) -> Vec<String> {
    sounds.iter().map(|&s| s.to_owned()).collect()
}

/// A known word with a regular ending.
fn ending(dictionary: &Dictionary, word: &str) -> Option<Vec<String>> {
    let stem = |cut: &str| {
        let base = word.strip_suffix(cut).filter(|b| b.len() > 1)?;
        dictionary
            .look(base)
            .or_else(|| dictionary.look(&format!("{base}e")))
            .or_else(|| {
                let last = base.chars().last()?;
                let short = base.strip_suffix(last)?;
                short.ends_with(last).then(|| dictionary.look(short))?
            })
    };
    for (cut, sounds) in [
        ("ing", &["ih0", "ng"][..]),
        ("in'", &["ax0", "n"]),
        ("ness", &["n", "ax0", "s"]),
        ("less", &["l", "ax0", "s"]),
        ("ly", &["l", "iy0"]),
        ("er", &["er0"]),
        ("y", &["iy0"]),
    ] {
        if let Some(mut base) = stem(cut) {
            base.extend(owned(sounds));
            return Some(base);
        }
    }
    let voiceless = |s: &str| matches!(s, "p" | "t" | "k" | "f" | "th" | "s" | "sh" | "ch");
    if let Some(mut base) = stem("ed") {
        let last = base.last()?.clone();
        base.extend(match last.as_str() {
            "t" | "d" => owned(&["ax0", "d"]),
            l if voiceless(l) => owned(&["t"]),
            _ => owned(&["d"]),
        });
        return Some(base);
    }
    let base = word
        .strip_suffix("'s")
        .or_else(|| word.strip_suffix("s'"))
        .or_else(|| word.strip_suffix('s'))?;
    let mut base = dictionary
        .look(base)
        .or_else(|| dictionary.look(base.strip_suffix('e')?))?;
    let last = base.last()?.clone();
    base.extend(match last.as_str() {
        "s" | "z" | "sh" | "zh" | "ch" | "jh" => owned(&["ax0", "z"]),
        l if voiceless(l) => owned(&["s"]),
        _ => owned(&["z"]),
    });
    Some(base)
}

/// Two known words written as one. The second loses its main stress.
fn compound(dictionary: &Dictionary, word: &str) -> Option<Vec<String>> {
    if !word.is_ascii() {
        return None;
    }
    (3..word.len().saturating_sub(2))
        .rev()
        .find_map(|cut| {
            let mut first = dictionary.look(&word[..cut])?;
            let second = dictionary.look(&word[cut..])?;
            first.extend(second.into_iter().map(|s| s.replace('1', "2")));
            Some(first)
        })
}

/// Letters to sounds, longest first. A guess, good enough for a name.
const RULES: [(&str, &str); 82] = [
    ("tion", "sh ax0 n"),
    ("sion", "zh ax0 n"),
    ("ture", "ch er0"),
    ("ough", "ow"),
    ("eigh", "ey"),
    ("igh", "ay"),
    ("tch", "ch"),
    ("sch", "s k"),
    ("dge", "jh"),
    ("eau", "ow"),
    ("air", "eh r"),
    ("ear", "ih r"),
    ("eer", "ih r"),
    ("our", "ao r"),
    ("oor", "ao r"),
    ("ch", "ch"),
    ("sh", "sh"),
    ("th", "th"),
    ("ph", "f"),
    ("wh", "w"),
    ("ck", "k"),
    ("ng", "ng"),
    ("gh", "g"),
    ("qu", "k w"),
    ("kn", "n"),
    ("wr", "r"),
    ("ar", "aa r"),
    ("er", "er"),
    ("ir", "er"),
    ("ur", "er"),
    ("yr", "er"),
    ("or", "ao r"),
    ("ee", "iy"),
    ("ea", "iy"),
    ("ie", "iy"),
    ("ei", "ey"),
    ("ey", "iy"),
    ("ai", "ey"),
    ("ay", "ey"),
    ("oa", "ow"),
    ("oe", "ow"),
    ("oo", "uw"),
    ("ou", "aw"),
    ("ow", "ow"),
    ("oi", "oy"),
    ("oy", "oy"),
    ("au", "ao"),
    ("aw", "ao"),
    ("ue", "uw"),
    ("ui", "uw"),
    ("ew", "uw"),
    ("aa", "aa"),
    ("ce", "s eh"),
    ("ci", "s ih"),
    ("cy", "s iy"),
    ("a", "ae"),
    ("e", "eh"),
    ("i", "ih"),
    ("o", "aa"),
    ("u", "ah"),
    ("b", "b"),
    ("c", "k"),
    ("d", "d"),
    ("f", "f"),
    ("g", "g"),
    ("h", "hh"),
    ("j", "jh"),
    ("k", "k"),
    ("l", "l"),
    ("m", "m"),
    ("n", "n"),
    ("p", "p"),
    ("q", "k"),
    ("r", "r"),
    ("s", "s"),
    ("t", "t"),
    ("v", "v"),
    ("w", "w"),
    ("x", "k s"),
    ("y", "iy"),
    ("z", "z"),
    ("'", ""),
];

fn vowel(sound: &str) -> bool {
    sound.starts_with(['a', 'e', 'i', 'o', 'u'])
}

fn spell(word: &str) -> Vec<String> {
    let mut sounds: Vec<String> = Vec::new();
    let letters: Vec<char> = word.chars().filter_map(plain).collect();
    let word: String = letters.iter().collect();
    let is_vowel = |c: char| "aeiouy".contains(c);
    let mut at = 0;
    let mut previous = "";
    while at < word.len() {
        let rest = &word[at..];
        // A final e is silent and makes the vowel before it long.
        if rest == "e" && sounds.iter().any(|s| vowel(s)) {
            break;
        }
        let magic = rest.len() == 3
            && rest.ends_with('e')
            && is_vowel(letters[at])
            && !is_vowel(letters[at + 1]);
        let open = rest.len() == 1 && is_vowel(letters[at]);
        let long = match letters[at] {
            'a' if magic => Some("ey"),
            'e' if magic => Some("iy"),
            'i' if magic => Some("ay"),
            'o' if magic || open => Some("ow"),
            'u' if magic || open => Some("uw"),
            'a' if open => Some("ax0"),
            'i' | 'y' if open => Some("iy"),
            'y' if at == 0 => Some("y"),
            _ => None,
        };
        let (length, written) = match long {
            Some(sound) => (1, sound),
            None => RULES
                .iter()
                .find(|(from, _)| rest.starts_with(from))
                .map_or((1, ""), |(from, to)| (from.len(), *to)),
        };
        // Doubled letters are said once.
        if !(length == 1 && previous == &rest[..1] && !is_vowel(letters[at])) {
            sounds.extend(written.split_whitespace().map(str::to_owned));
        }
        previous = &word[at + length - 1..at + length];
        at += length;
    }
    // Most short English words lean on the first vowel.
    let mut first = true;
    for sound in &mut sounds {
        if vowel(sound) && !sound.ends_with('0') {
            sound.push(if first { '1' } else { '0' });
            first = false;
        }
    }
    sounds
}

/// The nearest English letter.
fn plain(c: char) -> Option<char> {
    Some(match c {
        'a'..='z' | '\'' => c,
        'å' | 'ó' | 'ò' | 'ô' | 'õ' => 'o',
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'æ' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'ø' | 'ö' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ñ' => 'n',
        'ç' => 's',
        _ => return None,
    })
}

const IPA: [(&str, &str); 58] = [
    ("tʃ", "ch"),
    ("dʒ", "jh"),
    ("eɪ", "ey"),
    ("aɪ", "ay"),
    ("ɔɪ", "oy"),
    ("aʊ", "aw"),
    ("oʊ", "ow"),
    ("əʊ", "ow"),
    ("ɪə", "ih r"),
    ("i", "iy"),
    ("ɪ", "ih"),
    ("ɛ", "eh"),
    ("e", "eh"),
    ("æ", "ae"),
    ("a", "aa"),
    ("ɑ", "aa"),
    ("ɒ", "aa"),
    ("ɔ", "ao"),
    ("o", "ow"),
    ("ʊ", "uh"),
    ("u", "uw"),
    ("ʌ", "ah"),
    ("ə", "ax"),
    ("ɚ", "er"),
    ("ɝ", "er"),
    ("ɜ", "er"),
    ("p", "p"),
    ("b", "b"),
    ("t", "t"),
    ("ʔ", "t"),
    ("d", "d"),
    ("ɾ", "d"),
    ("k", "k"),
    ("ɡ", "g"),
    ("g", "g"),
    ("f", "f"),
    ("v", "v"),
    ("θ", "th"),
    ("ð", "dh"),
    ("s", "s"),
    ("z", "z"),
    ("ʃ", "sh"),
    ("ʒ", "zh"),
    ("h", "hh"),
    ("m", "m"),
    ("n", "n"),
    ("ŋ", "ng"),
    ("l", "l"),
    ("ɫ", "l"),
    ("ɹ", "r"),
    ("r", "r"),
    ("j", "y"),
    ("w", "w"),
    ("ʧ", "ch"),
    ("ʤ", "jh"),
    ("ː", ""),
    ("ʰ", ""),
    ("ʲ", ""),
];

fn phonetic(word: &str) -> Vec<String> {
    let marked = word.contains(['ˈ', 'ˌ']);
    let mut stress = '0';
    let mut first = true;
    let mut sounds = Vec::new();
    let mut rest = word;
    while let Some(c) = rest.chars().next() {
        match c {
            'ˈ' => stress = '1',
            'ˌ' => stress = '2',
            _ => {}
        }
        let Some((from, to)) = IPA.iter().find(|(from, _)| rest.starts_with(from)) else {
            rest = &rest[c.len_utf8()..];
            continue;
        };
        for sound in to.split_whitespace() {
            let mut sound = sound.to_owned();
            if vowel(&sound) {
                let own = if marked || !first || sound == "ax" { stress } else { '1' };
                sound.push(own);
                stress = '0';
                first = false;
            }
            sounds.push(sound);
        }
        rest = &rest[from.len()..];
    }
    sounds
}

const ONES: [&str; 20] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen",
    "nineteen",
];
const TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

fn count(n: u64, out: &mut Vec<String>) {
    for (size, name) in [
        (1_000_000_000, "billion"),
        (1_000_000, "million"),
        (1000, "thousand"),
        (100, "hundred"),
    ] {
        if n >= size {
            count(n / size, out);
            out.push(name.into());
            if n % size > 0 {
                count(n % size, out);
            }
            return;
        }
    }
    if n < 20 {
        out.push(ONES[n as usize].into());
    } else {
        out.push(TENS[n as usize / 10].into());
        if n % 10 > 0 {
            out.push(ONES[n as usize % 10].into());
        }
    }
}

/// Words that say how much, how many or how often. People lean on them without
/// being told to, as in “the whole street” and “it took four hours”.
const TELLING: &str = " never always even only all every everything everyone everybody nothing nobody nowhere none very really too still whole entire both same completely absolutely totally exactly two three four five six seven eight nine ten twenty fifty hundred thousand million ";

/// Words that open a new clause. In 1,132 sentences read aloud, the reader
/// paused before 55 in 100 of them where nobody had written a comma, if there
/// were at least this many syllables on both sides.
const CLAUSE: &str = " and but or when while because although though until before after since unless where who which whose if ";
const BREATH: usize = 5;

/// A piece of written text, in the order it is read.
enum Piece {
    /// ARPABET sounds of one word, whether it is a little word and how hard
    /// to lean on it.
    Word(Vec<String>, bool, f32),
    /// A word that was already given as IPA.
    Phonetic(String),
    Mark(char),
    /// What is written between square brackets.
    Direction(String),
}

impl Piece {
    fn syllables(&self) -> usize {
        let count = |sounds: &[String]| sounds.iter().filter(|name| stressed(name).1 >= 0).count();
        match self {
            Piece::Word(sounds, ..) => count(sounds),
            Piece::Phonetic(written) => count(&phonetic(written)),
            Piece::Mark(_) | Piece::Direction(_) => 0,
        }
    }

    fn opens_with_consonant(&self) -> bool {
        let consonant = |sounds: &[String]| sounds.first().is_some_and(|name| stressed(name).1 < 0);
        match self {
            Piece::Word(sounds, ..) => consonant(sounds),
            Piece::Phonetic(written) => consonant(&phonetic(written)),
            Piece::Mark(_) | Piece::Direction(_) => false,
        }
    }
}

/// A long sentence without a comma is read with one.
fn breathe(pieces: &mut Vec<Piece>, clauses: &[usize]) {
    for &at in clauses.iter().rev() {
        let mark = |piece: &&Piece| !matches!(piece, Piece::Mark(_));
        let before: usize = pieces[..at].iter().rev().take_while(mark).map(Piece::syllables).sum();
        let after: usize = pieces[at..].iter().take_while(mark).map(Piece::syllables).sum();
        if before >= BREATH && after >= BREATH {
            pieces.insert(at, Piece::Mark(','));
        }
    }
}

fn pieces(text: &str) -> Vec<Piece> {
    let mut pieces: Vec<Piece> = Vec::new();
    let mut leaning = false;
    let (mut clauses, mut weak) = (Vec::new(), Vec::new());
    for (i, part) in text.split('/').enumerate() {
        if i % 2 == 1 {
            let mut rest = part;
            loop {
                let (sounds, after) = rest.split_once('[').unwrap_or((rest, ""));
                pieces.extend(sounds.split_whitespace().map(|w| Piece::Phonetic(w.to_owned())));
                let Some((direction, after)) = after.split_once(']') else {
                    break;
                };
                pieces.push(Piece::Direction(direction.trim().to_owned()));
                rest = after;
            }
            continue;
        }
        let part = part.to_lowercase().replace('’', "'");
        let mut rest = part.as_str();
        while let Some(c) = rest.chars().next() {
            let run =
                |test: &dyn Fn(char) -> bool| rest.find(|c: char| !test(c)).unwrap_or(rest.len());
            let mut end = c.len_utf8();
            if c.is_ascii_digit() {
                end = run(&|c| c.is_ascii_digit() || c == ',');
                let digits: String = rest[..end].chars().filter(char::is_ascii_digit).collect();
                let mut names = Vec::new();
                match digits.parse::<u64>() {
                    Ok(n) if n < 1_000_000_000_000 => count(n, &mut names),
                    _ => names
                        .extend(digits.bytes().map(|d| ONES[usize::from(d - b'0')].to_owned())),
                }
                let lean = if leaning { 1.0 } else { 0.0 };
                pieces.extend(names.iter().map(|name| Piece::Word(pronounce(name), false, lean)));
                // A comma after a number is punctuation.
                if rest[..end].ends_with(',') {
                    pieces.push(Piece::Mark(','));
                }
            } else if c.is_alphabetic() || c == '\'' {
                end = run(&|c| c.is_alphabetic() || c == '\'');
                let full = &rest[..end];
                let bare = full.trim_matches('\'');
                let written = if Dictionary::get().look(full).is_some() { full } else { bare };
                if !written.is_empty() {
                    let is_in = |list: &str| list.contains(&format!(" {written} "));
                    let lean = match (leaning, is_in(TELLING)) {
                        (true, _) => 1.0,
                        (_, true) => 0.5,
                        _ => 0.0,
                    };
                    let mut sounds = pronounce(written);
                    if lean > 0.0 && !sounds.iter().any(|name| name.ends_with('1')) {
                        let first = sounds.iter_mut().find(|name| name.ends_with(['0', '2']));
                        if let Some(name) = first {
                            name.pop();
                            name.push('1');
                        }
                    }
                    if is_in(CLAUSE) {
                        clauses.push(pieces.len());
                    }
                    if written == "to" && !leaning {
                        weak.push(pieces.len());
                    }
                    pieces.push(Piece::Word(sounds, is_in(FUNCTION) && !leaning, lean));
                }
            } else {
                match c {
                    '[' if rest.contains(']') => {
                        end = rest.find(']').unwrap_or(0);
                        pieces.push(Piece::Direction(rest[1..end].trim().to_owned()));
                    }
                    '*' => leaning = !leaning,
                    '.' | '…' | '\n' => pieces.push(Piece::Mark('.')),
                    ',' | ';' | ':' | '—' | '–' | '(' | ')' => pieces.push(Piece::Mark(',')),
                    '?' | '!' => pieces.push(Piece::Mark(c)),
                    _ => {}
                }
            }
            rest = &rest[end..];
        }
    }
    // “To go” has the vowel of “the”, but “to eat” and “who to?” don't.
    for at in weak {
        if pieces.get(at + 1).is_some_and(Piece::opens_with_consonant) {
            if let Piece::Word(sounds, ..) = &mut pieces[at] {
                *sounds = vec!["t".into(), "ax0".into()];
            }
        }
    }
    breathe(&mut pieces, &clauses);
    pieces
}

/// An ARPABET name and its stress digit, or -1 for a consonant.
fn stressed(name: &str) -> (&str, i8) {
    match name.strip_suffix(['0', '1', '2']) {
        Some(base) => (base, name.as_bytes()[name.len() - 1] as i8 - b'0' as i8),
        None => (name, -1),
    }
}

fn letters(name: &str) -> &'static str {
    match name {
        "aa" => "ɑ",
        "er" => "ɚ",
        "ax" => "ə",
        "g" => "ɡ",
        "r" => "ɹ",
        _ => IPA.iter().find(|(_, to)| *to == name).map_or("", |(from, _)| from),
    }
}

/// Look for a direction that [`Mood::read`] doesn't know. The error names it
/// and lists the ones there are.
pub fn check(text: &str) -> Result<(), String> {
    pieces(text)
        .iter()
        .try_for_each(|piece| match piece {
            Piece::Direction(direction) => Mood::read(direction).map(drop),
            _ => Ok(()),
        })
}

/// Write English text in the phonetic alphabet, as a dictionary would.
/// Little words carry no stress mark. Punctuation and directions stay, and a
/// long sentence gets a comma where a reader breathes.
///
/// ```
/// let written = lovelace_voice::transcribe("Did you hear the rain?");
/// assert_eq!(written, "dɪd ju hˈɪɹ ðə ɹˈeɪn?");
/// ```
pub fn transcribe(text: &str) -> String {
    let mut out = String::new();
    for piece in pieces(text) {
        let gap = if out.is_empty() { "" } else { " " };
        match piece {
            Piece::Word(sounds, little, lean) => {
                out += gap;
                let mut before = "";
                for sound in &sounds {
                    let (name, stress) = stressed(sound);
                    // `ɔ.ɪ` in “drawing” is two sounds, and so is `t.ʃ`.
                    if (vowel(before) && vowel(name))
                        || (matches!(before, "t" | "d") && matches!(name, "sh" | "zh"))
                    {
                        out.push('.');
                    }
                    match stress {
                        1 if !little => {
                            // More than one mark is extra stress in IPA.
                            out.extend(std::iter::repeat_n('ˈ', 1 + (2.0 * lean) as usize));
                        }
                        2 if !little => out.push('ˌ'),
                        _ => {}
                    }
                    out += letters(name);
                    before = name;
                }
            }
            Piece::Phonetic(word) => {
                out += gap;
                out += &word;
            }
            Piece::Mark(mark) => {
                if out.ends_with(|c: char| !matches!(c, '.' | ',' | '?' | '!')) {
                    out.push(mark);
                }
            }
            Piece::Direction(direction) => {
                out += gap;
                out += &format!("[{direction}]");
            }
        }
    }
    out
}

impl Voice {
    /// The sounds of some English text. Pauses follow the punctuation. A
    /// part between slashes is IPA, as in `my name is /ˈeɪdʌ/`. A direction
    /// in square brackets sets the mood of what follows, as in `[softly] Come
    /// in.` One that [`Mood::read`] doesn't know changes nothing.
    pub fn read_text(&self, text: &str) -> Vec<Sound> {
        let silence = self.sound("pau").unwrap_or(0);
        let mut sounds: Vec<Sound> = Vec::new();
        let mut word = 0;
        let mut mood = Mood::default();
        for piece in pieces(text) {
            let (spoken, function, lean) = match piece {
                Piece::Word(spoken, little, lean) => (spoken, little, lean),
                Piece::Phonetic(written) => {
                    let marks = written.matches('ˈ').count().min(3);
                    let lean = if written.contains("ˈˈ") { 0.5 * (marks - 1) as f32 } else { 0.0 };
                    (phonetic(&written), false, lean)
                }
                Piece::Mark(mark) => {
                    if let Some(last) = sounds.last_mut().filter(|s| s.symbol != silence) {
                        last.punctuation = Some(mark);
                        let word = last.word;
                        sounds.push(Sound {
                            symbol: silence,
                            word,
                            stress: -1,
                            function: false,
                            lean: 0.0,
                            punctuation: None,
                            mood,
                            note: None,
                        });
                    }
                    continue;
                }
                Piece::Direction(direction) => {
                    mood = Mood::read(&direction).unwrap_or(mood);
                    continue;
                }
            };
            word += 1;
            sounds.extend(spoken.iter().filter_map(|name| {
                let (name, stress) = stressed(name);
                Some(Sound {
                    symbol: self.sound(name)?,
                    word,
                    stress,
                    function,
                    lean: if stress == 1 { lean } else { 0.0 },
                    punctuation: None,
                    mood,
                    note: None,
                })
            }));
        }
        // The line ends in silence anyway.
        if sounds.last().is_some_and(|s| s.symbol == silence) {
            sounds.pop();
        }
        sounds
    }

    /// Some sounds in the phonetic alphabet, to show to a reader.
    pub fn ipa(&self, sounds: &[Sound]) -> String {
        let mut out = String::new();
        if sounds.iter().any(|s| s.stress == 1) {
            out.push('ˈ');
        }
        out.extend(self.names(sounds).map(letters));
        out
    }

    /// ARPABET names of some sounds, to show or to check.
    pub fn names<'a>(&'a self, sounds: &'a [Sound]) -> impl Iterator<Item = &'a str> {
        sounds.iter().map(|s| self.0.names[usize::from(s.symbol)].as_str())
    }
}
