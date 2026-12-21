use lovelace::{render_to_samples_capped, RenderConfig, RenderError};

const SAMPLE_RATE: usize = 24_000;

fn render(expression: &str) -> Result<Vec<f32>, RenderError> {
    let source = format!(
        "ctx tempo = 90\n\
         sample voice_clip = {expression}\n\
         song tune {{ section main {{ voice_clip at beat(0) }} }}\n\
         play(tune)\n"
    );
    let config = RenderConfig {
        sample_rate: SAMPLE_RATE as f64,
        duration_seconds: 1.8,
        channels: 2,
        rng_seed: Some(0),
    };
    render_to_samples_capped(&source, &config)
}

fn peak(audio: &[f32], start: f64, end: f64) -> f32 {
    let frame = |time: f64| (time * SAMPLE_RATE as f64) as usize;
    audio[frame(start) * 2..frame(end) * 2]
        .iter()
        .map(|sample| sample.abs())
        .fold(0.0, f32::max)
}

#[test]
fn ipa_with_stress_and_length_marks_renders_as_a_sample() {
    let audio = render(r#"speak("stˈeɪ wɪð miː.", voice: { pitch: 145hz, breath: 0.2 })"#)
        .expect("render IPA speech");
    assert!(audio.iter().all(|sample| sample.is_finite()));
    assert!(peak(&audio, 0.0, 0.75) > 0.01);
}

#[test]
fn resampling_preserves_the_last_word_and_the_end_of_the_song() {
    // A 24 kHz phrase this long exceeds the ten-second effects tail if
    // its source frames are mistaken for 48 kHz output frames.
    let source = r#"
        ctx tempo = 120
        phrase echoes {
            "Here" /hɪɹ/ :500ms
            rest 11.5s
            "Here" /hɪɹ/ :500ms
            rest 11.5s
            "Here" /hɪɹ/ :500ms
        }
        sample voice_clip = speak(echoes)
        song tune { section part { voice_clip at beat(1) } }
        play(tune)
    "#;
    for rate in [16_000, 44_100, 48_000] {
        let config = RenderConfig {
            sample_rate: rate as f64,
            duration_seconds: 0.0,
            channels: 2,
            rng_seed: Some(0),
        };
        let audio = lovelace::render_to_samples(source, &config).unwrap();
        let end = 25 * rate;
        // One beat (500 ms) precedes the phrase. The engine leaves another
        // 400 ms for release after the last word.
        assert_eq!(audio.len() / 2, end + rate * 2 / 5, "{rate} Hz");
        let last_word = &audio[2 * (end - rate / 2)..2 * end];
        assert!(
            last_word.iter().any(|sample| sample.abs() > 0.05),
            "{rate} Hz"
        );
    }
}

#[test]
fn the_weak_vowel_in_an_espeak_draft_is_accepted() {
    let draft = render(r#"speak("bᵻtwˈiːn ˌʌs")"#).unwrap();
    let edited = render(r#"speak("bɪtwˈiːn ˌʌs")"#).unwrap();
    assert_eq!(draft, edited);
}

#[test]
fn a_sung_phrase_resolves_beat_lengths_at_the_declaration_tempo() {
    let audio = render(
        r#"sing(phrase: [
            { ipa: "mɑ", length: 240ms, pitch: A3 },
            { rest: 1beat },
            { ipa: "uː", length: 400ms, pitch: [220hz, 60, E4] }
        ], voice: { vibrato: 0 })"#,
    )
    .expect("render sung phrase");
    assert!(peak(&audio, 0.04, 0.20) > 0.01);
    assert!(peak(&audio, 0.35, 0.82) < 0.0001);
    assert!(peak(&audio, 0.97, 1.25) > 0.01);
}

#[test]
fn sustain_support_accepts_a_unit_interval_number_only_on_the_voice() {
    let sing = |support: &str| {
        render(&format!(
            r#"sing([{{ ipa: "ɑ", length: 600ms, pitch: A3 }}], voice: {{ support: {support} }})"#
        ))
    };
    for support in ["0", "0.7", "1"] {
        sing(support).unwrap();
    }
    for support in ["-0.1", "1.1"] {
        assert!(sing(support)
            .unwrap_err()
            .to_string()
            .contains("voice support must be between 0 and 1"));
    }
    assert!(sing(r#""strong""#)
        .unwrap_err()
        .to_string()
        .contains("voice support needs a number"));
    assert!(
        render(r#"sing([{ ipa: "ɑ", length: 600ms, pitch: A3, support: 0.7 }])"#)
            .unwrap_err()
            .to_string()
            .contains(r#"segment 1 does not know the field "support""#)
    );
}

#[test]
fn an_aspirated_stop_uses_one_index_and_can_start_before_the_beat() {
    let phrase = |voice: &str, edit: &str| {
        render(&format!(
            r#"sing([
                {{ ipa: "miˑ", pitch: C4, length: 500ms }},
                {{ ipa: "tʰɪ̤l", pitch: D4, length: 500ms, {edit}
                   roughness: line {{ 0: 0, 0.45: 0.15 }},
                   phones: [{{ index: 0, length: 94ms }}, {{ index: 2, roughness: 0.25 }}] }}
            ], voice: {{ consonant_lead: {voice} }})"#
        ))
    };
    let early = phrase("1", "").unwrap();
    let late = phrase("0", "").unwrap();
    assert!(early != late);
    assert!(late == phrase("1", "consonant_lead: 0,").unwrap());
    assert!(early == phrase("0", "consonant_lead: 1,").unwrap());
    assert!(phrase("1.2", "")
        .unwrap_err()
        .to_string()
        .contains("voice consonant_lead"));
}

#[test]
fn a_curve_and_phone_edit_change_the_render() {
    let plain = render(r#"speak([{ ipa: "sɑ", length: 400ms }])"#).expect("render plain speech");
    let edited = render(
        r#"speak(gain: line { 0s: -18db, 1s: -12db }, ipa: [
            { ipa: "sɑ", length: 400ms, phones: [{ index: 0, length: 50ms, gain: -9db }] }
        ])"#,
    )
    .expect("render edited speech");
    assert!(peak(&edited, 0.0, 0.4) > 0.001);
    assert!(peak(&edited, 0.0, 0.4) < peak(&plain, 0.0, 0.4) * 0.5);
    assert_eq!(
        peak(&edited, 0.41, 1.8),
        0.0,
        "the gain curve must not reach the speakers"
    );
}

#[test]
fn a_phrase_sung_curve_can_be_overridden_on_one_segment() {
    let audio = render(
        r#"speak(sung: line { 0s: 0, 900ms: 1 }, phrase: [
            { sung: 0, ipa: "wɛl", length: 350ms },
            { ipa: "ɑ", length: 600ms, pitch: [A3, C4], breath: line { 0s: 0, 500ms: 0.4 },
              metal: 0.2, density: 0.5, twang: line { 0s: 0, 500ms: 0.2 } }
        ], voice: { tension: line { 0s: 0, 900ms: 0.3 }, overshoot: 0.1, preparation: 0.2 })"#,
    )
    .expect("render speech blending into song");
    assert!(peak(&audio, 0.04, 0.30) > 0.01);
    assert!(peak(&audio, 0.45, 0.85) > 0.01);
}

#[test]
fn a_timed_inhale_fills_the_gap_between_syllables() {
    let render_gap = |gap: &str| {
        render(&format!(
            r#"sing([
                {{ ipa: "mɑ", length: 200ms, pitch: A3 }},
                {gap},
                {{ ipa: "u", length: 200ms, pitch: A3 }}
            ])"#
        ))
        .expect("render timed gap")
    };
    let rest = render_gap("{ rest: 220ms }");
    let inhale = render_gap("{ inhale: 220ms, gain: -2db }");
    assert!(peak(&rest, 0.24, 0.38) < 0.0001);
    assert!(peak(&inhale, 0.24, 0.38) > 0.0001);
    assert!(peak(&inhale, 0.46, 0.58) > 0.01);
    assert!(inhale == render_gap("{ inhale: 220ms, gain: -2 }"));
}

#[test]
fn a_scalar_gain_can_use_the_decibel_unit() {
    let plain = render(r#"speak("ɑ", gain: -6)"#).expect("render numeric gain");
    let with_unit = render(r#"speak("ɑ", gain: -6db)"#).expect("render decibel gain");
    assert_eq!(plain, with_unit);
}

#[test]
fn individual_note_lengths_add_up_and_the_vowel_is_not_restarted() {
    let audio = render(
        r#"sing([{
            ipa: "neɪm", pitch: [C4, D4, A3], length: [0.5beats, 250ms, 1beat],
            vibrato: line { 0: 0, 0.5: 0.1, 1: 0.3 }
        }])"#,
    )
    .expect("render an unequal turn");
    for i in 4..21 {
        let start = f64::from(i) * 0.05;
        assert!(peak(&audio, start, start + 0.05) > 0.005);
    }
    assert!(peak(&audio, 1.1, 1.2) > 0.005);
    assert_eq!(peak(&audio, 1.26, 1.8), 0.0);
}

#[test]
fn the_self_contained_example_renders_without_a_voice_pack() {
    let audio = render_to_samples_capped(
        include_str!("../examples/voice/stay.lace"),
        &RenderConfig {
            sample_rate: SAMPLE_RATE as f64,
            duration_seconds: 6.0,
            ..RenderConfig::default()
        },
    )
    .expect("render the procedural voice");
    assert!(peak(&audio, 0.1, 2.4) > 0.01);
    assert!(peak(&audio, 2.54, 2.83) < 0.0001);
    assert!(peak(&audio, 4.8, 5.6) > 0.01);
}

#[test]
#[ignore = "requires the local voice pack from scripts/install_voices.py"]
fn the_t_in_told_keeps_its_attack_and_headroom() {
    // "I never told you why". Before controlling releases, this particular
    // jump up to E4 drove the stop past full scale for several samples.
    let audio = render(
        r#"sing([
            { ipa: "aɪ", pitch: G3, length: 0.5beats },
            { ipa: "nɛ", pitch: C4, length: 0.75beats },
            { ipa: "-vɚ", pitch: B3, length: 0.5beats },
            { ipa: "toʊld", pitch: E4, length: 1beat },
            { ipa: "ju", pitch: D4, length: 0.5beats },
            { ipa: "waɪ", pitch: [C4, D4, A3], length: [0.75beats, 0.25beats, 1.5beats] }
        ], tempo: 92, voice: { model: "af_heart", vibrato: 0, drift: 0.6 })"#,
    )
    .unwrap();
    let release = peak(&audio, 1.14, 1.19);
    assert!((0.05..0.6).contains(&release), "stop peak {release}");
    assert!(peak(&audio, 1.35, 1.6) > 0.01);
}

#[test]
#[ignore = "requires the local voice pack from scripts/install_voices.py"]
fn the_voice_pack_examples_render_through_the_mixer() {
    let clips = [
        (include_str!("../examples/voice/glass.lace"), 5.0, 0.0),
        (include_str!("../examples/voice/river.lace"), 11.0, 0.0),
        (include_str!("../examples/voice/home.lace"), 6.9, 0.0),
        (
            include_str!("../examples/voice/long-way-round.lace"),
            11.6,
            0.0,
        ),
        (include_str!("../examples/voice/in-a-dream.lace"), 5.5, 0.0),
        (
            include_str!("../examples/voice/four-colours.lace"),
            4.0,
            0.0,
        ),
        (include_str!("../examples/voice/last-train.lace"), 18.0, 0.0),
        (
            include_str!("../examples/voice/can-you-hear-me.lace"),
            9.7,
            0.0,
        ),
        (include_str!("../examples/voice/all-night.lace"), 10.0, 0.0),
        // Let the room decay after the last spoken word.
        (
            include_str!("../examples/voice/a-little-longer.lace"),
            17.2,
            2.5,
        ),
        // The piano answers the last spoken line in the waltz.
        (
            include_str!("../examples/voice/just-like-that.lace"),
            19.8,
            5.0,
        ),
    ];
    for (source, voice_end, tail) in clips {
        let seconds = voice_end + tail;
        let config = RenderConfig {
            sample_rate: SAMPLE_RATE as f64,
            duration_seconds: seconds,
            ..RenderConfig::default()
        };
        let audio = render_to_samples_capped(source, &config).unwrap();
        assert!(audio.iter().all(|x| x.is_finite() && x.abs() < 1.0));
        assert!(peak(&audio, 0.0, 1.0) > 0.01);
        assert!(peak(&audio, voice_end - 1.0, voice_end) > 0.01);
        assert!(peak(&audio, seconds - 0.1, seconds) < 0.0001);
        let bias = audio.iter().copied().sum::<f32>() / audio.len() as f32;
        assert!(bias.abs() < 0.001, "unexpected DC offset of {bias}");
    }
}

#[test]
fn arguments_and_nested_fields_report_their_location() {
    let cases = [
        (
            r#"speak(3)"#,
            "speak() phrase needs an IPA string or an array of syllables",
        ),
        (
            r#"speak("ɑ", voice: { brath: 0.5 })"#,
            r#"speak() voice does not know the field "brath""#,
        ),
        (
            r#"speak("ɑ", voice: { mode: 0.5 })"#,
            "speak() voice mode needs a string",
        ),
        (
            r#"sing([{ length: 300ms, pitch: A3 }])"#,
            r#"sing() segment 1 needs the field "ipa""#,
        ),
        (
            r#"sing([{ rest: 1beat, pitch: A3 }])"#,
            r#"sing() segment 1 does not know the field "pitch""#,
        ),
        (
            r#"sing([{ inhale: 1beat, pitch: A3 }])"#,
            r#"sing() segment 1 does not know the field "pitch""#,
        ),
        (
            r#"speak([{ inhale: 220ms, gain: line { 0s: 0, 1s: -1 } }])"#,
            "speak() segment 1 gain needs a number",
        ),
        (
            r#"speak([{ ipa: "ɑ", phones: [{ index: 0.5 }] }])"#,
            "speak() segment 1 phones edit 1 index",
        ),
        (
            r#"sing([{ ipa: "ɑ", length: 300ms, pitch: [C4, "E4"] }])"#,
            "sing() segment 1 pitch note 2",
        ),
        (
            r#"sing([{ ipa: "ɑ", length: [1beat], pitch: [C4, E4] }])"#,
            "sing() segment 1 needs one length per pitch",
        ),
        (
            r#"sing([{ ipa: "ɑ", length: 1beat, pitch: [] }])"#,
            "sing() segment 1 pitch needs at least one note",
        ),
        (
            r#"speak("ɑ", volume: 1)"#,
            "`speak` has no parameter `volume`",
        ),
    ];
    for (expression, expected) in cases {
        let error = render(expression).expect_err(expression).to_string();
        assert!(error.contains(expected), "{expression}\n{error}");
    }
}
