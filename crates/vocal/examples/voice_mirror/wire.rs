//! Little-endian actuator rows exchanged with a score-independent fitter.

use std::{
    error::Error,
    io::{self, Read, Write},
    num::NonZeroUsize,
};

use lovelace_vocal::synthesis::{
    PhysicalJetTarget, PhysicalProfile, PhysicalWaveguideControls, PHYSICAL_WAVEGUIDE_SECTIONS,
};

use crate::{
    follower::Predictor,
    observer::HOP,
    read_block, read_bytes,
    renderer::{Renderer, Revoicer, Target},
    write_floats,
};

const COLUMNS: usize = PHYSICAL_WAVEGUIDE_SECTIONS + 17;
const MEDIAL_COLUMNS: usize = COLUMNS + 2;
type Row = [f32; COLUMNS];

fn encode(target: Target) -> Row {
    let voice = target.voice;
    let jet = target.jet;
    let mut row = [0.0; COLUMNS];
    let (areas, controls) = row.split_at_mut(PHYSICAL_WAVEGUIDE_SECTIONS);
    areas.copy_from_slice(&voice.oral_areas_mm2);
    controls.copy_from_slice(&[
        voice.velum_area_mm2,
        voice.pressure_pa,
        voice.adduction,
        voice.pitch_hz,
        voice.tension,
        voice.weight,
        voice.aspiration,
        voice.leakage,
        voice.spread,
        target.gains[0],
        target.gains[1],
        jet.position,
        jet.strength,
        jet.eddy,
        jet.edge,
        jet.constriction_section as f32,
        u8::from(jet.release) as f32,
    ]);
    row
}

fn decode(row: Row) -> io::Result<Target> {
    let [oral_areas_mm2 @ .., velum_area_mm2, pressure_pa, adduction, pitch_hz, tension, weight, aspiration, leakage, spread, fold_gain, jet_gain, position, strength, eddy, edge, constriction, release] =
        row;
    // The setter owns numerical validation for physical controls. These
    // additional checks concern the output mix and conversions from floats.
    if ![fold_gain, jet_gain]
        .into_iter()
        .all(|gain| (0.0..=128.0).contains(&gain))
    {
        return Err(invalid(
            "fold and jet gains must be finite and from 0 to 128",
        ));
    }
    let last_section = (PHYSICAL_WAVEGUIDE_SECTIONS - 1) as f32;
    if !(0.0..=last_section).contains(&constriction) || constriction.fract() != 0.0 {
        return Err(invalid("invalid constriction section"));
    }
    if release != 0.0 && release != 1.0 {
        return Err(invalid("jet release must be 0 or 1"));
    }
    Ok(Target {
        voice: PhysicalWaveguideControls {
            oral_areas_mm2,
            velum_area_mm2,
            pressure_pa,
            adduction,
            pitch_hz,
            tension,
            weight,
            aspiration,
            leakage,
            spread,
        },
        jet: PhysicalJetTarget {
            position,
            strength,
            eddy,
            edge,
            constriction_section: constriction as usize,
            release: release == 1.0,
        },
        gains: [fold_gain, jet_gain],
    })
}

fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

pub(super) fn capture(
    mut input: impl Read,
    mut output: impl Write,
    mut predictor: Predictor,
) -> io::Result<()> {
    let mut audio_bytes = [0; 4 * HOP];
    let mut samples = [0.0; HOP];
    let mut row_bytes = [0; 4 * COLUMNS];
    loop {
        match read_block(&mut input, &mut audio_bytes, &mut samples)? {
            0 => return Ok(()),
            HOP => {
                if let Some(target) = predictor.observe(&samples) {
                    write_floats(&mut output, &mut row_bytes, &encode(target))?;
                }
            }
            _ => return Err(invalid("capture needs complete 120-sample audio blocks")),
        }
    }
}

/// A bounded-delay stream returns aligned audio after filling its
/// history. Drain it at EOF even for takes shorter than the lookahead.
pub(super) fn follow(
    mut input: impl Read,
    mut output: impl Write,
    mut stream: Revoicer,
    semitones: f32,
    capture: bool,
) -> Result<(), Box<dyn Error>> {
    let mut bytes = [0; 4 * HOP];
    let mut samples = [0.0; HOP];
    let mut row = [0; 4 * COLUMNS];
    let mut pending = 0;
    let mut draining = false;
    loop {
        let frame = if draining {
            let Some(frame) = stream.finish()? else {
                break;
            };
            frame
        } else {
            let n = read_block(&mut input, &mut bytes, &mut samples)?;
            draining = n < HOP;
            if n == 0 {
                continue;
            }
            samples[n..].fill(0.0);
            pending += n;
            let Some(frame) = stream.push(&samples, semitones)? else {
                continue;
            };
            frame
        };
        let count = pending.min(HOP);
        if capture {
            write_floats(&mut output, &mut row, &encode(frame.target))?;
        } else {
            write_floats(&mut output, &mut bytes, &frame.audio[..count])?;
        }
        pending -= count;
    }
    debug_assert_eq!(pending, 0);
    if let (true, Some(tail)) = (capture, stream.trailing_target()) {
        write_floats(&mut output, &mut row, &encode(tail))?;
    }
    Ok(())
}

pub(super) fn replay(
    mut input: impl Read,
    mut output: impl Write,
    profile: Option<PhysicalProfile>,
    batch_frames: Option<NonZeroUsize>,
    medial: bool,
) -> Result<(), Box<dyn Error>> {
    let columns = if medial { MEDIAL_COLUMNS } else { COLUMNS };
    let mut bytes = [0; 4 * MEDIAL_COLUMNS];
    let row_bytes = &mut bytes[..4 * columns];
    let mut samples = [0.0; HOP];
    let mut audio_bytes = [0; 4 * HOP];
    let mut renderer = Renderer::primed(profile)?;
    let mut in_take = 0;
    let mut row_number = 0_u64;
    loop {
        match read_bytes(&mut input, row_bytes)? {
            0 => break,
            n if n == row_bytes.len() => {}
            _ => return Err(invalid(&format!("incomplete {columns}-float replay row")).into()),
        }
        row_number += 1;
        let fields = row_bytes.as_chunks::<4>().0;
        let row = std::array::from_fn(|i| f32::from_le_bytes(fields[i]));
        let target = decode(row).map_err(|err| format!("replay row {row_number}: {err}"))?;
        if batch_frames.is_some_and(|frames| in_take == frames.get()) {
            renderer = Renderer::primed(profile)?;
            in_take = 0;
        }
        renderer
            .set_target(target)
            .map_err(|err| format!("replay row {row_number}: {err}"))?;
        if medial {
            let [depth, rounding] =
                std::array::from_fn(|i| f32::from_le_bytes(fields[COLUMNS + i]));
            renderer
                .set_medial_surface(depth, rounding)
                .map_err(|err| format!("replay row {row_number}: {err}"))?;
        }
        renderer.render(&mut samples);
        write_floats(&mut output, &mut audio_bytes, &samples)?;
        in_take += 1;
    }
    if batch_frames.is_some_and(|frames| in_take != 0 && in_take != frames.get()) {
        return Err(invalid("incomplete final replay take").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observer::LOOKBACK;
    use crate::{follower::Follower, model, model::Model, stream};

    fn model() -> Model {
        Model::read(model::fixture_bytes().as_slice()).unwrap()
    }

    fn microphone(hops: usize) -> Vec<u8> {
        (0..hops * HOP)
            .flat_map(|i| {
                let hz = if i < 14 * HOP { 170.0 } else { 213.0 };
                let wave = 0.15 * (std::f32::consts::TAU * hz * i as f32 / 24000.0).sin();
                wave.to_le_bytes()
            })
            .collect()
    }

    struct Chopped<'a> {
        input: &'a [u8],
        limit: usize,
        interrupted: bool,
    }

    impl Read for Chopped<'_> {
        fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
            if !self.interrupted {
                self.interrupted = true;
                return Err(io::ErrorKind::Interrupted.into());
            }
            let count = output.len().min(self.limit);
            self.input.read(&mut output[..count])
        }
    }

    fn chopped(input: &[u8], limit: usize) -> Chopped<'_> {
        Chopped {
            input,
            limit,
            interrupted: false,
        }
    }

    fn rows(input: impl Read) -> Vec<u8> {
        let mut encoded = Vec::new();
        capture(input, &mut encoded, Predictor::new(model(), 3.0, 0.914)).unwrap();
        encoded
    }

    fn sample_row() -> Row {
        encode(Target {
            voice: PhysicalWaveguideControls {
                oral_areas_mm2: [80.0; PHYSICAL_WAVEGUIDE_SECTIONS],
                velum_area_mm2: 20.0,
                pressure_pa: 0.0,
                adduction: 0.8,
                pitch_hz: 190.0,
                tension: 0.0,
                weight: 0.0,
                aspiration: 0.5,
                leakage: 0.2,
                spread: 0.5,
            },
            jet: PhysicalJetTarget {
                position: 1.0,
                strength: 0.0,
                eddy: 0.0,
                edge: 0.0,
                constriction_section: PHYSICAL_WAVEGUIDE_SECTIONS - 1,
                release: false,
            },
            gains: [128.0, 128.0],
        })
    }

    fn bytes(row: Row) -> Vec<u8> {
        row.into_iter().flat_map(f32::to_le_bytes).collect()
    }

    #[test]
    fn first_row_arrives_on_lookback_hop_without_padding() {
        assert!(rows(microphone(LOOKBACK - 1).as_slice()).is_empty());
        assert_eq!(rows(microphone(LOOKBACK).as_slice()).len(), 4 * COLUMNS);
        for bad in [&[0; 4][..], &[0; 5], &f32::NAN.to_le_bytes()] {
            let mut output = Vec::new();
            assert!(capture(bad, &mut output, Predictor::new(model(), 0.0, 1.0)).is_err());
            assert!(output.is_empty());
        }
    }

    #[test]
    fn capture_and_replay_match_live_bytes_across_input_boundaries() {
        let audio = microphone(35);
        let expected = rows(audio.as_slice());
        assert_eq!(expected.len(), (35 + 1 - LOOKBACK) * COLUMNS * 4);
        assert!(rows(chopped(&audio, 19)) == expected);

        for profile in [None, Some(PhysicalProfile::Michael)] {
            let mut live = Vec::new();
            stream(
                chopped(&audio, 31),
                &mut live,
                Follower::new(model(), 3.0, profile, 0.914).unwrap(),
            )
            .unwrap();
            let mut wave = Vec::new();
            replay(chopped(&expected, 23), &mut wave, profile, None, false).unwrap();
            assert_eq!(wave.len(), (35 + 1 - LOOKBACK) * HOP * 4);
            let reference = &live[LOOKBACK * HOP * 4..];
            assert!(reference == &wave[..reference.len()]);
        }
    }

    fn movement_model() -> crate::renderer::MovementModel {
        let bytes = include_bytes!("../../../../examples/voice/imitation/listener.model");
        crate::renderer::MovementModel::decode(bytes).unwrap()
    }

    #[test]
    fn learned_interval_follows_the_input_block_through_the_tail() {
        use crate::renderer::StreamError;

        let model = movement_model();
        assert!(model.stream(PhysicalProfile::Bella).is_err());
        let mut plain = model.stream(PhysicalProfile::Heart).unwrap();
        let mut tuned = model.stream(PhysicalProfile::Heart).unwrap();
        assert_eq!(tuned.delay_hops(), 4);
        let mut bad = [0.0; HOP];
        bad[43] = f32::NAN;
        assert_eq!(tuned.push(&bad, 0.0), Err(StreamError::NonFinite(43)));
        assert_eq!(
            tuned.push(&[0.0; HOP], 25.0),
            Err(StreamError::Interval(25.0))
        );

        let shifts: [f32; 8] = [-7., 1., 0., 3., 5., -12., 12., -4.];
        for tick in 0..shifts.len() + tuned.delay_hops() {
            let (a, b) = if let Some(&interval) = shifts.get(tick) {
                let hop = std::array::from_fn(|i| 0.12 * (0.055 * (tick * HOP + i) as f32).sin());
                (
                    plain.push(&hop, 0.0).unwrap(),
                    tuned.push(&hop, interval).unwrap(),
                )
            } else {
                (plain.finish().unwrap(), tuned.finish().unwrap())
            };
            if tick < tuned.delay_hops() {
                assert_eq!((a, b), (None, None));
                continue;
            }
            let (a, b) = (a.unwrap(), b.unwrap());
            let index = tick - tuned.delay_hops();
            assert_eq!((a.index, b.index), (index, index));
            let expected = a.target.voice.pitch_hz * (shifts[index] / 12.0).exp2();
            assert_eq!(b.target.voice.pitch_hz, expected);
            assert_eq!(a.target.voice.oral_areas_mm2, b.target.voice.oral_areas_mm2);
        }
        assert_eq!(tuned.finish().unwrap(), None);
        assert!(tuned.trailing_target().is_some());
        assert_eq!(tuned.push(&[0.0; HOP], 0.0), Err(StreamError::Finished));
    }

    #[test]
    fn learned_capture_drains_partial_hops_and_replays_exactly() {
        let model = movement_model();
        for profile in [PhysicalProfile::Heart, PhysicalProfile::Michael] {
            check_alignment(Some(profile), || model.stream(profile).unwrap());
        }
    }

    #[test]
    #[ignore = "plays the full posture bank, run in release mode"]
    fn geometry_drains_short_takes_and_replays_the_aligned_samples() {
        let voice = crate::renderer::PreparedVoice::new(None).unwrap();
        check_alignment(None, || voice.stream(1).unwrap());
    }

    fn check_alignment(profile: Option<PhysicalProfile>, make_stream: impl Fn() -> Revoicer) {
        use crate::renderer::RESPONSE;
        let sound = microphone(39);
        for length in [0, 1, 3 * HOP + 11, 38 * HOP, 39 * HOP - 1] {
            let input = &sound[..length * 4];
            let mut live = Vec::new();
            follow(chopped(input, 13), &mut live, make_stream(), 3.0, false).unwrap();
            assert_eq!(live.len(), input.len());

            let mut motion = Vec::new();
            follow(chopped(input, 29), &mut motion, make_stream(), 3.0, true).unwrap();
            if input.is_empty() {
                assert!(motion.is_empty());
                continue;
            }
            assert_eq!(motion.len(), (length.div_ceil(HOP) + 1) * 4 * COLUMNS);
            let mut wave = Vec::new();
            replay(chopped(&motion, 31), &mut wave, profile, None, false).unwrap();
            assert_eq!(&wave[4 * RESPONSE..][..input.len()], live);
        }

        for invalid in [&sound[..3], &f32::NAN.to_le_bytes()] {
            let mut output = Vec::new();
            assert!(follow(invalid, &mut output, make_stream(), 0.0, false).is_err());
            assert!(output.is_empty());
        }
    }

    #[test]
    fn replay_rejects_bad_rows_and_accepts_physical_limits() {
        let valid = sample_row();
        let mut output = Vec::new();
        replay(bytes(valid).as_slice(), &mut output, None, None, false).unwrap();
        assert_eq!(output.len(), HOP * 4);
        let mut released = valid;
        released[33] = (PHYSICAL_WAVEGUIDE_SECTIONS - 1) as f32;
        released[37] = 0.0;
        released[38] = 1.0;
        replay(bytes(released).as_slice(), &mut output, None, None, false).unwrap();
        for (field, value) in [
            (0, f32::NAN),
            (23, -1.0),
            (31, 128.001),
            (32, f32::INFINITY),
            (33, 0.999),
            (37, -0.1),
            (37, 4.5),
            (38, 0.5),
            (38, f32::NAN),
        ] {
            let mut invalid = valid;
            invalid[field] = value;
            let mut audio = Vec::new();
            assert!(replay(bytes(invalid).as_slice(), &mut audio, None, None, false).is_err());
            assert!(audio.is_empty());
        }
        assert!(replay(
            &bytes(valid)[..4 * COLUMNS - 1],
            Vec::new(),
            None,
            None,
            false
        )
        .is_err());
    }

    fn medial_row(row: Row, depth: f32, rounding: f32) -> Vec<u8> {
        let mut encoded = bytes(row);
        encoded.extend(depth.to_le_bytes());
        encoded.extend(rounding.to_le_bytes());
        encoded
    }

    #[test]
    fn medial_replay_is_invariant_to_input_boundaries_and_resets_per_take() {
        let target = decode(sample_row()).unwrap();
        let mut sounding = target;
        sounding.voice.pressure_pa = 830.0;
        sounding.voice.velum_area_mm2 = 0.0;
        sounding.voice.aspiration = 0.04;
        sounding.voice.leakage = 0.02;
        sounding.gains = [0.8, 0.0];
        let target = encode(sounding);
        let frames = NonZeroUsize::new(35).unwrap();

        let mut legacy = Vec::new();
        replay(
            bytes(target).repeat(frames.get()).as_slice(),
            &mut legacy,
            None,
            None,
            false,
        )
        .unwrap();

        let neutral = medial_row(target, 1.0, 1.0).repeat(frames.get());
        let mut same = Vec::new();
        replay(chopped(&neutral, 13), &mut same, None, None, true).unwrap();
        assert_eq!(same, legacy);

        let mut moved = medial_row(target, 0.75, 1.15).repeat(17);
        moved.extend(medial_row(target, 1.25, 0.70).repeat(18));
        let mut voiced = Vec::new();
        replay(chopped(&moved, 23), &mut voiced, None, None, true).unwrap();
        assert_eq!(voiced.len(), same.len());
        assert_ne!(voiced, same);

        let batched = [moved, neutral].concat();
        let mut independent = Vec::new();
        replay(
            chopped(&batched, 73),
            &mut independent,
            None,
            Some(frames),
            true,
        )
        .unwrap();
        assert_eq!(independent, [voiced, same].concat());
        assert!(replay(
            &batched[..batched.len() - 4 * MEDIAL_COLUMNS],
            Vec::new(),
            None,
            Some(frames),
            true
        )
        .is_err());
    }

    #[test]
    fn medial_replay_rejects_missing_or_invalid_ratios() {
        let target = sample_row();
        for (depth, rounding) in [
            (0.74, 1.0),
            (1.26, 1.0),
            (1.0, 0.69),
            (1.0, 1.16),
            (f32::NAN, 1.0),
            (1.0, f32::INFINITY),
        ] {
            let mut output = Vec::new();
            assert!(replay(
                medial_row(target, depth, rounding).as_slice(),
                &mut output,
                None,
                None,
                true
            )
            .is_err());
            assert!(output.is_empty());
        }
        assert!(replay(bytes(target).as_slice(), Vec::new(), None, None, true).is_err());
        let incomplete = medial_row(target, 1.0, 1.0);
        assert!(replay(
            &incomplete[..incomplete.len() - 1],
            Vec::new(),
            None,
            None,
            true
        )
        .is_err());
    }

    #[test]
    fn replay_batch_resets_the_entire_instrument() {
        let captured = rows(microphone(25).as_slice());
        let length = NonZeroUsize::new(captured.len() / (4 * COLUMNS)).unwrap();
        let mut take = Vec::new();
        let profile = Some(PhysicalProfile::Heart);
        replay(captured.as_slice(), &mut take, profile, None, false).unwrap();
        let mut replayed = Vec::new();
        let repeated = captured.repeat(2);
        replay(
            chopped(&repeated, 73),
            &mut replayed,
            profile,
            Some(length),
            false,
        )
        .unwrap();
        assert!(replayed == take.repeat(2));
        let partial = &repeated[..repeated.len() - 4 * COLUMNS];
        assert!(replay(partial, Vec::new(), profile, Some(length), false).is_err());
        assert!(replay([].as_slice(), Vec::new(), profile, Some(length), false).is_ok());
    }
}
