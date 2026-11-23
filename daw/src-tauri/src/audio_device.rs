//! The Audio settings: which output plays the song, at which sample rate and
//! buffer size, and the record offset.
//!
//! The choice is kept in `audio-settings.json` in the app's profile folder.
//! [`resolve_output`] turns it into the stream to open, given the outputs
//! that exist. It is a pure function, so the fallback to the system output
//! is tested without a device.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// The rates the dialog offers when the device allows them.
pub const COMMON_RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];
/// The buffer sizes the dialog offers when the device allows them.
pub const BUFFER_SIZES: [u32; 6] = [64, 128, 256, 512, 1024, 2048];
const SETTINGS_FILE: &str = "audio-settings.json";

/// What the person chose in the Audio dialog. `None` means "what the system
/// or the device uses".
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AudioSettings {
    /// The output's name. `None` follows the system output.
    pub output_device: Option<String>,
    pub sample_rate: Option<u32>,
    pub buffer_frames: Option<u32>,
    /// Moves a recorded take earlier by this many ms, on top of the latency
    /// the system reports. A negative value moves it later.
    pub record_offset_ms: f64,
}

impl AudioSettings {
    /// The settings kept in `dir`, or the defaults when there are none or the
    /// file cannot be read.
    pub fn load(dir: &Path) -> Self {
        std::fs::read_to_string(dir.join(SETTINGS_FILE))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("The profile folder cannot be created: {e}"))?;
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let temp = dir.join(format!("{SETTINGS_FILE}.tmp"));
        std::fs::write(&temp, text).map_err(|e| format!("The Audio settings cannot be saved: {e}"))?;
        std::fs::rename(&temp, dir.join(SETTINGS_FILE)).map_err(|e| format!("The Audio settings cannot be saved: {e}"))
    }
}

/// One output as the system describes it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputDevice {
    pub name: String,
    pub is_default: bool,
    /// The rate the device runs at now.
    pub current_rate: u32,
    /// The rates from [`COMMON_RATES`] the device allows.
    pub sample_rates: Vec<u32>,
    /// The sizes from [`BUFFER_SIZES`] the device allows. Empty when the
    /// device does not say.
    pub buffer_sizes: Vec<u32>,
}

impl OutputDevice {
    /// Describes a device from its rate ranges and buffer range.
    pub fn from_ranges(
        name: String,
        is_default: bool,
        current_rate: u32,
        rate_ranges: &[(u32, u32)],
        buffer_range: Option<(u32, u32)>,
    ) -> Self {
        let mut sample_rates: Vec<u32> =
            COMMON_RATES.iter().copied().filter(|r| rate_ranges.iter().any(|(lo, hi)| lo <= r && r <= hi)).collect();
        if !sample_rates.contains(&current_rate) && current_rate > 0 {
            sample_rates.push(current_rate);
            sample_rates.sort_unstable();
        }
        let buffer_sizes = match buffer_range {
            Some((lo, hi)) => BUFFER_SIZES.iter().copied().filter(|b| lo <= *b && *b <= hi).collect(),
            None => Vec::new(),
        };
        Self { name, is_default, current_rate, sample_rates, buffer_sizes }
    }
}

/// The stream to open for some [`AudioSettings`].
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedOutput {
    /// The device to open.
    pub device: String,
    /// The chosen output is not there, so `device` is the system output.
    pub missing: Option<String>,
    pub sample_rate: u32,
    /// `None` leaves the device's own buffer size.
    pub buffer_frames: Option<u32>,
}

/// The output, rate and buffer to open. A chosen output that is gone gives
/// way to the system output. A rate or a buffer the device does not allow
/// gives way to the device's own.
pub fn resolve_output(settings: &AudioSettings, devices: &[OutputDevice]) -> Option<ResolvedOutput> {
    let chosen = settings.output_device.as_deref().and_then(|name| devices.iter().find(|d| d.name == name));
    let missing = settings.output_device.clone().filter(|_| chosen.is_none());
    let device = chosen.or_else(|| devices.iter().find(|d| d.is_default)).or_else(|| devices.first())?;
    let sample_rate = settings
        .sample_rate
        .filter(|rate| device.sample_rates.contains(rate))
        .unwrap_or(device.current_rate);
    let buffer_frames = settings.buffer_frames.and_then(|size| {
        if device.buffer_sizes.is_empty() {
            return None;
        }
        let lo = *device.buffer_sizes.first()?;
        let hi = *device.buffer_sizes.last()?;
        Some(size.clamp(lo, hi))
    });
    Some(ResolvedOutput { device: device.name.clone(), missing, sample_rate, buffer_frames })
}

/// What the Audio dialog and the transport bar show about the open output.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioStatus {
    pub settings: AudioSettings,
    /// The output that plays, or `None` when no output could be opened.
    pub device: Option<String>,
    /// The chosen output that is gone, while the system output plays.
    pub missing: Option<String>,
    pub sample_rate: u32,
    /// The buffer size in frames, when known.
    pub buffer_frames: Option<u32>,
    /// The rate Lovelace mixes at. The output converts it to `sample_rate`.
    pub mix_rate: u32,
    /// From the moment a buffer is written to the moment it is heard.
    pub output_latency_ms: Option<f64>,
    /// Why no output plays, in words for the person.
    pub error: Option<String>,
}

/// The notice for an output that went away.
pub fn missing_notice(name: &str) -> String {
    format!("The output {name} is gone. Lovelace plays through the system output until it is back.")
}

/// The notice for an output that came back.
pub fn returned_notice(name: &str) -> String {
    format!("The output {name} is back. Lovelace plays through it again.")
}

/// The latency the system reports for a device, in frames: its buffer, the
/// device's own latency, its safety offset and its first stream's latency.
/// `None` where the system does not say.
#[cfg(target_os = "macos")]
pub fn reported_latency_frames(name: &str, input: bool) -> Option<u32> {
    use coreaudio::audio_unit::macos_helpers::get_device_id_from_name;
    use coreaudio::sys::{
        kAudioDevicePropertyBufferFrameSize, kAudioDevicePropertyLatency, kAudioDevicePropertySafetyOffset, kAudioDevicePropertyStreams,
        kAudioObjectPropertyElementMaster, kAudioObjectPropertyScopeInput, kAudioObjectPropertyScopeOutput,
        kAudioStreamPropertyLatency, AudioObjectGetPropertyData, AudioObjectGetPropertyDataSize, AudioObjectID,
        AudioObjectPropertyAddress,
    };
    let device = get_device_id_from_name(name)?;
    let scope = if input { kAudioObjectPropertyScopeInput } else { kAudioObjectPropertyScopeOutput };
    let read_u32 = |object: AudioObjectID, selector: u32| -> Option<u32> {
        let address = AudioObjectPropertyAddress { mSelector: selector, mScope: scope, mElement: kAudioObjectPropertyElementMaster };
        let mut value: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        // SAFETY: `value` and `size` describe a u32 the call writes into.
        let status = unsafe {
            AudioObjectGetPropertyData(object, &address, 0, std::ptr::null(), &mut size, &mut value as *mut u32 as *mut _)
        };
        (status == 0).then_some(value)
    };
    let mut frames = read_u32(device, kAudioDevicePropertyLatency)?;
    frames += read_u32(device, kAudioDevicePropertySafetyOffset).unwrap_or(0);
    frames += read_u32(device, kAudioDevicePropertyBufferFrameSize).unwrap_or(0);
    let address = AudioObjectPropertyAddress { mSelector: kAudioDevicePropertyStreams, mScope: scope, mElement: kAudioObjectPropertyElementMaster };
    let mut size: u32 = 0;
    // SAFETY: the call writes the size of the stream list into `size`.
    let status = unsafe { AudioObjectGetPropertyDataSize(device, &address, 0, std::ptr::null(), &mut size) };
    if status == 0 && size as usize >= std::mem::size_of::<AudioObjectID>() {
        let mut streams = vec![0 as AudioObjectID; size as usize / std::mem::size_of::<AudioObjectID>()];
        // SAFETY: `streams` holds `size` bytes.
        let status = unsafe {
            AudioObjectGetPropertyData(device, &address, 0, std::ptr::null(), &mut size, streams.as_mut_ptr() as *mut _)
        };
        if status == 0 {
            frames += read_u32(streams[0], kAudioStreamPropertyLatency).unwrap_or(0);
        }
    }
    Some(frames)
}

#[cfg(not(target_os = "macos"))]
pub fn reported_latency_frames(_name: &str, _input: bool) -> Option<u32> {
    None
}

/// Sets the rate a device runs at. Only the Audio dialog's Sample rate does
/// this, when the person picks a rate the device is not running at.
#[cfg(target_os = "macos")]
pub fn set_device_rate(name: &str, rate: u32) -> Result<(), String> {
    use coreaudio::audio_unit::macos_helpers::{get_device_id_from_name, set_device_sample_rate};
    let device = get_device_id_from_name(name).ok_or_else(|| format!("The output {name} is gone."))?;
    set_device_sample_rate(device, rate as f64).map_err(|e| format!("The output {name} cannot run at {rate} Hz: {e}"))
}

#[cfg(not(target_os = "macos"))]
pub fn set_device_rate(_name: &str, _rate: u32) -> Result<(), String> {
    Ok(())
}

/// Stops a stream and lets it go. cpal 0.15 on macOS keeps a stream opened on
/// a listed device alive after a drop: its disconnect listener holds the
/// stream, so its callback keeps running. A paused stream no longer calls
/// back.
pub fn close_stream(stream: cpal::Stream) {
    use cpal::traits::StreamTrait;
    let _ = stream.pause();
    drop(stream);
}

/// Milliseconds from frames at `rate`.
pub fn frames_to_ms(frames: u32, rate: u32) -> f64 {
    if rate == 0 {
        0.0
    } else {
        frames as f64 * 1000.0 / rate as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(name: &str, is_default: bool, current_rate: u32) -> OutputDevice {
        OutputDevice::from_ranges(name.into(), is_default, current_rate, &[(44_100, 96_000)], Some((32, 4096)))
    }

    #[test]
    fn a_device_offers_the_common_rates_and_buffer_sizes_it_allows() {
        let d = OutputDevice::from_ranges("Scarlett 2i2".into(), false, 48_000, &[(44_100, 48_000), (96_000, 96_000)], Some((128, 1024)));
        assert_eq!(d.sample_rates, vec![44_100, 48_000, 96_000]);
        assert_eq!(d.buffer_sizes, vec![128, 256, 512, 1024]);
    }

    #[test]
    fn the_system_output_plays_at_its_own_rate_by_default() {
        let devices = [device("MacBook Speakers", true, 48_000), device("Scarlett 2i2", false, 44_100)];
        let resolved = resolve_output(&AudioSettings::default(), &devices).unwrap();
        assert_eq!(resolved, ResolvedOutput { device: "MacBook Speakers".into(), missing: None, sample_rate: 48_000, buffer_frames: None });
    }

    #[test]
    fn a_chosen_output_plays_at_the_chosen_rate_and_buffer() {
        let devices = [device("MacBook Speakers", true, 48_000), device("Scarlett 2i2", false, 44_100)];
        let settings = AudioSettings {
            output_device: Some("Scarlett 2i2".into()),
            sample_rate: Some(96_000),
            buffer_frames: Some(64),
            record_offset_ms: 0.0,
        };
        let resolved = resolve_output(&settings, &devices).unwrap();
        assert_eq!(resolved, ResolvedOutput { device: "Scarlett 2i2".into(), missing: None, sample_rate: 96_000, buffer_frames: Some(64) });
    }

    #[test]
    fn an_output_that_is_gone_gives_way_to_the_system_output_and_says_so() {
        let devices = [device("MacBook Speakers", true, 48_000)];
        let settings = AudioSettings { output_device: Some("Scarlett 2i2".into()), sample_rate: Some(96_000), ..Default::default() };
        let resolved = resolve_output(&settings, &devices).unwrap();
        assert_eq!(resolved.device, "MacBook Speakers");
        assert_eq!(resolved.missing.as_deref(), Some("Scarlett 2i2"));
        assert_eq!(
            missing_notice("Scarlett 2i2"),
            "The output Scarlett 2i2 is gone. Lovelace plays through the system output until it is back."
        );
    }

    #[test]
    fn a_rate_or_buffer_the_device_does_not_allow_gives_way_to_its_own() {
        let devices = [OutputDevice::from_ranges("Speakers".into(), true, 48_000, &[(48_000, 48_000)], Some((256, 1024)))];
        let settings = AudioSettings { sample_rate: Some(44_100), buffer_frames: Some(64), ..Default::default() };
        let resolved = resolve_output(&settings, &devices).unwrap();
        assert_eq!((resolved.sample_rate, resolved.buffer_frames), (48_000, Some(256)));
    }

    #[test]
    fn a_closed_output_stream_stops_calling_back() {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::sync::Arc;
        use std::time::Duration;
        let host = cpal::default_host();
        // Find the output in the list, as the engine does. Without an output,
        // there is nothing to check.
        let Some(name) = host.default_output_device().and_then(|d| d.name().ok()) else { return };
        let Some(device) = host.output_devices().ok().and_then(|mut it| it.find(|d| d.name().is_ok_and(|n| n == name))) else { return };
        let Ok(config) = device.default_output_config() else { return };
        let calls = Arc::new(AtomicU64::new(0));
        let counted = calls.clone();
        let stream = device
            .build_output_stream(
                &config.config(),
                move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    data.fill(0.0);
                    counted.fetch_add(1, Ordering::Relaxed);
                },
                |_| {},
                None,
            )
            .unwrap();
        stream.play().unwrap();
        std::thread::sleep(Duration::from_millis(200));
        close_stream(stream);
        std::thread::sleep(Duration::from_millis(50));
        let closed_at = calls.load(Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(calls.load(Ordering::Relaxed), closed_at, "the closed stream still renders into the output");
    }

    #[test]
    fn the_settings_are_kept_between_runs() {
        let dir = std::env::temp_dir().join(format!("lovelace-audio-settings-{}", std::process::id()));
        let settings = AudioSettings {
            output_device: Some("Scarlett 2i2".into()),
            sample_rate: Some(48_000),
            buffer_frames: Some(256),
            record_offset_ms: 4.5,
        };
        settings.save(&dir).unwrap();
        assert_eq!(AudioSettings::load(&dir), settings);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
