use lovelace::hir::lower::LowerCtx;
use lovelace::{compile, AudioConfig, AudioEngine, Parser, RuntimeError, VM};

const SOURCE: &str = "
synth tone = sine(@pitch) -> adsr(0.01, 0.1, 0.6, 0.1)
pattern short = { C4:4 }
pattern long = { C3:1 >> G3:1 }
group melody { }
track lead {
  tone plays short
  group: melody
}
track bass {
  tone plays long
  solo_safe: true
}
section intro { lead:1bars + bass:2bars }
section reprise { lead:1bars }
section ending { bass:2bars }
song tune { ctx tempo = 120  structure { intro >> reprise >> ending } }
play(tune)
";

fn prepare(source: &str, solo: &[&str], mute: &[&str]) -> Result<AudioEngine, RuntimeError> {
    let parsed = Parser::parse(source);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    let program = LowerCtx::new().lower_program(&parsed.ast.unwrap()).unwrap();
    let chunk = compile(&program).unwrap();
    let mut vm = VM::new().with_audio(AudioConfig {
        sample_rate: 8000.0,
        ..AudioConfig::default()
    });
    let selectors = |names: &[&str]| {
        names
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>()
    };
    vm.set_audition(&selectors(solo), &selectors(mute));
    vm.run(&chunk)?;
    Ok(vm.audio.take().unwrap())
}

#[test]
fn soloing_a_group_keeps_the_sections_and_render_minimum_in_place() {
    let full = prepare(SOURCE, &[], &[]).unwrap();
    let solo = prepare(SOURCE, &["melody"], &[]).unwrap();

    assert_eq!(solo.named_sections.len(), 3);
    for (section, original) in solo.named_sections.iter().zip(&full.named_sections) {
        assert_eq!(section.start_sample, original.start_sample);
        assert_eq!(section.end_sample, original.end_sample);
    }
    assert_eq!(solo.named_sections[1].start_sample, 32_000);
    assert_eq!(solo.song_duration_samples, full.song_duration_samples);
    assert!(solo.scheduler().last_event_time() < full.scheduler().last_event_time());
}

#[test]
fn mute_wins_over_solo_and_written_mutes_still_apply() {
    let source = SOURCE.replace("group: melody", "group: melody\n  mute: true");
    let solo = prepare(&source, &["lead", "bass"], &["bass"]).unwrap();

    assert_eq!(solo.scheduler().last_event_time(), 0);
    assert_eq!(solo.named_sections[1].start_sample, 32_000);
    assert!(solo.song_duration_samples.unwrap() > 32_000);
}

#[test]
fn an_unknown_selector_lists_names_from_the_played_song() {
    let error = prepare(SOURCE, &[], &["base"]).err().unwrap().to_string();

    assert!(error.contains("--mute"));
    for name in ["base", "bass", "lead", "melody"] {
        assert!(error.contains(&format!("`{name}`")), "{error}");
    }
}

#[test]
fn audition_requires_a_played_song() {
    let source = SOURCE.replace("play(tune)", "");
    let error = prepare(&source, &["lead"], &[]).err().unwrap().to_string();

    assert!(
        error.contains("require a song played with play()"),
        "{error}"
    );
}
