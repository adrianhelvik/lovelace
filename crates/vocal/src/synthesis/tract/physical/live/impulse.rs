//! Passive response of a frozen tract to a prescribed glottal flow.

use super::super::waveguide::radiation;
use super::{
    oral_width, validate_tract, Airway, Larynx, PhysicalControlError, PHYSICAL_WAVEGUIDE_SECTIONS,
    SAMPLE_RATE,
};

/// Native sample rate of [`physical_tract_impulse`], in Hz.
pub const PHYSICAL_TRACT_SAMPLE_RATE: u32 = 2 * SAMPLE_RATE;

/// One sample of native tract radiation, separated by sound path.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PhysicalTractRadiation {
    /// Radiation at the lips.
    pub lips: f32,
    /// Radiation at the nostrils.
    pub nose: f32,
    /// Radiation through the compliant pharynx and cheek walls.
    pub walls: f32,
}

/// Measure a fixed passive tract with a one-sample glottal flow of 1 m³/s.
///
/// Areas are in mm² and describe the actual 22 sections, from the ventricle
/// outlet to the lips, including any narrowing around an open velum. The
/// oral range is 0–2500 mm² with the same 0.05 mm² leakage floor as
/// [`PhysicalVoice::set_waveguide_target`](super::PhysicalVoice::set_waveguide_target).
/// The velum range is 0–400 mm².
/// `scale` is the formant frequency ratio, from 0.5 to 2.0, with 1.0
/// giving the unwarped length.
///
/// Starts at acoustic rest and writes the response at
/// [`PHYSICAL_TRACT_SAMPLE_RATE`] in native radiation units before voice
/// mixing and output-rate conversion. The prescribed flow enters the
/// ventricle at the true glottis, then travels through the same passive
/// structures as in synthesis. A rejected geometry leaves `output` intact.
pub fn physical_tract_impulse(
    oral_areas_mm2: &[f32; PHYSICAL_WAVEGUIDE_SECTIONS],
    velum_area_mm2: f32,
    scale: f32,
    output: &mut [PhysicalTractRadiation],
) -> Result<(), PhysicalControlError> {
    validate_tract(oral_areas_mm2, velum_area_mm2)?;
    PhysicalControlError::check("scale", None, scale, 0.5, 2.0)?;
    let mut airway = Airway::new(Larynx::default(), scale, None);
    airway.shape(
        &oral_areas_mm2.map(oral_width),
        (velum_area_mm2 * 0.01).sqrt(),
        true,
    );
    for (i, sample) in output.iter_mut().enumerate() {
        let [lips, nose, walls] = airway.prescribe_flow(f32::from(i == 0));
        *sample = PhysicalTractRadiation {
            lips: radiation(lips),
            nose: radiation(nose),
            walls: radiation(walls),
        };
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impulse_rejects_invalid_geometry_before_writing() {
        let sentinel = PhysicalTractRadiation {
            lips: 1.0,
            nose: 2.0,
            walls: 3.0,
        };
        let mut result = [sentinel; 32];
        for area in [-1.0, 2501.0, f32::NAN, f32::INFINITY] {
            let mut oral = [100.0; PHYSICAL_WAVEGUIDE_SECTIONS];
            oral[7] = area;
            let error = physical_tract_impulse(&oral, 0.0, 1.0, &mut result).unwrap_err();
            assert_eq!(error.field, "oral_areas_mm2");
            assert_eq!(error.section, Some(7));
        }
        let oral = [100.0; PHYSICAL_WAVEGUIDE_SECTIONS];
        for velum in [-0.01, 400.01, f32::NAN] {
            let error = physical_tract_impulse(&oral, velum, 1.0, &mut result).unwrap_err();
            assert_eq!(error.field, "velum_area_mm2");
        }
        for scale in [0.49, 2.01, f32::INFINITY] {
            let error = physical_tract_impulse(&oral, 0.0, scale, &mut result).unwrap_err();
            assert_eq!(error.field, "scale");
        }
        assert_eq!(result, [sentinel; 32]);
    }

    #[test]
    fn impulse_shares_the_closure_floor_and_routes_nasal_radiation() {
        let mut oral = [2500.0; PHYSICAL_WAVEGUIDE_SECTIONS];
        oral[17] = 0.0;
        let mut response = [PhysicalTractRadiation::default(); 512];
        let mut comparison = response;
        physical_tract_impulse(&oral, 0.0, 0.5, &mut response).unwrap();
        oral[17] = 0.05;
        physical_tract_impulse(&oral, 0.0, 0.5, &mut comparison).unwrap();
        assert_eq!(response, comparison);
        assert!(response.iter().all(|sample| sample.nose == 0.0));
        assert!(response.iter().any(|sample| sample.walls != 0.0));
        physical_tract_impulse(&oral, 400.0, 2.0, &mut comparison).unwrap();
        assert!(comparison.iter().any(|sample| sample.nose != 0.0));
        assert!(comparison
            .iter()
            .all(|s| [s.lips, s.nose, s.walls].iter().all(|x| x.is_finite())));
    }

    #[test]
    fn shortening_an_even_tract_raises_its_first_peak() {
        use rustfft::{num_complex::Complex32, FftPlanner};

        const SIZE: usize = 4096;
        let mut response = vec![PhysicalTractRadiation::default(); SIZE];
        let fft = FftPlanner::new().plan_fft_forward(SIZE);
        let peak = |scale, response: &mut [PhysicalTractRadiation]| {
            physical_tract_impulse(&[200.0; PHYSICAL_WAVEGUIDE_SECTIONS], 0.0, scale, response)
                .unwrap();
            let mut spectrum: Vec<_> = response
                .iter()
                .map(|s| Complex32::new(s.lips, 0.0))
                .collect();
            fft.process(&mut spectrum);
            let first = (5..80)
                .find(|&i| {
                    let power = spectrum[i].norm_sqr();
                    power > spectrum[i - 1].norm_sqr() && power > spectrum[i + 1].norm_sqr()
                })
                .unwrap();
            first as f32 * PHYSICAL_TRACT_SAMPLE_RATE as f32 / SIZE as f32
        };
        let long = peak(0.8, &mut response);
        let short = peak(1.2, &mut response);
        assert!((300.0..600.0).contains(&long), "long tract peak {long}");
        assert!(
            (1.20..1.70).contains(&(short / long)),
            "peaks {long}, {short}"
        );
    }
}
