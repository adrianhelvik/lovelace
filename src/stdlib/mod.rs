//! Standard library of native audio processors for Lovelace.
//!
//! Provides oscillators, filters, envelopes, and effects implemented
//! in Rust for optimal performance in the audio thread.

pub mod biquad;
pub mod blend;
pub mod blep;
pub mod dynamics;
pub mod native_params;
pub mod osc;
pub mod filter;
pub mod env;
pub mod equalizer;
pub mod fx;
pub mod glide;
pub mod mix;
pub mod oversample;
pub mod sampler;
pub mod stereo_fx;

pub use osc::{Saw, Sine, Square, Triangle, Glottal, Pluck, Noise, PinkNoise, Wavetable, WavetableMorph, SuperSaw, NotePitchTracker};
pub use filter::{Lpf, Hpf, Bpf, CombFilter, Svf, FilterMode, LadderFilter, FormantFilter, SteepFilter, SteepKind};
pub use env::{Adsr, Ar, Lfo, EnvCurve};
pub use fx::{Delay, Reverb, Compressor, Gate, Drive, Chorus, Tremolo, TremoloShape, Vibrato, Doubler, Bitcrush, Saturate, SaturateMode, Exciter, DeEsser, Detector, Transient, Eq, TiltEq, Limiter, Flanger, Phaser, Wavefolder, Stutter, StutterDirection, PitchShift, LrLpf, LrHpf, BandSplitMid, BandMerge};
pub use equalizer::Equalizer;
pub use mix::Mixer;
pub use dynamics::{BandSettings, MultibandCompressor, SoftClipper};
pub use stereo_fx::{MidSide, MidSidePart, MonoBelow, Width};
pub use sampler::{Sampler, OneShotSampler};
