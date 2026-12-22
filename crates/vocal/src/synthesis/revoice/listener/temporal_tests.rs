use super::*;

fn fixture(taps: &[(u16, u16)]) -> Vec<u8> {
    let width = 3;
    let mut bytes = MAGIC.to_vec();
    for value in [INPUTS, width, taps.len(), OUTPUTS] {
        bytes.extend((value as u16).to_le_bytes());
    }
    for &(past, future) in taps {
        bytes.extend(past.to_le_bytes());
        bytes.extend(future.to_le_bytes());
    }
    let count = float_count(width, taps.len());
    for i in 0..count - OUTPUTS {
        bytes.extend((0.11 * (i as f32 * 0.31).sin()).to_le_bytes());
    }
    for _ in 0..OUTPUTS {
        bytes.extend(1.0f32.to_le_bytes());
    }
    bytes
}

#[test]
fn first_output_has_exactly_two_future_frames() {
    let model = Arc::new(Model::decode(&fixture(&[(3, 0), (1, 1), (2, 1)])).unwrap());
    let mut stream = model.stream();
    let mut divergent = model.stream();
    for input in [[0.6; INPUTS], [0.2; INPUTS]] {
        assert_eq!(stream.push(&input).unwrap(), None);
        assert_eq!(divergent.push(&input).unwrap(), None);
    }

    let first = stream.push(&[0.4; INPUTS]).unwrap().unwrap();
    let altered = divergent.push(&[-0.9; INPUTS]).unwrap().unwrap();
    assert_ne!(first, altered);
    // The stream retains its own Arc and needs no complete utterance.
    drop(model);
    for _ in 0..150 {
        assert!(stream.push(&[0.; INPUTS]).unwrap().is_some());
    }
}

#[test]
fn zero_normalized_prehistory_applies_to_each_layer() {
    let bytes = fixture(&[(3, 0), (0, 2)]);
    let model = Arc::new(Model::decode(&bytes).unwrap());
    let mut stream = model.stream();
    let zero = [0.; INPUTS];
    assert_eq!(stream.push(&zero).unwrap(), None);
    assert_eq!(stream.push(&zero).unwrap(), None);
    let initial = stream.push(&zero).unwrap().unwrap();
    // Raw zeros through biased affines eventually generate nonzero
    // normalized states. They are distinct from unavailable context.
    let mut settled = initial;
    for _ in 0..20 {
        settled = stream.push(&zero).unwrap().unwrap();
    }
    assert_ne!(initial, settled);
}

#[test]
fn malformed_weights_and_headers_are_rejected() {
    let valid = fixture(&[(2, 2)]);
    for size in [0, 7, 15, valid.len() - 1] {
        assert!(Model::decode(&valid[..size]).is_err());
    }
    for (offset, invalid) in [(8, 99u16), (10, 193), (12, 9), (14, 40), (16, 33), (18, 3)] {
        let mut bytes = valid.clone();
        bytes[offset..offset + 2].copy_from_slice(&invalid.to_le_bytes());
        assert!(Model::decode(&bytes).is_err());
    }
    assert!(Model::decode(&fixture(&[(3, 0), (2, 1)])).is_err());
    let mut malformed = valid.clone();
    malformed[20..24].copy_from_slice(&f32::INFINITY.to_le_bytes());
    assert!(Model::decode(&malformed).is_err());
    let mut malformed = valid.clone();
    let end = malformed.len();
    malformed[end - 4..].copy_from_slice(&0.0f32.to_le_bytes());
    assert!(Model::decode(&malformed).is_err());
    malformed.extend([0, 0]);
    assert!(Model::decode(&malformed).is_err());
}

#[test]
fn rejected_feature_does_not_advance_the_clock() {
    let model = Arc::new(Model::decode(&fixture(&[(2, 2)])).unwrap());
    let mut a = model.stream();
    let mut b = model.stream();
    assert_eq!(a.push(&[f32::NAN; INPUTS]), Err(Error::NonFiniteInput));
    for value in [0., 0.15, 0.3, 0.65] {
        assert_eq!(
            a.push(&[value; INPUTS]).unwrap(),
            b.push(&[value; INPUTS]).unwrap()
        );
    }
    let mut failed = model.stream();
    assert_eq!(failed.push(&[f32::MAX; INPUTS]), Err(Error::NonFiniteState));
    assert_eq!(failed.push(&[0.; INPUTS]), Err(Error::NonFiniteState));
}
