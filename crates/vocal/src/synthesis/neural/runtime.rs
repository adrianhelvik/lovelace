use std::env;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use ort::environment::Environment;
use ort::session::{Session, SessionOutputs};
use ort::value::{PrimitiveTensorElementType, TensorRef};

use super::CHANNELS;

const PACK: &str = "kokoro-82m-v1.0";
const APP_ID: &str = "com.lovelace.daw";
const STYLE_VALUES: usize = 256;
pub(super) const MAX_SYMBOLS: usize = 509;

static RUNTIME: Mutex<Option<Runtime>> = Mutex::new(None);

pub(super) struct Encoding {
    pub(super) durations: Vec<usize>,
    pub(super) tokens: Vec<f32>,
    pub(super) f0: Vec<f32>,
    pub(super) energy: Vec<f32>,
    pub(super) style: Vec<f32>,
}

struct Runtime {
    directory: PathBuf,
    encoder: Session,
    acoustic: Session,
    synth: Session,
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

fn load_session(environment: &Environment, path: &Path) -> Result<Session, String> {
    let builder = Session::builder(environment).map_err(|error| error.to_string())?;
    // On macOS ort selects Core ML automatically. It compiles hundreds of
    // temporary models per process, which a process-wide session cache can
    // leave on disk at exit. The CPU path also starts faster for short takes.
    #[cfg(target_os = "macos")]
    let builder = builder
        .with_auto_device(ort::session::builder::AutoDevicePolicy::PreferCPU)
        .map_err(|error| error.to_string())?;
    builder
        .with_intra_threads(4)
        .map_err(|error| error.to_string())?
        // Only one stage runs at a time. Let the other thread pools sleep
        // while a take renders alongside the rest of the DAW.
        .with_intra_op_spinning(false)
        .map_err(|error| error.to_string())?
        .with_deterministic_compute(true)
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
        for path in [
            &library,
            &directory.join("encoder.onnx"),
            &directory.join("acoustic.onnx"),
            &directory.join("synth.onnx"),
        ] {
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
        let encoder = load_session(&environment, &directory.join("encoder.onnx"))?;
        let acoustic = load_session(&environment, &directory.join("acoustic.onnx"))?;
        let synth = load_session(&environment, &directory.join("synth.onnx"))?;
        Ok(Self {
            directory,
            encoder,
            acoustic,
            synth,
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

fn runtime() -> Result<MutexGuard<'static, Option<Runtime>>, String> {
    let mut session = RUNTIME
        .lock()
        .map_err(|_| "Local voice runtime lock was poisoned")?;
    if session.is_none() {
        *session = Some(Runtime::load()?);
    }
    Ok(session)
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
    let mut session = runtime()?;
    let runtime = session
        .as_mut()
        .ok_or("Local voice runtime is unavailable")?;
    let style = runtime.style(model, symbols)?;
    let outputs = runtime
        .encoder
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
    let mut session = runtime()?;
    let runtime = session
        .as_mut()
        .ok_or("Local voice runtime is unavailable")?;
    let outputs = runtime
        .acoustic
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
    let mut session = runtime()?;
    let runtime = session
        .as_mut()
        .ok_or("Local voice runtime is unavailable")?;
    let outputs = runtime
        .synth
        .run(ort::inputs! {
            "acoustic" => input([1, CHANNELS, frames], acoustic)?,
            "f0" => input([1, frames], f0)?,
            "style" => input([1, STYLE_VALUES], style)?,
        })
        .map_err(|error| format!("Voice synthesizer failed: {error}"))?;
    floats(&outputs, "waveform", &[1, 300 * frames as i64])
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
