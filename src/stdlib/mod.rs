//! Standard library of native audio processors for Lovelace.
//!
//! Provides oscillators, filters, envelopes, and effects implemented
//! in Rust for optimal performance in the audio thread.

pub mod blep;
pub mod native_params;
pub mod osc;
pub mod filter;
pub mod env;
pub mod fx;
pub mod mix;
pub mod sampler;

pub use osc::{Saw, Sine, Square, Triangle, Glottal, Pluck, Noise, PinkNoise, Wavetable, WavetableMorph, SuperSaw, NotePitchTracker};
pub use filter::{Lpf, Hpf, Bpf, CombFilter, Svf, FilterMode, LadderFilter, FormantFilter};
pub use env::{Adsr, Ar, Lfo, EnvCurve};
pub use fx::{Delay, Reverb, Compressor, Gate, Drive, Chorus, Tremolo, TremoloShape, Vibrato, Doubler, Bitcrush, Saturate, SaturateMode, Exciter, DeEsser, Transient, Eq, TiltEq, Limiter, Flanger, Phaser, Wavefolder, Stutter, StutterDirection, PitchShift, LrLpf, LrHpf, BandSplitMid, BandMerge};
pub use mix::Mixer;
pub use sampler::{Sampler, OneShotSampler};
