//! Extend a voiced guide by reading adjacent cycles at the performed phase.

use std::ops::Range;

use super::{HOP, SAMPLE_RATE};

const MIN_PHASE_HZ: usize = 48;
const MIN_VOWEL_HZ: f32 = 65.0;
const NEIGHBOR_MIX: f64 = 0.20;
const TAPER_SAMPLES: f64 = SAMPLE_RATE as f64 * 0.05;

#[derive(Clone, Debug)]
pub(super) struct Extension {
    /// Both clocks are measured from the centre of the start frame to the
    /// centre of the end frame.
    pub output: Range<usize>,
    pub guide: Range<usize>,
}

pub(super) fn extend(
    guide: &[f32],
    guide_pitch: &[f32],
    pitch: &[f32],
    extensions: &[Extension],
) -> Result<Vec<f32>, String> {
    let guide_length = clock_length(guide_pitch)?;
    let output_length = clock_length(pitch)?;
    let padding = guide
        .len()
        .checked_sub(guide_length)
        .ok_or("voice guide ended before its pitch clock")?;
    if extensions.is_empty() {
        if guide_length != output_length {
            return Err("voice guide and output clocks do not agree".into());
        }
        return Ok(guide.to_vec());
    }
    let mut output = Vec::with_capacity(
        output_length
            .checked_add(padding)
            .ok_or("voice output clock is too long")?,
    );
    let reader = Guide::new(&guide[..guide_length], guide_pitch);
    let mut output_end = 0;
    let mut guide_end = 0;
    for extension in extensions {
        let section = voiced_samples(&extension.output, pitch)?;
        let source = voiced_samples(&extension.guide, guide_pitch)?;
        if section.len() <= source.len()
            || section.start < output_end
            || source.start < guide_end
            || section.start - output_end != source.start - guide_end
        {
            return Err("voice extension does not align with the guide clock".into());
        }
        output.extend_from_slice(&guide[guide_end..source.start]);
        output_end = section.end;
        guide_end = source.end;
        stretch(&mut output, pitch, section, &reader, source);
    }
    if output_length - output_end != guide_length - guide_end {
        return Err("voice guide and output clocks end at different positions".into());
    }
    output.extend_from_slice(&guide[guide_end..]);
    Ok(output)
}

fn clock_length(pitch: &[f32]) -> Result<usize, String> {
    if pitch.iter().any(|hz| !hz.is_finite()) {
        return Err("voice pitch clock contains a non-finite frequency".into());
    }
    pitch
        .len()
        .checked_mul(HOP)
        .ok_or_else(|| "voice pitch clock is too long".into())
}

fn voiced_samples(frames: &Range<usize>, pitch: &[f32]) -> Result<Range<usize>, String> {
    if frames.len() < 4
        || !pitch
            .get(frames.start..=frames.end)
            .is_some_and(|voiced| voiced.iter().all(|&hz| hz >= MIN_VOWEL_HZ))
    {
        return Err("voice extension needs at least four voiced frames".into());
    }
    let centre = |frame| frame * HOP + HOP / 2;
    Ok(centre(frames.start)..centre(frames.end))
}

fn phase_steps(pitch: &[f32], samples: Range<usize>) -> impl Iterator<Item = f64> + Clone + '_ {
    samples.map(|sample| {
        // The generator ramps each phase increment at the frame boundary.
        // The centres used for cutting the guide are half a hop later.
        let frame = sample / HOP;
        let start = f64::from(pitch[frame]);
        let end = f64::from(pitch.get(frame + 1).copied().unwrap_or(pitch[frame]));
        let fraction = (sample % HOP) as f64 / HOP as f64;
        let hz = mix(start, end, fraction).max(MIN_PHASE_HZ as f64);
        hz / f64::from(SAMPLE_RATE)
    })
}

struct Guide<'a> {
    samples: &'a [f32],
    phase: Vec<f64>,
}

impl<'a> Guide<'a> {
    fn new(samples: &'a [f32], pitch: &[f32]) -> Self {
        let mut phase = 0.0;
        let clock = phase_steps(pitch, 0..samples.len())
            .map(|step| {
                phase += step;
                phase
            })
            .collect();
        Self {
            samples,
            phase: clock,
        }
    }

    fn read(&self, phase: f64, near: usize) -> f64 {
        // All reads are within two cycles of the nominal position. The floor
        // on phase increments bounds the search even beside a closure.
        const RADIUS: usize = 2 * SAMPLE_RATE as usize / MIN_PHASE_HZ + 2;
        let left = near.saturating_sub(RADIUS);
        let right = near.saturating_add(RADIUS).min(self.phase.len() - 1);
        let above = self.phase[left..=right].partition_point(|&value| value < phase);
        let high = (left + above).min(right);
        let low = high.saturating_sub(1).max(left);
        let step = self.phase[high] - self.phase[low];
        if step == 0.0 {
            return f64::from(self.samples[low]);
        }
        let fraction = ((phase - self.phase[low]) / step).clamp(0.0, 1.0);
        cubic(self.samples, low, fraction)
    }
}

fn stretch(
    output: &mut Vec<f32>,
    pitch: &[f32],
    section: Range<usize>,
    guide: &Guide<'_>,
    source: Range<usize>,
) {
    let steps = phase_steps(pitch, section.start + 1..section.end + 1);
    let source_start = guide.phase[source.start];
    let source_advance = guide.phase[source.end] - source_start;
    let turns = steps.clone().sum::<f64>() - source_advance;
    // End on the same phase as the unmodified release. Spread the fractional
    // cycle across the stretch with zero correction slope at both ends.
    let correction = turns - turns.round();
    let mut phase = 0.0;
    output.push(guide.samples[source.start]);
    for (index, step) in steps.take(section.len() - 1).enumerate() {
        phase += step;
        let elapsed = index + 1;
        let u = elapsed as f64 / section.len() as f64;
        let position = source.start as f64 + u * source.len() as f64;
        let near = position as usize;
        let reference = mix(guide.phase[near], guide.phase[near + 1], position.fract());
        let offset = phase - (reference - source_start) - correction * smooth(u);
        let weight = offset.rem_euclid(1.0);

        // The two reads are one cycle apart. The weight carries the sound
        // from one pair to the next without a discontinuity at phase wrap.
        let read = |cycle| guide.read(reference + weight + cycle, near);
        let later = read(0.0);
        let earlier = read(-1.0);
        let tone = mix(later, earlier, weight);

        let taper = smooth(elapsed as f64 / TAPER_SAMPLES)
            * smooth((section.len() - elapsed) as f64 / TAPER_SAMPLES);
        let previous = mix(earlier, read(-2.0), weight);
        let next = mix(read(1.0), later, weight);
        output.push((tone + NEIGHBOR_MIX * taper * (previous + next - 2.0 * tone)) as f32);
    }
}

fn cubic(samples: &[f32], i: usize, t: f64) -> f64 {
    let a = f64::from(samples[i.saturating_sub(1)]);
    let b = f64::from(samples[i]);
    let c = f64::from(samples[(i + 1).min(samples.len() - 1)]);
    let d = f64::from(samples[(i + 2).min(samples.len() - 1)]);
    let start_slope = (c - a) * 0.5;
    let end_slope = (d - b) * 0.5;
    let change = c - b;
    b + t
        * (start_slope
            + t * (3.0 * change - 2.0 * start_slope - end_slope
                + t * (start_slope + end_slope - 2.0 * change)))
}

fn mix(a: f64, b: f64, weight: f64) -> f64 {
    a + weight * (b - a)
}

fn smooth(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use super::*;

    fn phases(pitch: &[f32]) -> Vec<f64> {
        let mut phase = 0.0;
        let mut samples = Vec::new();
        for (frame, &hz) in pitch.iter().enumerate() {
            let next = pitch.get(frame + 1).copied().unwrap_or(hz);
            let slope = f64::from(next - hz) / HOP as f64;
            for i in 0..HOP {
                phase += (f64::from(hz) + i as f64 * slope).max(48.0) / f64::from(SAMPLE_RATE);
                samples.push(phase);
            }
        }
        samples
    }

    fn vowel(phase: f64) -> f32 {
        let angle = TAU * phase;
        (0.61 * angle.sin() + 0.19 * (3.0 * angle + 0.43).cos()) as f32
    }

    #[test]
    fn a_steady_vowel_keeps_its_pitch_and_harmonics() {
        let guide_pitch = [200.0; 20];
        let pitch = [200.0; 48];
        let guide: Vec<_> = phases(&guide_pitch).into_iter().map(vowel).collect();
        let extension = Extension {
            output: 3..36,
            guide: 3..8,
        };
        let output = extend(&guide, &guide_pitch, &pitch, &[extension]).unwrap();
        assert_eq!(output.len(), pitch.len() * HOP);
        let error = output
            .iter()
            .zip(phases(&pitch))
            .map(|(&sample, phase)| (sample - vowel(phase)).abs())
            .fold(0.0_f32, f32::max);
        assert!(error < 0.0001, "peak error was {error}");
    }

    #[test]
    fn a_glide_corrects_the_fractional_cycle_before_its_release() {
        let guide_pitch: Vec<_> = (0..20).map(|i| 149.0 + i as f32 * 5.25).collect();
        let extension = Extension {
            output: 3..34,
            guide: 3..10,
        };
        let mut pitch = guide_pitch[..3].to_vec();
        pitch.extend((0..31).map(|i| {
            let position = i as f32 / 31.0;
            164.75 + position * 36.75 + 2.0 * (std::f32::consts::PI * position).sin().powi(2)
        }));
        pitch.extend_from_slice(&guide_pitch[10..]);
        let guide_phase = phases(&guide_pitch);
        let guide: Vec<_> = guide_phase.iter().copied().map(vowel).collect();
        let output_phase = phases(&pitch);
        let output = extend(&guide, &guide_pitch, &pitch, &[extension]).unwrap();

        let start = 3 * HOP + HOP / 2;
        let end = 34 * HOP + HOP / 2;
        let release = 10 * HOP + HOP / 2;
        let turns =
            output_phase[end] - output_phase[start] - guide_phase[release] + guide_phase[start];
        let correction = turns - turns.round();
        assert!(correction.abs() > 0.1);
        for i in start..end {
            let u = (i - start) as f64 / (end - start) as f64;
            let expected = guide_phase[start] + output_phase[i]
                - output_phase[start]
                - correction * u * u * (3.0 - 2.0 * u);
            assert!((output[i] - vowel(expected)).abs() < 0.0001, "sample {i}");
        }
        assert_eq!(output[start], guide[start]);
        assert_eq!(output[end], guide[release]);
        assert!((output[end] - output[end - 1]).abs() < 0.07);
    }

    #[test]
    fn two_extensions_copy_the_surrounding_guide_and_model_padding() {
        let guide_pitch = [131.7; 20];
        let pitch = [131.7; 30];
        let guide: Vec<_> = (0..20 * HOP + 17).map(|i| i as f32 / 10_000.0).collect();
        let extensions = [
            Extension {
                output: 2..12,
                guide: 2..6,
            },
            Extension {
                output: 16..24,
                guide: 10..14,
            },
        ];
        let output = extend(&guide, &guide_pitch, &pitch, &extensions).unwrap();
        let centre = |frame| frame * HOP + HOP / 2;
        assert_eq!(output.len(), pitch.len() * HOP + 17);
        assert_eq!(output[..=centre(2)], guide[..=centre(2)]);
        assert_eq!(
            output[centre(12)..=centre(16)],
            guide[centre(6)..=centre(10)]
        );
        assert_eq!(output[centre(24)..], guide[centre(14)..]);
        assert!(output.iter().all(|sample| sample.is_finite()));
    }

    #[test]
    fn invalid_extensions_return_errors() {
        let guide = vec![0.0; 10 * HOP];
        let guide_pitch = [235.0; 10];
        let mut pitch = [235.0; 20];
        let extension = Extension {
            output: 2..16,
            guide: 2..6,
        };
        let extensions = [extension.clone(), extension.clone()];
        assert!(extend(&guide, &guide_pitch, &pitch, &extensions).is_err());
        assert!(extend(&guide[..HOP], &guide_pitch, &pitch, &extensions[..1]).is_err());
        pitch[7] = 0.0;
        assert!(extend(&guide, &guide_pitch, &pitch, &extensions[..1]).is_err());
        pitch[7] = f32::NAN;
        assert!(extend(&guide, &guide_pitch, &pitch, &extensions[..1]).is_err());
        pitch[7] = 235.0;
        let out_of_bounds = Extension {
            output: 2..pitch.len(),
            guide: 2..6,
        };
        assert!(extend(&guide, &guide_pitch, &pitch, &[out_of_bounds]).is_err());
    }
}
