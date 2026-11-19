//! The bridge between a [`SampleData`] and the vocal engine.
//!
//! The engine works on one `Vec<f32>` per channel. A [`SampleData`] holds the
//! channels interleaved. This module converts between the two and keeps the
//! results, because the DAW renders the whole song on every play and every edit:
//!
//! - The analysis of a take (its pitch and notes) depends on the audio only. It
//!   is kept under a hash of the audio, so every edit of one take, and every
//!   clip cut from it, shares one analysis.
//! - A render depends on the audio and the edit. It is kept under the hash of
//!   the audio and the exact text of the edit.

use std::collections::hash_map::DefaultHasher;
use std::hash::Hasher;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use lovelace_vocal::{analysis, plan, render, Analysis, VocalEdit};

use super::cache::ComputeCache;
use super::sample::SampleData;

/// Bytes of rendered audio that the render cache keeps.
const RENDER_BUDGET_BYTES: usize = 256 * 1024 * 1024;
/// Bytes of analysis data that the analysis cache keeps.
const ANALYSIS_BUDGET_BYTES: usize = 64 * 1024 * 1024;

/// Identifies audio by its content.
type ContentHash = u64;

/// Identifies one render: the audio, and the exact text of the edit applied to it.
type RenderKey = (ContentHash, String);

static ANALYSES: OnceLock<ComputeCache<ContentHash, Arc<Analysis>>> = OnceLock::new();
static RENDERS: OnceLock<ComputeCache<RenderKey, Arc<SampleData>>> = OnceLock::new();

fn analyses() -> &'static ComputeCache<ContentHash, Arc<Analysis>> {
    ANALYSES.get_or_init(|| ComputeCache::new(ANALYSIS_BUDGET_BYTES))
}

fn renders() -> &'static ComputeCache<RenderKey, Arc<SampleData>> {
    RENDERS.get_or_init(|| ComputeCache::new(RENDER_BUDGET_BYTES))
}

/// Apply `edit` to `sample`. The result has the sample rate and the channel
/// count of `sample`.
///
/// When the edit is neutral, or the sample has no audio, the result is
/// `sample` itself and the engine does not run. A result that was rendered
/// before comes from the cache without a copy of the audio.
pub fn apply(sample: &Arc<SampleData>, edit: &VocalEdit) -> Arc<SampleData> {
    if edit.is_neutral() || sample.buffer.is_empty() {
        return Arc::clone(sample);
    }
    let content = shared_content_hash(sample);
    let key = (content, edit_key(edit));
    renders().get_or_compute(
        &key,
        |rendered| rendered.buffer.len() * std::mem::size_of::<f32>(),
        || Arc::new(render_uncached(sample, content, edit)),
    )
}

/// The analysis of the mono mix of `sample`. It is computed once for each
/// distinct audio content.
pub fn analysis(sample: &Arc<SampleData>) -> Arc<Analysis> {
    analysis_cached(shared_content_hash(sample), sample)
}

fn render_uncached(sample: &SampleData, content: ContentHash, edit: &VocalEdit) -> SampleData {
    let channels = split_channels(sample);
    let analysis = analysis_cached(content, sample);
    let plan = plan::plan(&analysis, edit);
    let rendered = render::render(&channels, sample.sample_rate, &analysis, &plan);
    let buffer = interleave(&rendered);
    SampleData {
        length_samples: buffer.len() / sample.channels.max(1) as usize,
        buffer,
        channels: sample.channels,
        sample_rate: sample.sample_rate,
    }
}

fn analysis_cached(content: ContentHash, sample: &SampleData) -> Arc<Analysis> {
    analyses().get_or_compute(
        &content,
        |analysis| {
            (analysis.f0.len() + analysis.energy.len()) * std::mem::size_of::<f32>()
                + analysis.notes.len() * std::mem::size_of::<lovelace_vocal::Note>()
        },
        || {
            let mono = lovelace_vocal::mono(&split_channels(sample));
            Arc::new(analysis::analyze(&mono, sample.sample_rate))
        },
    )
}

/// One buffer per channel, from the interleaved buffer of `sample`. Every
/// buffer has the same length. Samples after the last whole frame are left out.
fn split_channels(sample: &SampleData) -> Vec<Vec<f32>> {
    let channel_count = sample.channels.max(1) as usize;
    let frames = sample.buffer.len() / channel_count;
    (0..channel_count)
        .map(|channel| {
            sample.buffer.iter().skip(channel).step_by(channel_count).take(frames).copied().collect()
        })
        .collect()
}

/// The interleaved buffer of `channels`. It is as long as the shortest channel,
/// which is the length of all of them when the engine keeps its promise.
fn interleave(channels: &[Vec<f32>]) -> Vec<f32> {
    let frames = channels.iter().map(Vec::len).min().unwrap_or(0);
    let mut buffer = Vec::with_capacity(frames * channels.len());
    for frame in 0..frames {
        buffer.extend(channels.iter().map(|channel| channel[frame]));
    }
    buffer
}

/// The content hash of each shared sample that has been hashed and is still
/// alive somewhere.
static HASHED_SAMPLES: Mutex<Vec<(Weak<SampleData>, ContentHash)>> = Mutex::new(Vec::new());

/// The [`content_hash`] of a shared sample. A song with twenty clips cut from
/// one take asks for the hash of that take twenty times per render. The audio
/// behind an `Arc` never changes, so the hash is computed once for as long as
/// the sample is alive.
fn shared_content_hash(sample: &Arc<SampleData>) -> ContentHash {
    let is_this_sample = |known: &Weak<SampleData>| std::ptr::eq(known.as_ptr(), Arc::as_ptr(sample));
    {
        let mut hashed = HASHED_SAMPLES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        // A `Weak` keeps the address of its sample reserved, so an entry with
        // this address that is still alive is this sample.
        hashed.retain(|(known, _)| known.strong_count() > 0);
        if let Some((_, hash)) = hashed.iter().find(|(known, _)| is_this_sample(known)) {
            return *hash;
        }
    }
    // Hashing a long take takes a while, so the lock is not held for it. Two
    // threads may then both hash one sample, and both get the same answer.
    let hash = content_hash(sample);
    let mut hashed = HASHED_SAMPLES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if !hashed.iter().any(|(known, _)| is_this_sample(known)) {
        hashed.push((Arc::downgrade(sample), hash));
    }
    hash
}

/// A 64-bit hash of the sample rate, the channel count and the bits of every
/// sample. Two samples with the same hash are taken to hold the same audio.
fn content_hash(sample: &SampleData) -> ContentHash {
    let mut hasher = DefaultHasher::new();
    hasher.write_u32(sample.sample_rate);
    hasher.write_u8(sample.channels);
    hasher.write_usize(sample.buffer.len());
    // Two samples per call halves the number of hasher calls.
    let mut pairs = sample.buffer.chunks_exact(2);
    for pair in &mut pairs {
        hasher.write_u64((u64::from(pair[0].to_bits()) << 32) | u64::from(pair[1].to_bits()));
    }
    for last in pairs.remainder() {
        hasher.write_u32(last.to_bits());
    }
    hasher.finish()
}

/// Text that is equal for two edits exactly when the edits are equal. The
/// `Debug` text of a float is the shortest text that reads back as the same
/// float, so two different floats never share it.
fn edit_key(edit: &VocalEdit) -> String {
    format!("{edit:?}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use lovelace_vocal::{Curve, NoteEdit};

    fn sample(channels: u8, buffer: Vec<f32>) -> SampleData {
        SampleData {
            length_samples: buffer.len() / channels as usize,
            buffer,
            channels,
            sample_rate: 44_100,
        }
    }

    #[test]
    fn a_neutral_edit_returns_the_input_sample_itself() {
        let input = Arc::new(sample(2, vec![0.1, -0.1, 0.2, -0.2, 0.3, -0.3]));
        assert!(Arc::ptr_eq(&apply(&input, &VocalEdit::default()), &input));
    }

    #[test]
    fn an_edit_that_only_marks_a_note_returns_the_input_sample_itself() {
        let edit = VocalEdit {
            notes: vec![NoteEdit { at: 1.0, length: 0.5, ..NoteEdit::default() }],
            ..VocalEdit::default()
        };
        let input = Arc::new(sample(1, vec![0.5; 100]));
        assert!(Arc::ptr_eq(&apply(&input, &edit), &input));
    }

    #[test]
    fn a_sample_without_audio_passes_through_any_edit() {
        let input = Arc::new(sample(2, Vec::new()));
        let edit = VocalEdit { tune: 1.0, ..VocalEdit::default() };
        let output = apply(&input, &edit);
        assert!(output.buffer.is_empty());
        assert_eq!(output.channels, 2);
    }

    #[test]
    fn an_edit_keeps_the_shape_of_a_stereo_sample_that_ends_inside_a_frame() {
        // Seven samples for two channels: the last frame lacks its right sample.
        let mut buffer: Vec<f32> = (0..4410).map(|i| 0.3 * (i as f32 * 0.05).sin()).collect();
        buffer.push(0.1);
        let input = Arc::new(SampleData {
            length_samples: buffer.len() / 2,
            buffer,
            channels: 2,
            sample_rate: 44_100,
        });
        let edit = VocalEdit { transpose: Curve::constant(2.0), ..VocalEdit::default() };
        let output = apply(&input, &edit);
        assert_eq!(output.channels, 2);
        assert_eq!(output.length_samples, 2205);
        assert_eq!(output.buffer.len(), 4410);
    }

    #[test]
    fn a_shared_sample_has_the_content_hash_of_its_audio() {
        let audio = sample(1, vec![0.25, -0.5, 0.75]);
        let shared = Arc::new(audio.clone());
        assert_eq!(shared_content_hash(&shared), content_hash(&audio));
        // The second call reads the stored hash.
        assert_eq!(shared_content_hash(&shared), content_hash(&audio));
    }

    #[test]
    fn two_shared_samples_with_different_audio_have_different_hashes() {
        let first = Arc::new(sample(1, vec![0.25, -0.5, 0.75]));
        let second = Arc::new(sample(1, vec![0.25, -0.5, 0.5]));
        assert_ne!(shared_content_hash(&first), shared_content_hash(&second));
    }

    #[test]
    fn channels_of_a_buffer_that_ends_inside_a_frame_have_one_length() {
        let input = sample(2, vec![1.0, 2.0, 3.0, 4.0, 5.0]);
        assert_eq!(split_channels(&input), vec![vec![1.0, 3.0], vec![2.0, 4.0]]);
    }

    #[test]
    fn channels_split_and_interleave_back_to_the_same_buffer() {
        let input = sample(3, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        let channels = split_channels(&input);
        assert_eq!(channels, vec![vec![1.0, 4.0], vec![2.0, 5.0], vec![3.0, 6.0]]);
        assert_eq!(interleave(&channels), input.buffer);
    }

    #[test]
    fn a_mono_sample_is_one_channel() {
        let input = sample(1, vec![1.0, 2.0, 3.0]);
        assert_eq!(split_channels(&input), vec![vec![1.0, 2.0, 3.0]]);
    }

    #[test]
    fn the_content_hash_sees_every_sample() {
        let base = sample(1, vec![0.25; 1001]);
        let mut last_changed = base.clone();
        *last_changed.buffer.last_mut().expect("samples") = 0.2500001;
        let mut middle_changed = base.clone();
        middle_changed.buffer[500] = -0.25;
        assert_ne!(content_hash(&base), content_hash(&last_changed));
        assert_ne!(content_hash(&base), content_hash(&middle_changed));
        assert_eq!(content_hash(&base), content_hash(&base.clone()));
    }

    #[test]
    fn the_content_hash_sees_the_sample_rate_and_the_channel_count() {
        let mono = sample(1, vec![0.1, 0.2, 0.3, 0.4]);
        let stereo = sample(2, vec![0.1, 0.2, 0.3, 0.4]);
        let mut other_rate = mono.clone();
        other_rate.sample_rate = 48_000;
        assert_ne!(content_hash(&mono), content_hash(&stereo));
        assert_ne!(content_hash(&mono), content_hash(&other_rate));
    }

    #[test]
    fn the_content_hash_tells_a_positive_zero_from_a_negative_zero() {
        // The bits differ, and so may the output of an engine that divides by a sample.
        let positive = sample(1, vec![0.0, 0.0]);
        let negative = sample(1, vec![0.0, -0.0]);
        assert_ne!(content_hash(&positive), content_hash(&negative));
    }

    #[test]
    fn the_edit_key_is_equal_exactly_when_the_edits_are_equal() {
        let base = VocalEdit { tune: 0.8, ..VocalEdit::default() };
        assert_eq!(edit_key(&base), edit_key(&base.clone()));

        let nearly = VocalEdit { tune: 0.800_000_1, ..VocalEdit::default() };
        assert_ne!(edit_key(&base), edit_key(&nearly));

        let with_curve = VocalEdit { formant: Curve(vec![(0.0, 3.0)]), ..base.clone() };
        let with_other_curve = VocalEdit { formant: Curve(vec![(0.0, 3.5)]), ..base.clone() };
        assert_ne!(edit_key(&with_curve), edit_key(&with_other_curve));
        assert_ne!(edit_key(&base), edit_key(&with_curve));

        let with_note = VocalEdit {
            notes: vec![NoteEdit { at: 1.0, length: 0.5, pitch: Some(62.0), ..NoteEdit::default() }],
            ..base.clone()
        };
        let with_other_note = VocalEdit {
            notes: vec![NoteEdit { at: 1.0, length: 0.5, pitch: Some(63.0), ..NoteEdit::default() }],
            ..base.clone()
        };
        assert_ne!(edit_key(&with_note), edit_key(&with_other_note));
    }
}
