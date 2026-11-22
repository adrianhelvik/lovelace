//! Gain-reduction series read from the engine's meters, turned into the
//! report's input with labels a musician reads, such as "Master limiter",
//! "Pad: compressor" or "Drums bus: limiter".

use std::collections::BTreeMap;

use crate::audio::meter::{self, ChainPlace};

use super::{GainProcessor, GainReductionSeries, GainStage};

/// The kind of processor behind an engine effect's debug name, or `None` for
/// one the report does not cover.
pub fn processor_kind(effect: &str) -> Option<GainProcessor> {
    match effect {
        "Compressor" => Some(GainProcessor::Compressor),
        "Limiter" => Some(GainProcessor::Limiter),
        "MultibandCompressor" => Some(GainProcessor::Multiband),
        "SoftClipper" => Some(GainProcessor::Clipper),
        _ => None,
    }
}

fn kind_word(kind: GainProcessor) -> &'static str {
    match kind {
        GainProcessor::Compressor => "compressor",
        GainProcessor::Limiter => "limiter",
        GainProcessor::Multiband => "multiband compressor",
        GainProcessor::Clipper => "clipper",
    }
}

/// Who a chain belongs to, as the report names it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Owner {
    /// Master first, then buses, then tracks.
    pub stage: GainStage,
    /// "Master", a track's name, or a bus's name.
    pub name: String,
    pub track_id: Option<u64>,
}

/// The owner of a chain in a `.lace` program, named as the program names it.
pub fn lace_owner(place: &ChainPlace) -> Option<Owner> {
    Some(match place {
        ChainPlace::Master => Owner { name: "Master".into(), stage: GainStage::Master, track_id: None },
        ChainPlace::Track(name) => Owner { name: name.clone(), stage: GainStage::Track, track_id: None },
        ChainPlace::Bus(name) => Owner { name: name.clone(), stage: GainStage::Bus, track_id: None },
    })
}

/// The report's series from the engine's. `owner` says whose chain each
/// place is, or `None` to leave it out.
///
/// Series with the same owner and the same processor position are merged by
/// taking the larger reduction of each block: a track that plays in several
/// sections, or in several voice lanes, has one chain for each, and only one
/// of them runs at a time. A multiband compressor's per-band meters are left
/// out: its whole meter (the largest band) stands for it. The value of each
/// block is the block's mean reduction, and the peak value is the block's
/// largest.
pub fn from_meters(series: &[meter::GainReductionSeries], owner: impl Fn(&ChainPlace) -> Option<Owner>) -> Vec<GainReductionSeries> {
    from_owned(series.iter().filter_map(|s| owner(&s.place).map(|o| (o, 0, s))))
}

/// [`from_meters`] for series whose owners the caller has already found, so
/// series from several engines can be merged. Each item also carries a chain
/// number: series merge only when the owner, the chain number and the
/// position all match, so one owner can have two chains.
pub fn from_owned<'a>(items: impl IntoIterator<Item = (Owner, usize, &'a meter::GainReductionSeries)>) -> Vec<GainReductionSeries> {
    struct Merged {
        kind: GainProcessor,
        block_seconds: f64,
        mean: Vec<f32>,
        peak: Vec<f32>,
    }
    let larger = |into: &mut Vec<f32>, from: &[f32]| {
        if into.len() < from.len() {
            into.resize(from.len(), 0.0);
        }
        for (slot, &v) in into.iter_mut().zip(from) {
            *slot = slot.max(v);
        }
    };
    let mut merged: BTreeMap<(Owner, usize, usize), Merged> = BTreeMap::new();
    for (owner, chain, s) in items {
        if s.band.is_some() {
            continue;
        }
        let Some(kind) = processor_kind(s.effect) else { continue };
        let entry = merged
            .entry((owner, chain, s.position))
            .or_insert_with(|| Merged { kind, block_seconds: s.block_seconds, mean: Vec::new(), peak: Vec::new() });
        larger(&mut entry.mean, &s.mean_db);
        larger(&mut entry.peak, &s.peak_db);
    }
    // Number the processors of one kind in one chain when there are several.
    let mut count: BTreeMap<(Owner, GainProcessor), usize> = BTreeMap::new();
    for ((owner, _, _), m) in &merged {
        *count.entry((owner.clone(), m.kind)).or_default() += 1;
    }
    let mut seen: BTreeMap<(Owner, GainProcessor), usize> = BTreeMap::new();
    merged
        .into_iter()
        .map(|((owner, _, _), Merged { kind, block_seconds, mean, peak })| {
            let n = seen.entry((owner.clone(), kind)).or_default();
            *n += 1;
            let number = if count[&(owner.clone(), kind)] > 1 { format!(" {n}") } else { String::new() };
            let word = kind_word(kind);
            let name = match owner.stage {
                GainStage::Master => format!("Master {word}{number}"),
                GainStage::Bus => format!("{} bus: {word}{number}", owner.name),
                GainStage::Track => format!("{}: {word}{number}", owner.name),
            };
            GainReductionSeries {
                name,
                stage: owner.stage,
                processor: kind,
                track_id: owner.track_id,
                hop_ms: block_seconds * 1000.0,
                values_db: mean,
                peak_values_db: peak,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(place: ChainPlace, position: usize, effect: &'static str, values: &[f32]) -> meter::GainReductionSeries {
        meter::GainReductionSeries {
            place,
            position,
            band: None,
            effect,
            block_seconds: 256.0 / 44_100.0,
            mean_db: values.to_vec(),
            peak_db: values.to_vec(),
        }
    }

    #[test]
    fn meters_get_labels_a_musician_reads_and_lanes_of_one_track_merge() {
        let input = vec![
            series(ChainPlace::Master, 0, "Compressor", &[1.0, 2.0]),
            series(ChainPlace::Master, 1, "Limiter", &[3.0, 0.0]),
            series(ChainPlace::Track("pad_a".into()), 0, "Compressor", &[0.5, 0.0]),
            series(ChainPlace::Track("pad_b".into()), 0, "Compressor", &[0.0, 4.0]),
            series(ChainPlace::Bus("drums".into()), 2, "Limiter", &[1.0, 1.0]),
            series(ChainPlace::Master, 2, "Reverb", &[9.0]),
        ];
        let out = from_meters(&input, |place| match place {
            ChainPlace::Track(_) => Some(Owner { name: "Pad".into(), stage: GainStage::Track, track_id: Some(3) }),
            other => lace_owner(other),
        });
        let names: Vec<&str> = out.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Master compressor", "Master limiter", "drums bus: limiter", "Pad: compressor"]);
        assert_eq!(out[3].values_db, vec![0.5, 4.0]);
        assert_eq!(out[3].track_id, Some(3));
        assert!((out[0].hop_ms - 5.805).abs() < 0.01);
    }

    #[test]
    fn two_compressors_in_one_chain_are_numbered() {
        let input = vec![
            series(ChainPlace::Master, 0, "Compressor", &[1.0]),
            series(ChainPlace::Master, 3, "Compressor", &[1.0]),
        ];
        let out = from_meters(&input, lace_owner);
        let names: Vec<&str> = out.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Master compressor 1", "Master compressor 2"]);
    }
}
