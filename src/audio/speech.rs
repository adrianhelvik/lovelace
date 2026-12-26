//! Render a phonetic score once, including across repeated DAW auditions.

use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;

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

/// A phonetic score currently rendering on a background thread so multiple
/// `sample = speak/sing(...)` declarations in an ensemble overlap across cores.
#[derive(Clone)]
pub struct PendingSpeech {
    inner: Arc<PendingSpeechInner>,
}

struct PendingSpeechInner {
    result: OnceLock<Result<Arc<SampleData>, String>>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

impl std::fmt::Debug for PendingSpeech {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingSpeech")
            .field("ready", &self.inner.result.get().is_some())
            .finish()
    }
}

impl PendingSpeech {
    pub fn resolve(&self) -> Result<Arc<SampleData>, String> {
        if let Some(res) = self.inner.result.get() {
            return res.clone();
        }
        let handle = self
            .inner
            .handle
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        if let Some(handle) = handle {
            if handle.join().is_err() {
                let _ = self
                    .inner
                    .result
                    .set(Err("voice synthesis worker panicked".to_string()));
            }
        }
        self.inner
            .result
            .get()
            .cloned()
            .unwrap_or_else(|| Err("voice synthesis did not produce a result".to_string()))
    }
}

/// Start rendering a phonetic score on a background thread (or return an
/// already-cached result immediately without spawning).
pub fn start_render(score: Score) -> Result<Arc<SampleData>, PendingSpeech> {
    let cache = PHRASES.get_or_init(|| ComputeCache::new(CACHE_BYTES));
    let key = format!("{score:?}");
    if let Some(hit) = cache.get_ready(&key) {
        return Ok(hit);
    }
    let inner = Arc::new(PendingSpeechInner {
        result: OnceLock::new(),
        handle: Mutex::new(None),
    });
    let worker_inner = Arc::clone(&inner);
    let handle = std::thread::spawn(move || {
        let res = render(&score);
        let _ = worker_inner.result.set(res);
    });
    if let Ok(mut slot) = inner.handle.lock() {
        *slot = Some(handle);
    }
    Err(PendingSpeech { inner })
}
