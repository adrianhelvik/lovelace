use std::env;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use ort::environment::Environment;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::{Session, SessionOutputs};
use ort::value::{PrimitiveTensorElementType, TensorRef};

use super::CHANNELS;

const PACK: &str = "kokoro-82m-v1.0";
const APP_ID: &str = "com.lovelace.daw";
const STYLE_VALUES: usize = 256;
pub(super) const MAX_SYMBOLS: usize = 509;

static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();

pub(super) struct Encoding {
    pub(super) durations: Vec<usize>,
    pub(super) tokens: Vec<f32>,
    pub(super) f0: Vec<f32>,
    pub(super) energy: Vec<f32>,
    pub(super) style: Vec<f32>,
}

enum SynthEngine {
    #[cfg(target_os = "macos")]
    Native(super::vocoder::Vocoder),
    Ort {
        sessions: Vec<Mutex<Session>>,
        next: std::sync::atomic::AtomicUsize,
    },
}

struct Runtime {
    directory: PathBuf,
    #[cfg(test)]
    environment: Environment,
    encoders: Vec<Mutex<Session>>,
    next_encoder: std::sync::atomic::AtomicUsize,
    acoustics: Vec<Mutex<Session>>,
    next_acoustic: std::sync::atomic::AtomicUsize,
    synth: SynthEngine,
}

fn lock_pool<'a>(
    pool: &'a [Mutex<Session>],
    counter: &std::sync::atomic::AtomicUsize,
    poison_msg: &str,
) -> Result<std::sync::MutexGuard<'a, Session>, String> {
    for slot in pool {
        if let Ok(guard) = slot.try_lock() {
            return Ok(guard);
        }
    }
    let idx = counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % pool.len();
    pool[idx].lock().map_err(|_| poison_msg.to_string())
}

pub(super) fn valid_model(model: &str) -> bool {
    matches!(model, "af_heart" | "af_bella" | "af_nicole" | "am_michael")
}

/// The model and its runtime are installed together. Losing either one
/// makes existing projects unplayable, so keep them in local application
/// data. Keep this lookup in step with `scripts/install_voices.py`.
fn data_home(home: &Path) -> PathBuf {
    let absolute = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else if cfg!(windows) {
        absolute("LOCALAPPDATA").unwrap_or_else(|| home.join("AppData/Local"))
    } else {
        absolute("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"))
    }
}

/// Resolving the voice pack never creates, moves or downloads files.
pub fn voice_pack_dir() -> Result<PathBuf, String> {
    let path = if let Some(path) = env::var_os("LOVELACE_VOICE_DIR") {
        PathBuf::from(path)
    } else {
        let home_var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        let home = env::var_os(home_var)
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .ok_or("Set LOVELACE_VOICE_DIR to the absolute path of the local voice pack")?;
        let installed = data_home(&home).join(APP_ID).join("voices").join(PACK);
        let legacy = home.join(".cache/lovelace/voices").join(PACK);
        if !installed.exists() && legacy.is_dir() {
            legacy
        } else {
            installed
        }
    };
    if !path.is_absolute() {
        return Err("LOVELACE_VOICE_DIR must be an absolute path".into());
    }
    Ok(path)
}

fn load_session(
    environment: &Environment,
    path: &Path,
    threads: usize,
) -> Result<Session, String> {
    let builder = Session::builder(environment).map_err(|error| error.to_string())?;
    #[cfg(target_os = "macos")]
    let builder = builder
        .with_auto_device(ort::session::builder::AutoDevicePolicy::PreferCPU)
        .map_err(|error| error.to_string())?;
    builder
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|error| error.to_string())?
        .with_intra_threads(threads)
        .map_err(|error| error.to_string())?
        .with_intra_op_spinning(false)
        .map_err(|error| error.to_string())?
        .commit_from_file(path)
        .map_err(|error| format!("Could not load {}: {error}", path.display()))
}

impl Runtime {
    fn load() -> Result<Self, String> {
        let directory = voice_pack_dir()?;
        let library = directory.join(format!(
            "{}onnxruntime{}",
            env::consts::DLL_PREFIX,
            env::consts::DLL_SUFFIX
        ));
        let encoder_path = directory.join("encoder.onnx");
        let acoustic_path = directory.join("acoustic.onnx");
        let synth_path = directory.join("synth.onnx");
        for path in [&library, &encoder_path, &acoustic_path, &synth_path] {
            if !path.is_file() {
                return Err(format!(
                    "Local voice pack is missing {}. Run uv run scripts/install_voices.py",
                    path.display()
                ));
            }
        }
        let environment = ort::init_from(&library)
            .map_err(|error| format!("Could not load {}: {error}", library.display()))?
            .build()
            .map_err(|error| format!("Could not initialize ONNX Runtime: {error}"))?;
        let cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        let threads = (cpus / 2).clamp(2, 4);
        let n_encoders = (cpus / 4).clamp(1, 2);
        let n_acoustics = (cpus / 4).clamp(1, 2);

        #[cfg(target_os = "macos")]
        let (encoders, acoustics, synth) = std::thread::scope(|s| {
            let enc_handles: Vec<_> = (0..n_encoders)
                .map(|_| s.spawn(|| load_session(&environment, &encoder_path, threads)))
                .collect();
            let aco_handles: Vec<_> = (0..n_acoustics)
                .map(|_| s.spawn(|| load_session(&environment, &acoustic_path, threads)))
                .collect();
            let native_handle = s.spawn(|| super::vocoder::Vocoder::load(&environment, &synth_path));
            let collect = |handles: Vec<std::thread::ScopedJoinHandle<'_, Result<Session, String>>>,
                           name: &str|
             -> Result<Vec<Mutex<Session>>, String> {
                handles
                    .into_iter()
                    .map(|h| {
                        h.join()
                            .map_err(|_| format!("{name} load panicked"))?
                            .map(Mutex::new)
                    })
                    .collect()
            };
            let native = native_handle.join().ok().flatten();
            let synth = match native {
                Some(vocoder) => Ok(SynthEngine::Native(vocoder)),
                None => {
                    let n_synths = (cpus / 3).clamp(1, 3);
                    let syn_handles: Vec<_> = (0..n_synths)
                        .map(|_| s.spawn(|| load_session(&environment, &synth_path, threads)))
                        .collect();
                    collect(syn_handles, "synth").map(|sessions| SynthEngine::Ort {
                        sessions,
                        next: std::sync::atomic::AtomicUsize::new(0),
                    })
                }
            };
            (
                collect(enc_handles, "encoder"),
                collect(aco_handles, "acoustic"),
                synth,
            )
        });

        #[cfg(not(target_os = "macos"))]
        let (encoders, acoustics, synth) = std::thread::scope(|s| {
            let n_synths = (cpus / 3).clamp(1, 3);
            let enc_handles: Vec<_> = (0..n_encoders)
                .map(|_| s.spawn(|| load_session(&environment, &encoder_path, threads)))
                .collect();
            let aco_handles: Vec<_> = (0..n_acoustics)
                .map(|_| s.spawn(|| load_session(&environment, &acoustic_path, threads)))
                .collect();
            let syn_handles: Vec<_> = (0..n_synths)
                .map(|_| s.spawn(|| load_session(&environment, &synth_path, threads)))
                .collect();
            let collect = |handles: Vec<std::thread::ScopedJoinHandle<'_, Result<Session, String>>>,
                           name: &str|
             -> Result<Vec<Mutex<Session>>, String> {
                handles
                    .into_iter()
                    .map(|h| {
                        h.join()
                            .map_err(|_| format!("{name} load panicked"))?
                            .map(Mutex::new)
                    })
                    .collect()
            };
            (
                collect(enc_handles, "encoder"),
                collect(aco_handles, "acoustic"),
                collect(syn_handles, "synth").map(|sessions| SynthEngine::Ort {
                    sessions,
                    next: std::sync::atomic::AtomicUsize::new(0),
                }),
            )
        });

        Ok(Self {
            directory,
            #[cfg(test)]
            environment,
            encoders: encoders?,
            next_encoder: std::sync::atomic::AtomicUsize::new(0),
            acoustics: acoustics?,
            next_acoustic: std::sync::atomic::AtomicUsize::new(0),
            synth: synth?,
        })
    }

    fn style(&self, model: &str, symbols: usize) -> Result<Vec<f32>, String> {
        let path = self.directory.join(format!("{model}.bin"));
        let mut bytes = [0; STYLE_VALUES * 4];
        let mut file = File::open(&path)
            .map_err(|error| format!("Could not open {}: {error}", path.display()))?;
        file.seek(SeekFrom::Start((symbols * bytes.len()) as u64))
            .and_then(|_| file.read_exact(&mut bytes))
            .map_err(|error| {
                format!(
                    "Could not read a style row from {}: {error}",
                    path.display()
                )
            })?;
        let (words, _) = bytes.as_chunks::<4>();
        let style: Vec<_> = words.iter().copied().map(f32::from_le_bytes).collect();
        if style.iter().any(|sample| !sample.is_finite()) {
            return Err(format!("Invalid style data in {}", path.display()));
        }
        Ok(style)
    }
}

fn runtime() -> Result<&'static Runtime, String> {
    RUNTIME
        .get_or_init(Runtime::load)
        .as_ref()
        .map_err(Clone::clone)
}

fn input<T: PrimitiveTensorElementType + Clone + std::fmt::Debug + 'static, const N: usize>(
    shape: [usize; N],
    values: &[T],
) -> Result<TensorRef<'_, T>, String> {
    TensorRef::from_array_view((shape, values))
        .map_err(|error| format!("Could not prepare a voice model input: {error}"))
}

fn output<'a, T: PrimitiveTensorElementType>(
    outputs: &'a SessionOutputs<'_>,
    name: &str,
    expected_shape: &[i64],
) -> Result<&'a [T], String> {
    let (shape, values) = outputs
        .get(name)
        .ok_or_else(|| format!("Voice graph is missing output {name}"))?
        .try_extract_tensor::<T>()
        .map_err(|error| format!("Invalid voice graph output {name}: {error}"))?;
    if &**shape != expected_shape {
        return Err(format!(
            "Voice graph returned shape {shape:?} for {name}, expected {expected_shape:?}"
        ));
    }
    Ok(values)
}

fn floats(
    outputs: &SessionOutputs<'_>,
    name: &str,
    expected_shape: &[i64],
) -> Result<Vec<f32>, String> {
    let values = output::<f32>(outputs, name, expected_shape)?;
    if values.iter().any(|value| !value.is_finite()) {
        return Err(format!("Voice graph returned non-finite values in {name}"));
    }
    Ok(values.to_vec())
}

#[cfg(test)]
pub(super) fn environment() -> Result<&'static Environment, String> {
    Ok(&runtime()?.environment)
}

pub(super) fn encode(model: &str, text: &str) -> Result<Encoding, String> {
    if !valid_model(model) {
        return Err(format!("Unknown local voice model {model:?}"));
    }
    let symbols = text.chars().count();
    if !(1..=MAX_SYMBOLS).contains(&symbols) {
        return Err(format!(
            "A neural voice phrase requires 1 to {MAX_SYMBOLS} IPA symbols"
        ));
    }
    let mut input_ids = Vec::with_capacity(symbols + 2);
    input_ids.push(0);
    for symbol in text.chars() {
        input_ids
            .push(token_id(symbol).ok_or_else(|| format!("Unsupported Kokoro symbol {symbol:?}"))?);
    }
    input_ids.push(0);

    let token_count = input_ids.len();
    let runtime = runtime()?;
    let style = runtime.style(model, symbols)?;
    let mut encoder = lock_pool(
        &runtime.encoders,
        &runtime.next_encoder,
        "Voice encoder lock was poisoned",
    )?;
    let outputs = encoder
        .run(ort::inputs! {
            "input_ids" => input([1, token_count], input_ids.as_slice())?,
            "style" => input([1, STYLE_VALUES], style.as_slice())?,
            "speed" => input([1], &[1.0_f32][..])?,
        })
        .map_err(|error| format!("Voice encoder failed: {error}"))?;

    let durations = output::<i64>(&outputs, "duration", &[token_count as i64])?;
    if durations.iter().any(|value| !(1..=50).contains(value)) {
        return Err("Voice encoder returned a duration outside 1 to 50 frames".into());
    }
    let pitch_frames = 2 * durations.iter().sum::<i64>();
    Ok(Encoding {
        durations: durations.iter().map(|&value| value as usize).collect(),
        tokens: floats(
            &outputs,
            "tokens",
            &[1, CHANNELS as i64, token_count as i64],
        )?,
        f0: floats(&outputs, "f0", &[1, pitch_frames])?,
        energy: floats(&outputs, "energy", &[1, pitch_frames])?,
        style,
    })
}

pub(super) fn acoustic(
    features: &[f32],
    f0: &[f32],
    energy: &[f32],
    style: &[f32],
) -> Result<Vec<f32>, String> {
    let frames = features.len() / CHANNELS;
    if frames == 0
        || !features.len().is_multiple_of(CHANNELS)
        || f0.len() != frames * 2
        || energy.len() != f0.len()
        || style.len() != STYLE_VALUES
    {
        return Err("Invalid acoustic model input dimensions".into());
    }
    if [features, f0, energy, style]
        .into_iter()
        .flatten()
        .any(|value| !value.is_finite())
    {
        return Err("Acoustic model inputs must be finite".into());
    }
    let runtime = runtime()?;
    let mut acoustic = lock_pool(
        &runtime.acoustics,
        &runtime.next_acoustic,
        "Acoustic model lock was poisoned",
    )?;
    let outputs = acoustic
        .run(ort::inputs! {
            "features" => input([1, CHANNELS, frames], features)?,
            "f0" => input([1, f0.len()], f0)?,
            "energy" => input([1, energy.len()], energy)?,
            "style" => input([1, STYLE_VALUES], style)?,
        })
        .map_err(|error| format!("Acoustic model failed: {error}"))?;
    floats(&outputs, "acoustic", &[1, CHANNELS as i64, f0.len() as i64])
}

pub(super) fn synthesize(acoustic: &[f32], f0: &[f32], style: &[f32]) -> Result<Vec<f32>, String> {
    let frames = f0.len();
    if frames == 0
        || frames.checked_mul(CHANNELS) != Some(acoustic.len())
        || style.len() != STYLE_VALUES
    {
        return Err("Invalid voice synthesizer dimensions".into());
    }
    if [acoustic, f0, style]
        .into_iter()
        .flatten()
        .any(|value| !value.is_finite())
    {
        return Err("Voice synthesizer inputs must be finite".into());
    }
    let runtime = runtime()?;
    match &runtime.synth {
        #[cfg(target_os = "macos")]
        SynthEngine::Native(vocoder) => {
            let waveform = vocoder.synthesize(acoustic, f0, style)?;
            if waveform.iter().any(|v| !v.is_finite()) {
                return Err("Voice graph returned non-finite values in waveform".into());
            }
            Ok(waveform)
        }
        SynthEngine::Ort { sessions, next } => {
            let mut synth = lock_pool(sessions, next, "Voice synthesizer lock was poisoned")?;
            let outputs = synth
                .run(ort::inputs! {
                    "acoustic" => input([1, CHANNELS, frames], acoustic)?,
                    "f0" => input([1, frames], f0)?,
                    "style" => input([1, STYLE_VALUES], style)?,
                })
                .map_err(|error| format!("Voice synthesizer failed: {error}"))?;
            floats(&outputs, "waveform", &[1, 300 * frames as i64])
        }
    }
}

// Token IDs from the pinned Kokoro v1.0 ONNX Community tokenizer. IDs need
// not be contiguous, and the zero padding is added by encode.
fn token_id(symbol: char) -> Option<i64> {
    Some(match symbol {
        ';' => 1,
        ',' => 3,
        '.' => 4,
        '!' => 5,
        '?' => 6,
        '—' => 9,
        '…' => 10,
        ' ' => 16,
        'A' => 24,
        'I' => 25,
        'O' => 31,
        'W' => 39,
        'Y' => 41,
        'a' => 43,
        'b' => 44,
        'd' => 46,
        'e' => 47,
        'f' => 48,
        'h' => 50,
        'i' => 51,
        'j' => 52,
        'k' => 53,
        'l' => 54,
        'm' => 55,
        'n' => 56,
        'o' => 57,
        'p' => 58,
        's' => 61,
        't' => 62,
        'u' => 63,
        'v' => 64,
        'w' => 65,
        'z' => 68,
        'ɑ' => 69,
        'ɒ' => 71,
        'æ' => 72,
        'ɔ' => 76,
        'ð' => 81,
        'ʤ' => 82,
        'ə' => 83,
        'ɚ' => 85,
        'ɛ' => 86,
        'ɜ' => 87,
        'ɡ' => 92,
        'ɪ' => 102,
        'ŋ' => 112,
        'θ' => 119,
        'ɹ' => 123,
        'ɾ' => 125,
        'ʃ' => 131,
        'ʧ' => 133,
        'ʊ' => 135,
        'ʌ' => 138,
        'ʒ' => 147,
        'ʔ' => 148,
        'ˈ' => 156,
        'ˌ' => 157,
        _ => return None,
    })
}
