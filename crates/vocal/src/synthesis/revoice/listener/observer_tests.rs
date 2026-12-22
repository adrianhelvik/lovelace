use super::*;

#[test]
fn silence_with_zero_prehistory_starts_on_second_hop() {
    let mut observer = Observer::new();
    assert_eq!(observer.push(&[0.; HOP]), None);
    for _ in 0..20 {
        let features = observer.push(&[0.; HOP]).unwrap();
        assert!(features[..BANDS]
            .iter()
            .all(|&value| (value + 34. / 15.).abs() < 1.0e-6));
        assert_eq!(features[BANDS..], [-3.2, -3.2, 0.]);
    }
}

#[test]
fn short_window_excludes_the_newest_96_samples() {
    let mut observer = Observer::new();
    assert_eq!(observer.push(&[0.; HOP]), None);
    let mut click = [0.; HOP];
    click[HOP - 1] = 0.7;
    let second = observer.push(&click).unwrap();
    assert_ne!(second[BANDS], -3.2);
    assert_eq!(second[BANDS + 1], -3.2);
    let third = observer.push(&[0.; HOP]).unwrap();
    assert_ne!(third[BANDS + 1], -3.2);
}

#[test]
fn microphone_sanitization_survives_ring_wrap() {
    let mut clean = Observer::new();
    let mut raw = Observer::new();
    let noisy = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 4.3, -2.7, 0.73];
    let clipped = [0., 0., 0., 1., -1., 0.73];
    for block in 0..30 {
        let x = std::array::from_fn(|i| noisy[(block + i) % noisy.len()]);
        let y = std::array::from_fn(|i| clipped[(block + i) % clipped.len()]);
        assert_eq!(raw.push(&x), clean.push(&y));
    }
}
