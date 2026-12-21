//! Render a phonetic score once, including across repeated DAW auditions.

use std::sync::{Arc, OnceLock};

use lovelace_vocal::synthesis::{self, Score};

use super::cache::ComputeCache;
use super::sample::SampleData;

static PHRASES: OnceLock<ComputeCache<String, Arc<SampleData>>> = OnceLock::new();
const CACHE_BYTES: usize = 64 * 1024 * 1024;

pub fn render(score: &Score) -> Result<Arc<SampleData>, String> {
    let cache = PHRASES.get_or_init(|| ComputeCache::new(CACHE_BYTES));
    let key = format!("{score:?}");
    cache.get_or_try_compute(
        &key,
        |sample| key.len() + sample.buffer.len() * size_of::<f32>(),
        || {
            let buffer = synthesis::render(score)?;
            Ok(Arc::new(SampleData {
                length_samples: buffer.len(),
                channels: 1,
                sample_rate: synthesis::SAMPLE_RATE,
                buffer,
            }))
        },
    )
}
