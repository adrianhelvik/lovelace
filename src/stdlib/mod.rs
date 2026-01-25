//! Standard library of native audio processors for Lovelace.
//!
//! Provides oscillators, filters, envelopes, and effects implemented
//! in Rust for optimal performance in the audio thread.

pub mod osc;
pub mod filter;
pub mod env;
pub mod fx;
pub mod mix;

pub use osc::{Saw, Sine, Square, Triangle, Noise, Wavetable};
pub use filter::{Lpf, Hpf, Bpf, Svf, FilterMode};
pub use env::{Adsr, Ar, Lfo};
pub use fx::{Delay, Reverb, Compressor, Drive, Chorus};
pub use mix::Mixer;
