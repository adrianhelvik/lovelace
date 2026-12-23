//! Bind pins and selectors with the same tokenizer the singer uses. In
//! particular, the puff of air in /tʰ/ is never a second editable sound.

use super::ipa::{self, Phonation};
use super::notation::Selector;
use super::{Score, Syllable};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Sound {
    symbol: char,
    phonation: Phonation,
    aspirated: bool,
    syllabic: bool,
}

fn sounds(text: &str) -> Result<Vec<(usize, Sound)>, String> {
    if text.chars().count() > 8192 {
        return Err("a pronunciation takes at most 8192 IPA characters".into());
    }
    let score = Score {
        segments: vec![Syllable {
            ipa: text.into(),
            ..Syllable::default()
        }
        .into()],
        ..Score::default()
    };
    let phones = ipa::parse(&score)?;
    Ok(phones
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.pause() && !p.aspiration)
        .map(|(i, p)| {
            (
                p.spelling_end,
                Sound {
                    symbol: p.symbol,
                    phonation: p.phonation,
                    aspirated: phones.get(i + 1).is_some_and(|next| next.aspiration),
                    syllabic: p.syllabic,
                },
            )
        })
        .collect())
}

/// Resolve an index or a unique normalized sound. Stress and duration
/// describe the performance, so /i/ also matches /ˈiː/.
pub fn phone_index(ipa: &str, selector: &Selector) -> Result<usize, String> {
    let row = sounds(ipa)?;
    match selector {
        Selector::Index(i) if *i < row.len() => Ok(*i),
        Selector::Index(i) => Err(format!(
            "/{ipa}/ has {} sounds, counted from zero. There is no phone({i}).",
            row.len()
        )),
        Selector::Sound(text) => {
            let query = sounds(text)?;
            let [(_, sound)] = query.as_slice() else {
                return Err(format!("phone({text:?}) needs exactly one sound"));
            };
            let mut found = row.iter().enumerate().filter(|(_, (_, s))| s == sound);
            let Some((first, _)) = found.next() else {
                return Err(format!("there is no /{text}/ in /{ipa}/"));
            };
            if let Some((second, _)) = found.next() {
                return Err(format!(
                    "more than one /{text}/ matches in /{ipa}/. Choose an index such as phone({first}) or phone({second})."
                ));
            }
            Ok(first)
        }
    }
}

/// Strip inline durations before tokenizing. A bracket inside a diphthong,
/// affricate or aspirated stop then fails the complete-sound boundary test.
/// The host interprets each duration at the tempo of the render call.
pub fn inline_pins(text: &str) -> Result<(String, Vec<(usize, String)>), String> {
    let mut clean = String::with_capacity(text.len());
    let mut pins = Vec::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('[') {
        clean.push_str(before);
        let (value, tail) = after
            .split_once(']')
            .ok_or("missing ] after a phone duration")?;
        let literal = value.trim();
        // A word is a direction for the speaker, such as [softly].
        if literal.starts_with(char::is_alphabetic) {
            clean.push_str(&format!("[{literal}]"));
            rest = tail;
            continue;
        }
        if literal.is_empty() || literal.contains('[') {
            return Err("write one duration such as [60ms] after a sound".into());
        }
        pins.push((clean.len(), literal.to_owned()));
        rest = tail;
    }
    clean.push_str(rest);
    if clean.matches(']').count() != clean.matches('[').count() {
        return Err("unexpected ] in a pronunciation".into());
    }
    let row = sounds(&clean)?;
    let mut previous = None;
    for (index, literal) in &mut pins {
        *index = row
            .binary_search_by_key(index, |(end, _)| *end)
            .map_err(|_| {
                format!(
                    "[{literal}] must follow a complete sound. Keep /eɪ/, /tʃ/ and /tʰ/ together."
                )
            })?;
        if previous == Some(*index) {
            return Err(format!("phone({index}) has two duration pins"));
        }
        previous = Some(*index);
    }
    Ok((clean, pins))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_count_compounds_and_skip_punctuation_and_stress() {
        let (ipa, pins) = inline_pins(" tʰ[94ms]ˈɪl, t͡ʃˈeɪ[0.5beats]n").unwrap();
        assert_eq!(ipa, " tʰˈɪl, t͡ʃˈeɪn");
        assert_eq!(pins, [(0, "94ms".into()), (4, "0.5beats".into())]);
        // A word in brackets is a direction and no length.
        let (ipa, pins) = inline_pins("[a little sad] tˈaɪ[94ms]").unwrap();
        assert_eq!(ipa, "[a little sad] tˈaɪ");
        assert_eq!(pins, [(1, "94ms".into())]);
        for text in [
            "e[1s]ɪ",
            "t[60ms]ʃ",
            "t[85ms]ʰ",
            "ɑ [50ms]",
            "ɑ[1s][1s]",
            "[1s]æ",
        ] {
            assert!(inline_pins(text).is_err(), "{text}");
        }
    }

    #[test]
    fn selectors_match_aliases_but_keep_phonation_and_aspiration_distinct() {
        let lookup =
            |key: &str| phone_index("tˈiː tʰi̤ t͡ʃɪŋ", &Selector::Sound(key.into())).unwrap();
        for (i, sound) in ["t", "i", "tʰ", "i̤", "ʧ", "ɪ", "ŋ"].iter().enumerate() {
            assert_eq!(lookup(sound), i);
        }
        let message = phone_index("sɪs", &Selector::Sound("s".into())).unwrap_err();
        assert!(message.contains("phone(0)") && message.contains("phone(2)"));
    }
}
