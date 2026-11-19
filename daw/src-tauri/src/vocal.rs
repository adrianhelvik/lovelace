//! The vocal editor's view of a take: what was sung and what the edit makes of it.

use std::path::Path;

use lovelace::audio::sample::SampleData;
use lovelace_vocal::{hz_to_midi, plan, scale, PlannedNote, VocalEdit, HOP_SECONDS};
use serde::Serialize;

/// What the vocal editor draws for one take.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VocalView {
    /// Length of the take, in seconds.
    pub duration: f64,
    /// Seconds between two frames of `sung` and `target`.
    pub hop: f64,
    /// The pitch of each frame as sung, in MIDI numbers with fractions. `None`
    /// where the frame is unvoiced.
    pub sung: Vec<Option<f32>>,
    /// The pitch of each frame after the edit, in the same form as `sung`.
    pub target: Vec<Option<f32>>,
    /// The notes the edit works with.
    pub notes: Vec<PlannedNote>,
    /// The key the take seems to be in, such as `"A minor"`.
    pub key: Option<String>,
}

/// MIDI pitch of each frame of a frequency track. A frequency of `0.0` marks an
/// unvoiced frame.
fn midi_track(hz: &[f32]) -> Vec<Option<f32>> {
    hz.iter().map(|&hz| (hz > 0.0).then(|| hz_to_midi(hz))).collect()
}

/// Analyse the WAV or MP3 file at `path` and plan `edit` on it. Without an edit, the
/// plan changes nothing.
///
/// The decoded file and its analysis are cached, so a call with another edit
/// for the same file only runs the plan.
pub fn vocal_view_impl(path: &str, edit: Option<VocalEdit>) -> Result<VocalView, String> {
    let sample = lovelace::audio::sample::load_audio_cached(Path::new(path))
        .map_err(|error| format!("failed to read the audio file: {error}"))?;
    let analysis = lovelace::audio::vocal::analysis(&sample);
    let plan = plan::plan(&analysis, &edit.unwrap_or_default());
    Ok(VocalView {
        duration: duration_seconds(&sample),
        hop: HOP_SECONDS,
        sung: midi_track(&analysis.f0),
        target: midi_track(&plan.f0),
        notes: plan.notes,
        key: scale::estimate_key(&analysis.notes).map(|key| key.to_string()),
    })
}

fn duration_seconds(sample: &SampleData) -> f64 {
    sample.length_samples as f64 / sample.sample_rate as f64
}

/// The `vocal_view` command. The analysis of a long take takes seconds, so it
/// runs on a worker thread and the event loop stays free.
#[tauri::command]
pub async fn vocal_view(path: String, edit: Option<VocalEdit>) -> Result<VocalView, String> {
    tauri::async_runtime::spawn_blocking(move || vocal_view_impl(&path, edit))
        .await
        .map_err(|error| format!("vocal view join: {error}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use lovelace_vocal::testing::{sing, SungNote, Voice};
    use serde::Deserialize;

    const SAMPLE_RATE: u32 = 44_100;

    /// A fresh directory with `take.wav`, holding `samples` as mono audio.
    fn directory_with_take(tag: &str, samples: &[f32]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("lovelace_daw_vocal_{tag}_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        lovelace::write_wav(dir.join("take.wav"), samples, SAMPLE_RATE, 1).expect("write take.wav");
        dir
    }

    fn sine(seconds: f64) -> Vec<f32> {
        (0..(SAMPLE_RATE as f64 * seconds) as usize)
            .map(|i| 0.4 * (std::f32::consts::TAU * 220.0 * i as f32 / SAMPLE_RATE as f32).sin())
            .collect()
    }

    #[derive(Deserialize)]
    struct Fixture {
        name: String,
        text: String,
        edit: VocalEdit,
    }

    #[test]
    fn the_language_reads_every_fixture_text_as_its_edit() {
        let fixtures: Vec<Fixture> =
            serde_json::from_str(include_str!("../../src/vocalFixtures.json")).expect("read vocalFixtures.json");
        assert!(!fixtures.is_empty());
        let dir = directory_with_take("fixtures", &sine(0.5));

        for fixture in fixtures {
            let source = format!("sample s = {}", fixture.text);
            let edits = lovelace::vocal_edits_in(&source, Some(&dir))
                .unwrap_or_else(|error| panic!("fixture \"{}\" failed to run: {error}", fixture.name));
            assert_eq!(edits, vec![fixture.edit], "fixture \"{}\": {}", fixture.name, fixture.text);
        }
    }

    /// Half a second of 440 Hz as a mono MP3 file.
    fn mp3_fixture() -> String {
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/sine_440_mono.mp3").to_string()
    }

    #[test]
    fn the_view_of_an_mp3_take_has_its_length_and_its_pitch() {
        let view = vocal_view_impl(&mp3_fixture(), None).expect("the MP3 take must open");
        assert!((view.duration - 0.5).abs() < 0.03, "the take is 0.5 s long, and the view says {} s", view.duration);
        let mut sung: Vec<f32> = view.sung.iter().flatten().copied().collect();
        assert!(sung.len() > 50, "most frames of a steady tone have a pitch, and {} do", sung.len());
        sung.sort_by(f32::total_cmp);
        let median = sung[sung.len() / 2];
        assert!((median - 69.0).abs() < 0.1, "the tone is A4 (69), and the view says {median}");
    }

    #[test]
    fn the_duration_and_the_waveform_of_an_mp3_file_can_be_read() {
        let seconds = crate::read_audio_duration(mp3_fixture()).expect("the duration of the MP3 file");
        assert!((seconds - 0.5).abs() < 0.03, "the file is 0.5 s long, and the command says {seconds} s");
        let peaks = crate::read_audio_peaks(mp3_fixture(), 32).expect("the waveform of the MP3 file");
        assert_eq!(peaks.left.len(), 32);
        assert!(peaks.right.is_none(), "a mono file has one waveform");
        assert!(peaks.left.iter().any(|&peak| peak > 0.1), "a tone is not silence");
    }

    #[derive(Deserialize)]
    struct DropFixture {
        name: String,
        key: Option<lovelace_vocal::Key>,
        harmony: i32,
        transpose: f32,
        dropped: f32,
        pitch: f32,
    }

    #[test]
    fn the_engine_sounds_every_dropped_block_where_it_was_dropped() {
        let fixtures: Vec<DropFixture> = serde_json::from_str(include_str!("../../src/vocalDropFixtures.json"))
            .expect("read vocalDropFixtures.json");
        assert!(!fixtures.is_empty());

        // One second of a steady A4, found as one note.
        let frames = lovelace_vocal::frame_count(SAMPLE_RATE as usize, SAMPLE_RATE);
        let analysis = lovelace_vocal::Analysis {
            sample_rate: SAMPLE_RATE,
            f0: vec![440.0; frames],
            energy: vec![0.1; frames],
            notes: vec![lovelace_vocal::Note { start: 0.0, end: 1.0, pitch: 69.0 }],
        };

        for fixture in fixtures {
            let edit = VocalEdit {
                key: fixture.key,
                harmony: fixture.harmony,
                transpose: lovelace_vocal::Curve::constant(fixture.transpose),
                notes: vec![lovelace_vocal::NoteEdit {
                    at: 0.0,
                    length: 1.0,
                    pitch: Some(fixture.pitch),
                    ..Default::default()
                }],
                ..VocalEdit::default()
            };
            let plan = plan::plan(&analysis, &edit);
            assert_eq!(plan.notes.len(), 1, "fixture \"{}\"", fixture.name);
            let block = plan.notes[0].target;
            let heard = hz_to_midi(plan.f0[frames / 2]);
            assert!(
                (block - fixture.dropped).abs() < 1e-3,
                "fixture \"{}\": the block is drawn at {block}, and it was dropped at {}",
                fixture.name,
                fixture.dropped
            );
            assert!(
                (heard - fixture.dropped).abs() < 1e-2,
                "fixture \"{}\": the note sounds at {heard}, and it was dropped at {}",
                fixture.name,
                fixture.dropped
            );
        }
    }

    /// A session with one audio clip whose audio expression is `audio`.
    fn session_with_audio_clip(audio: &str) -> crate::session::Session {
        let source = "sample clip_0 = file(\"/tmp/x.wav\")\n\
                      section main {\n  clip_0 at beat(0)\n}\n\
                      song s {\n  structure { main }\n}\n\
                      play(s)\n";
        let mut session = crate::lace_import::import_lace_source(source, None).expect("import the placeholder");
        let clips: Vec<_> = session
            .tracks
            .iter_mut()
            .flat_map(|track| track.clips.iter_mut())
            .filter(|clip| clip.audio.is_some())
            .collect();
        assert_eq!(clips.len(), 1, "the placeholder has one audio clip");
        for clip in clips {
            clip.audio = Some(audio.to_string());
        }
        session
    }

    fn audio_of_the_only_clip(session: &crate::session::Session) -> String {
        let audio: Vec<_> = session
            .tracks
            .iter()
            .flat_map(|track| track.clips.iter())
            .filter_map(|clip| clip.audio.clone())
            .collect();
        assert_eq!(audio.len(), 1, "one audio clip expected, found {audio:?}");
        audio.into_iter().next().expect("one clip")
    }

    #[test]
    fn a_clip_keeps_its_vocal_call_when_the_project_is_written_as_lace_and_read_back() {
        let audio = "trim(vocal(file(\"/tmp/x.wav\"), key: \"A minor\", tune: 0.8, formant: line { 0: 0, 1.5: 3 }, \
                     notes: [{ at: 1.2, length: 0.45, pitch: 62 }]), 1, 2)";
        let session = session_with_audio_clip(audio);

        let emitted = session.to_lace().expect("emit");
        assert!(emitted.contains(&format!("sample clip_0 = {audio}")), "the call must be written verbatim:\n{emitted}");

        let imported = crate::lace_import::import_lace_source(&emitted, None).expect("import the emitted source");
        assert_eq!(audio_of_the_only_clip(&imported), audio);

        // A second round writes the same text again.
        assert_eq!(imported.to_lace().expect("emit again"), emitted);
    }

    #[test]
    fn a_clip_keeps_the_vocal_call_of_every_fixture_when_the_project_is_written_and_read_back() {
        let fixtures: Vec<Fixture> =
            serde_json::from_str(include_str!("../../src/vocalFixtures.json")).expect("read vocalFixtures.json");
        for fixture in fixtures {
            let audio = fixture.text.replace("take.wav", "/tmp/x.wav");
            let emitted = session_with_audio_clip(&audio).to_lace().expect("emit");
            let imported = crate::lace_import::import_lace_source(&emitted, None).expect("import");
            assert_eq!(audio_of_the_only_clip(&imported), audio, "fixture \"{}\"", fixture.name);
        }
    }

    #[test]
    fn a_view_of_a_missing_file_is_an_error() {
        let error = vocal_view_impl("/nonexistent/lovelace/take.wav", None).expect_err("must fail");
        assert!(error.starts_with("failed to read the audio file"), "{error}");
    }

    #[test]
    fn midi_track_marks_unvoiced_frames_as_none() {
        let track = midi_track(&[0.0, 440.0, 0.0, 880.0]);
        assert_eq!(track, vec![None, Some(69.0), None, Some(81.0)]);
    }

    // Waiting for the engine: the tests below call analysis, planning and key estimation.

    #[test]
    fn a_view_of_a_sung_take_has_one_pitch_per_frame_and_the_notes_that_were_sung() {
        let seconds = 2.0;
        let notes = [SungNote::steady(0.2, 0.6, 57.0), SungNote::steady(1.0, 0.7, 60.0)];
        let performance = sing(&Voice::ah(), &notes, seconds, SAMPLE_RATE);
        let dir = directory_with_take("view", &performance.audio);
        let path = dir.join("take.wav");

        let view = vocal_view_impl(path.to_str().expect("utf-8 path"), None).expect("view");

        let frames = lovelace_vocal::frame_count(performance.audio.len(), SAMPLE_RATE);
        assert_eq!(view.sung.len(), frames);
        assert_eq!(view.target.len(), frames);
        assert_eq!(view.hop, HOP_SECONDS);
        assert!((view.duration - seconds).abs() < 1e-3, "duration {}", view.duration);

        assert_eq!(view.notes.len(), 2, "two notes were sung: {:?}", view.notes);
        for (found, sung) in view.notes.iter().zip(&notes) {
            assert!((found.start - sung.start).abs() < 0.05, "start {} for a note at {}", found.start, sung.start);
            assert!((found.sung - sung.pitch).abs() < 0.1, "sung {} for a note at {}", found.sung, sung.pitch);
            assert!(!found.edited);
        }

        let silent_frame = (0.1 / HOP_SECONDS) as usize;
        let sounding_frame = (0.5 / HOP_SECONDS) as usize;
        assert_eq!(view.sung[silent_frame], None);
        let sung_pitch = view.sung[sounding_frame].expect("a sounding frame is voiced");
        assert!((sung_pitch - 57.0).abs() < 0.1, "pitch {sung_pitch}");
    }

    #[test]
    fn a_view_with_an_edit_moves_the_target_but_not_the_sung_pitch() {
        let performance = sing(&Voice::ah(), &[SungNote::steady(0.2, 1.0, 57.3)], 1.5, SAMPLE_RATE);
        let dir = directory_with_take("view_edit", &performance.audio);
        let path = dir.join("take.wav");
        let path = path.to_str().expect("utf-8 path");
        let edit = VocalEdit { transpose: lovelace_vocal::Curve::constant(12.0), ..VocalEdit::default() };

        let plain = vocal_view_impl(path, None).expect("plain view");
        let shifted = vocal_view_impl(path, Some(edit)).expect("edited view");

        let frame = (0.7 / HOP_SECONDS) as usize;
        assert_eq!(plain.sung, shifted.sung);
        let before = plain.target[frame].expect("voiced");
        let after = shifted.target[frame].expect("voiced");
        assert!((after - before - 12.0).abs() < 0.05, "target moved from {before} to {after}");
    }
}
