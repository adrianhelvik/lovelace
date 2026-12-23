use lovelace::ast::{Expr, Item};
use lovelace::hir::lower::LowerCtx;
use lovelace::{compile, Parser, RuntimeError, Value, VM};

fn run(source: &str) -> Result<VM, RuntimeError> {
    let parsed = Parser::parse(source);
    assert!(parsed.is_ok(), "{:?}", parsed.errors);
    let program = LowerCtx::new().lower_program(&parsed.ast.unwrap()).unwrap();
    let chunk = compile(&program).unwrap();
    let mut vm = VM::new().with_audio(lovelace::AudioConfig {
        sample_rate: 48_000.0,
        block_size: 256,
        channels: 2,
        max_voices: 8,
    });
    vm.set_gc_threshold(1);
    vm.run(&chunk)?;
    Ok(vm)
}

#[test]
fn the_phrase_guide_runs_without_a_voice_pack() {
    let mut source = String::new();
    for block in include_str!("../examples/voice/phrases.md")
        .split("```lovelace\n")
        .skip(1)
    {
        let (example, _) = block.split_once("```").expect("unterminated example");
        source.push_str(example);
        source.push('\n');
    }
    source.push_str("const turn_time = voice_plan(out_loud).rows[0].offglide");
    let vm = run(&source).unwrap();
    assert_eq!(vm.get_global("turn_time"), Some(&Value::Float(0.74)));
}

#[test]
fn phrase_and_gesture_remain_available_as_ordinary_names() {
    let vm = run(r#"
        const gesture = 8
        const phrase = 2
        fn echo(phrase, gesture) { phrase / gesture }
        const result = echo(phrase: gesture, gesture: phrase)
        "#)
    .unwrap();
    assert!(matches!(
        vm.get_global("result"),
        Some(Value::Int(4) | Value::Float(4.0))
    ));
}

#[test]
fn declarations_retain_original_ipa_locations_and_native_note_values() {
    let source = r#"phrase home {
  /* an early consonant */ "Home" /h[60ms]oʊm[80ms]/ A3:4 @land G3:1/8
}"#;
    let parsed = Parser::parse(source);
    assert!(parsed.is_ok(), "{:?}", parsed.errors);
    let program = parsed.ast.unwrap();
    let item = &program.items[0];
    assert_eq!(
        &source[item.span.start.offset..item.span.end.offset],
        source
    );
    let Item::Const(phrase) = &item.node else {
        panic!("expected immutable phrase")
    };
    let Expr::Object(fields) = &phrase.value.node else {
        panic!("expected phrase object")
    };
    let (_, rows) = fields
        .iter()
        .find(|(key, _)| key.node == "\0phrase")
        .unwrap();
    let Expr::Array(rows) = &rows.node else {
        panic!("expected rows")
    };
    let Expr::Object(fields) = &rows[0].node else {
        panic!("expected row")
    };
    let (_, ipa) = fields.iter().find(|(key, _)| key.node == "ipa").unwrap();
    assert!(matches!(&ipa.node, Expr::String(ipa) if ipa == "h[60ms]oʊm[80ms]"));
    assert_eq!(
        &source[ipa.span.start.offset..ipa.span.end.offset],
        "/h[60ms]oʊm[80ms]/"
    );
    let (_, lengths) = fields.iter().find(|(key, _)| key.node == "length").unwrap();
    let Expr::Array(lengths) = &lengths.node else {
        panic!("expected note lengths")
    };
    assert!(matches!(lengths[0].node, Expr::Integer(4)));
    assert!(matches!(lengths[1].node, Expr::Ratio { num: 1, denom: 8 }));
}

#[test]
fn the_score_renders_native_units_keeps_note_labels_and_instantiates_a_later_gesture() {
    let source = r#"
        ctx tempo = 120
        const note_time = 0.5beats
        const depth = 0.08

        phrase home {
          @first "Home" /h[60ms]oʊm/ A3:4 @land G3:(note_time) [open(0.5, peak: 0.4)] {
            @land..coda { vibrato: 0 -> 0.1 }
            phone("m") { length: 80ms, gain: -4db }
          }
          rest 0.5beats
          @last /mi/ E3:1/8
          @first.start..@last.end { gain: 0db -> -2db }
        }
        gesture open(peak = 0.3) smooth {
          0% { breath: base }
          at start + 70ms { breath: (peak / 2 + depth) }
          100% { breath: base }
        }

        sample result = sing(home, rate: 2, voice: { model: "tract" })
    "#;
    let vm = run(source).unwrap();
    let Some(Value::Sample(sample)) = vm.get_global("result") else {
        panic!("expected sample")
    };
    assert_eq!(sample.data.length_samples, 15_000);
    assert!(sample.data.buffer.iter().any(|sample| sample.abs() > 0.01));
}

#[test]
fn a_lyric_without_ipa_is_read_as_english() {
    let take = |rows: &str| {
        let source = format!(
            "ctx tempo = 120\nphrase lyric {{\n{rows}\n}}\n\
             gesture sway(depth = 0.3) {{ vibrato: depth }}\n\
             sample result = sing(lyric, voice: {{ model: \"ada\" }})"
        );
        let vm = run(&source).unwrap_or_else(|e| panic!("{rows}: {e:?}"));
        let Some(Value::Sample(sample)) = vm.get_global("result") else {
            panic!("expected sample")
        };
        sample.data.buffer.to_vec()
    };
    assert_eq!(
        take("\"Hear\" C4:2 [sway(0.5)]\n\"the\" D4:4\n\"rain\" E4:2 { vibrato: 0.2 }"),
        take("/hˈɪɹ/ C4:2 [sway(0.5)]\n/ðə/ D4:4\n/ɹˈeɪn/ E4:2 { vibrato: 0.2 }"),
    );
    // Written sounds always win over the lyric.
    assert_eq!(take("\"rain\" /mˈi/ E4:2"), take("/mˈi/ E4:2"));

    let Err(failure) = run("phrase lyric { \"...\" }\nsample result = speak(lyric)") else {
        panic!("there is nothing to say");
    };
    assert!(format!("{failure:?}").contains("as English"), "{failure:?}");
}

#[test]
fn speak_reads_plain_words() {
    let take = |line: &str| {
        let vm = run(&format!("sample result = speak({line}, voice: {{ model: \"ada\" }})"))
            .unwrap_or_else(|e| panic!("{line}: {e:?}"));
        let Some(Value::Sample(sample)) = vm.get_global("result") else {
            panic!("expected sample")
        };
        sample.data.buffer.to_vec()
    };
    assert_eq!(take("text: \"Did you hear?\""), take("\"dɪd ju hˈɪɹ?\""));

    for (call, expected) in [
        ("speak(\"mi\", text: \"me\")", "not both"),
        ("speak(text: 4)", "a string"),
        ("speak(text: \"...\")", "as English"),
        ("sing(text: \"Hello\")", "a note for each lyric"),
    ] {
        let Err(failure) = run(&format!("sample result = {call}")) else {
            panic!("{call} should fail");
        };
        assert!(format!("{failure:?}").contains(expected), "{call}: {failure:?}");
    }
}

#[test]
fn syntax_requires_row_line_breaks_and_explicit_speech_durations() {
    for (source, expected) in [
        ("phrase voice { /mi/ /noʊ/ }", "comma or newline"),
        ("phrase voice { /mi/ :4 }", "duration needs a unit"),
        ("phrase voice { /mi/ A3:0.25 }", "note needs a duration"),
        ("phrase voice { /mi\n }", "close the IPA pronunciation"),
    ] {
        let parsed = Parser::parse(source);
        assert!(
            parsed
                .errors
                .iter()
                .any(|error| error.message.contains(expected)),
            "{source:?}: {:?}",
            parsed.errors
        );
    }
}

#[test]
fn malformed_phone_pins_and_gesture_arguments_report_the_authored_location() {
    for (pronunciation, block, expected) in [
        ("h[60]oʊm", "", "unit-bearing duration"),
        (
            "h[60ms]oʊm",
            r#"{ phone("h") { length: 50ms } }"#,
            "already has an explicit length",
        ),
        ("hoʊm", "[open(peak: -6db)]", "like its default"),
        (
            "hoʊm",
            "[open(unknown: 0.3)]",
            "unknown gesture parameter unknown",
        ),
        ("hoʊm", "[open(1.5)]", "use a value from 0 to 1"),
    ] {
        let source = format!(
            r#"gesture open(peak = 0.3) {{ breath: peak }}
            phrase home {{ /{pronunciation}/ A3:1beat {block} }}
            sample result = sing(home, voice: {{ model: "tract" }})"#
        );
        let message = run(&source).err().expect("invalid score").message;
        assert!(
            message.contains(expected) && message.contains("at 2:"),
            "{message}"
        );
    }
}

#[test]
fn the_composer_can_query_the_actual_landing_before_rendering() {
    let vm = run(r#"
        ctx tempo = 90
        phrase home {
            @word "Home" /h[60ms]oʊm[80ms]/ B3:0.5beats C4:0.25beats @land A3:1.25beats {
                @land..coda {
                    0% { vibrato: 0 }
                    60% { vibrato: 0.42 }
                    100% { vibrato: 0 }
                }
            }
        }
        const fast = voice_plan(home, tempo: 120)
        const slow = voice_plan(home)
        const first_peak = slow.movements[0].knots.vibrato[1]
        const second_peak = fast.movements[0].knots.vibrato[1]
        const landing = fast.rows[0].named.land
        const release = fast.rows[0].coda
        const word = fast.rows[0].caption
        sample result = sing(home, tempo: 120)
    "#)
    .unwrap();
    for (field, seconds) in [
        ("first_peak", 0.952),
        ("second_peak", 0.702),
        ("landing", 0.375),
        ("release", 0.92),
    ] {
        assert_eq!(vm.get_global(field), Some(&Value::Float(seconds)));
    }
    assert_eq!(vm.get_global("word").unwrap().as_string(), Some("Home"));
    assert!(
        matches!(vm.get_global("result"), Some(Value::Sample(s)) if s.data.length_samples == 24_000)
    );
}

#[test]
fn spans_can_anchor_to_a_phone_offglide() {
    let vm = run(r#"
        phrase call {
            rest 200ms
            @word /aʊ̯[700ms]t[100ms]/ A3:300ms E3:500ms {
                phone("aʊ") { offglide: 180ms }
                vowel..offglide { breath: 0.05 -> 0.1 }
            }
            /aɪ̯/ A3:400ms
            @word.offglide..@word.coda { gain: 0db -> -2db }
        }
        const plan = voice_plan(call, rate: 2)
        const offglide = plan.rows[1].offglide
        const local_end = plan.movements[0].end
        const qualified_start = plan.movements[1].start
        const unpinned = plan.rows[2].offglide
        const array_plan = voice_plan([{
            ipa: "aʊt", length: 800ms,
            phones: [{index: 0, length: 700ms, offglide: 180ms}, {index: 1, length: 100ms}]
        }], rate: 2)
        const array_offglide = array_plan.rows[0].offglide
    "#)
    .unwrap();
    for name in ["offglide", "local_end", "qualified_start"] {
        assert_eq!(vm.get_global(name), Some(&Value::Float(0.36)), "{name}");
    }
    assert_eq!(vm.get_global("unpinned"), Some(&Value::None));
    assert_eq!(vm.get_global("array_offglide"), Some(&Value::Float(0.26)));

    let error = run(r#"
        phrase call { /aʊ̯/ A3:400ms { offglide..end { breath: 0.1 } } }
        const plan = voice_plan(call)
    "#)
    .err()
    .unwrap();
    assert!(error.message.contains("explicit offglide duration"));
}

#[test]
fn a_local_clock_changes_musical_offsets_but_leaves_elapsed_offsets_alone() {
    let vm = run(r#"
        ctx tempo = 90
        ctx time = 4/4
        phrase clock {
            /mi/ A3:1bar {
                beat + 80ms..beat + 1beat { breath: 0.05 -> 0.1 }
            }
        }
        const take = voice_plan(clock, tempo: 120, meter: 3/4, rate: 2)
        const total = take.length
        const elapsed = take.movements[0].start
        const musical = take.movements[0].end
        const original = voice_plan(clock).length
    "#)
    .unwrap();
    assert_eq!(vm.get_global("total"), Some(&Value::Float(0.75)));
    assert_eq!(vm.get_global("elapsed"), Some(&Value::Float(0.08)));
    assert_eq!(vm.get_global("musical"), Some(&Value::Float(0.25)));
    assert_eq!(vm.get_global("original"), Some(&Value::Float(8.0 / 3.0)));
}

#[test]
fn an_inaudible_gesture_leaves_the_array_performance_intact() {
    let vm = run(r#"
        ctx tempo = 120
        gesture rise smooth { bend: -0.6 -> 0.1 -> 0, breath += 0.3 }
        phrase wait {
            "Wait" /w[65ms]eɪt[70ms]/ B3:4 @turn A3:8 [rise(0)] {
                phone("t") { gain: -2db }
            }
        }
        sample written = sing(wait)
        sample array_take = sing([{
            ipa: "weɪt", pitch: [B3, A3], length: [500ms, 250ms],
            phones: [{index: 0, length: 65ms}, {index: 2, length: 70ms, gain: -2db}]
        }])
    "#)
    .unwrap();
    let [Some(Value::Sample(written)), Some(Value::Sample(array))] =
        [vm.get_global("written"), vm.get_global("array_take")]
    else {
        panic!("expected two samples");
    };
    assert_eq!(written.data.length_samples, 18_000);
    assert!(written.data.buffer == array.data.buffer);
}

#[test]
fn a_spoken_row_in_sing_requires_an_explicit_delivery() {
    let score = r#"phrase call { /hɛloʊ/ :420ms { sung: 0 } }
        sample result = sing(call)"#;
    let vm = run(score).unwrap();
    assert!(
        matches!(vm.get_global("result"), Some(Value::Sample(s)) if s.data.length_samples == 10_080)
    );
    let error = run(&score.replace("{ sung: 0 }", "")).err().unwrap();
    assert!(error.message.contains("needs a pitch"));
    for (argument, word) in [("tempo: 0", "tempo"), ("meter: 4", "meter")] {
        let source = score.replace("sing(call)", &format!("sing(call, {argument})"));
        assert!(run(&source).err().unwrap().message.contains(word));
    }
}

#[test]
fn a_hum_can_accelerate_its_vibrato_without_repeating_the_consonant() {
    let vm = run(r#"
        gesture quicken(amount = 0.6hz) smooth {
            vibrato: 0 -> 0.35 -> 0.2
            vibrato_rate += (-amount) -> 0hz -> amount
        }
        phrase hum {
            /m̩/ A3:450ms C4:350ms B3:700ms [quicken(amount: 1hz)]
        }
        const singer = { vibrato_rate: 5.5hz, fluctuation: 0.08 }
        const landing = voice_plan(hum, voice: singer).movements[0].knots.vibrato_rate[1]
        sample take = sing(hum, voice: singer)
    "#)
    .unwrap();
    assert_eq!(vm.get_global("landing"), Some(&Value::Float(0.75)));
    assert!(
        matches!(vm.get_global("take"), Some(Value::Sample(s)) if s.data.length_samples == 36_000)
    );
}
