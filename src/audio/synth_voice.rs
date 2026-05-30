//! Polyphonic synth voice pool.
//!
//! Each SynthVoice holds a cloned signal chain (oscillator -> filters -> effects)
//! from a synth definition. The SynthVoicePool manages N voices for polyphonic playback.

use super::graph::{Processor, ProcessContext};

/// A single polyphonic synth voice with its own cloned signal chain.
pub struct SynthVoice {
    /// Processors in the chain, ordered from oscillator (head) to output (tail).
    chain: Vec<Box<dyn Processor>>,
    /// Intermediate buffers for chaining processors.
    buffers: Vec<Vec<f32>>,
    /// Whether this voice is currently active.
    active: bool,
    /// MIDI pitch of the current note.
    pitch: u8,
    /// Velocity of the current note.
    velocity: f64,
    /// Gate signal (1.0 while held, 0.0 after release).
    gate: f64,
    /// Time since note on (in samples).
    age: u64,
    /// Time since release (in samples).
    release_time: u64,
    /// Release duration in samples.
    release_samples: u64,
    /// ADSR envelope state.
    attack_samples: u64,
    decay_samples: u64,
    sustain_level: f32,
    /// Envelope level at the moment note_off was called.
    ///
    /// The release ramp descends from this value, not from `sustain_level`,
    /// so releasing mid-attack or mid-decay produces a smooth fade instead
    /// of a discontinuous jump to sustain followed by a fade (audible click).
    release_start_level: f32,
}

impl SynthVoice {
    /// Create a new voice by cloning processors from a template chain.
    fn from_template(template: &[Box<dyn Processor>], block_size: usize, sample_rate: f64) -> Option<Self> {
        let mut chain = Vec::with_capacity(template.len());
        for proc in template {
            match proc.clone_processor() {
                Some(cloned) => chain.push(cloned),
                None => return None, // Can't clone this processor
            }
        }

        let buffers = (0..chain.len() + 1)
            .map(|_| vec![0.0f32; block_size])
            .collect();

        Some(Self {
            chain,
            buffers,
            active: false,
            pitch: 60,
            velocity: 0.0,
            gate: 0.0,
            age: 0,
            release_time: 0,
            release_samples: (sample_rate * 0.1) as u64,
            attack_samples: (sample_rate * 0.01) as u64,
            decay_samples: (sample_rate * 0.05) as u64,
            sustain_level: 0.7,
            release_start_level: 0.0,
        })
    }

    /// Trigger a note on this voice, optionally overriding the ADSR envelope.
    fn note_on(&mut self, pitch: u8, velocity: f64, adsr: Option<(f64, f64, f32, f64)>, sample_rate: f64) {
        self.pitch = pitch;
        self.velocity = velocity;
        self.gate = 1.0;
        self.age = 0;
        self.release_time = 0;
        self.active = true;

        // Apply ADSR if provided
        if let Some((attack, decay, sustain, release)) = adsr {
            self.attack_samples = (attack * sample_rate) as u64;
            self.decay_samples = (decay * sample_rate) as u64;
            self.sustain_level = sustain;
            self.release_samples = (release * sample_rate) as u64;
        }

        // Set frequency on the first processor (oscillator).
        //
        // ORDER MATTERS for Karplus-Strong (Pluck): `set_param("freq")` calls
        // `rebuild_delay_line()`, which resizes the delay buffer to the new
        // frequency's period length.  If we called `reset()` first, it would
        // excite the OLD-sized buffer; then `rebuild_delay_line()` would extend
        // it with zeros, leaving the tail of every KS period silent for the
        // rest of the note.  Setting freq first ensures `reset()` / `excite()`
        // fills the correctly-sized delay line.
        let freq = 440.0 * 2.0_f64.powf((pitch as f64 - 69.0) / 12.0);
        if let Some(osc) = self.chain.first_mut() {
            osc.set_param("freq", freq as f32);
            osc.reset();
        }

        // Push the note's velocity into the chain so velocity-tracking
        // processors (e.g. a `lpf_vel` filter) can open up on harder notes.
        // Inert for every processor that doesn't read "velocity" (the default),
        // so it never changes an existing patch's sound.
        for proc in self.chain.iter_mut() {
            proc.set_param("velocity", velocity as f32);
        }
    }

    /// Release this voice.
    fn note_off(&mut self) {
        // Capture current envelope level for a click-free release from any ADSR phase.
        self.release_start_level = self.envelope(0);
        self.gate = 0.0;
        self.release_time = 0;
    }

    /// Calculate ADSR envelope value.
    fn envelope(&self, sample_offset: u64) -> f32 {
        let age = self.age + sample_offset;

        if self.gate > 0.5 {
            if age < self.attack_samples {
                age as f32 / self.attack_samples.max(1) as f32
            } else if age < self.attack_samples + self.decay_samples {
                let decay_pos = (age - self.attack_samples) as f32 / self.decay_samples.max(1) as f32;
                1.0 - (1.0 - self.sustain_level) * decay_pos
            } else {
                self.sustain_level
            }
        } else {
            // Ramp from the captured release_start_level, not sustain_level, so
            // releasing mid-attack / mid-decay is click-free.
            let release_pos = self.release_time + sample_offset;
            if release_pos < self.release_samples {
                self.release_start_level * (1.0 - release_pos as f32 / self.release_samples.max(1) as f32)
            } else {
                0.0
            }
        }
    }

    /// Process this voice for one block, returning output in the provided buffer.
    fn process(&mut self, ctx: &ProcessContext, output: &mut [f32]) {
        let block_size = ctx.block_size;

        if !self.active {
            output.iter_mut().take(block_size).for_each(|s| *s = 0.0);
            return;
        }

        // Push the current amp-envelope level into the chain so envelope-tracking
        // filters (`lpf_env`) sweep their cutoff with the note. Block-rate
        // (~5 ms at 256 samples) — smooth enough for a filter sweep, and inert
        // for every processor that doesn't read "env_mod".
        let env_level = self.envelope(0);
        for proc in self.chain.iter_mut() {
            proc.set_param("env_mod", env_level);
        }

        // Process the signal chain: each processor's output feeds the next's input
        for (i, proc) in self.chain.iter_mut().enumerate() {
            let (input_buf, output_buf) = if i == 0 {
                // First processor (oscillator): no input
                let (left, right) = self.buffers.split_at_mut(1);
                (&left[0] as &[f32], &mut right[0])
            } else {
                // Subsequent processors: previous output is input
                let (left, right) = self.buffers.split_at_mut(i + 1);
                (&left[i] as &[f32], &mut right[0])
            };

            if i == 0 {
                proc.process(ctx, &[], output_buf);
            } else {
                proc.process(ctx, &[input_buf], output_buf);
            }
        }

        // Get the final processor's output
        let final_idx = self.chain.len();
        let chain_output = if final_idx > 0 {
            &self.buffers[final_idx]
        } else {
            // Empty chain, output silence
            output.iter_mut().take(block_size).for_each(|s| *s = 0.0);
            return;
        };

        // Apply ADSR envelope, velocity, and headroom
        for i in 0..block_size.min(output.len()) {
            let env = self.envelope(i as u64);
            output[i] = chain_output.get(i).copied().unwrap_or(0.0)
                * env * self.velocity as f32 * 0.3;
        }

        // Update timing
        self.age += block_size as u64;
        if self.gate < 0.5 {
            self.release_time += block_size as u64;
            if self.release_time > self.release_samples {
                self.active = false;
            }
        }
    }
}

/// Pool of polyphonic synth voices, all cloned from the same signal chain template.
pub struct SynthVoicePool {
    voices: Vec<SynthVoice>,
    /// Block size for processing.
    _block_size: usize,
    /// Sample rate.
    _sample_rate: f64,
    /// Number of voices currently active (including release tails).
    active_voice_count: usize,
    /// Output mix buffer.
    mix_buffer: Vec<f32>,
    /// Temp buffer for individual voice processing.
    voice_buffer: Vec<f32>,
}

impl SynthVoicePool {
    /// Create a new voice pool from a template signal chain.
    ///
    /// `template` is a list of processors representing one voice's signal chain
    /// (e.g., [Saw, Lpf, Drive]). Each voice gets a cloned copy.
    ///
    /// Returns `None` if any processor in the template doesn't support
    /// `clone_processor()`. Callers **must** check the return value — silently
    /// discarding it leaves the track with no voice pool and produces silence.
    #[must_use]
    pub fn new(
        template: &[Box<dyn Processor>],
        max_voices: usize,
        block_size: usize,
        sample_rate: f64,
    ) -> Option<Self> {
        let mut voices = Vec::with_capacity(max_voices);
        for _ in 0..max_voices {
            match SynthVoice::from_template(template, block_size, sample_rate) {
                Some(voice) => voices.push(voice),
                None => return None, // Template contains un-clonable processor
            }
        }

        Some(Self {
            voices,
            _block_size: block_size,
            _sample_rate: sample_rate,
            active_voice_count: 0,
            mix_buffer: vec![0.0; block_size],
            voice_buffer: vec![0.0; block_size],
        })
    }

    /// Trigger a note, stealing the oldest finished voice if needed.
    pub fn note_on(&mut self, pitch: u8, velocity: f64, adsr: Option<(f64, f64, f32, f64)>) {
        // Find a free voice index, or steal the oldest
        let mut idx = None;
        for (i, v) in self.voices.iter().enumerate() {
            if !v.active {
                idx = Some(i);
                break;
            }
        }
        if idx.is_none() {
            // Steal the oldest active voice
            let mut oldest_age = 0;
            for (i, v) in self.voices.iter().enumerate() {
                if v.active && v.age >= oldest_age {
                    oldest_age = v.age;
                    idx = Some(i);
                }
            }
        }

        if let Some(i) = idx {
            let was_active = self.voices[i].active;
            self.voices[i].note_on(pitch, velocity, adsr, self._sample_rate);
            if !was_active {
                self.active_voice_count += 1;
            }
        }
    }

    /// Release all voices playing a given pitch.
    pub fn note_off(&mut self, pitch: u8) {
        for voice in &mut self.voices {
            if voice.active && voice.pitch == pitch && voice.gate > 0.5 {
                voice.note_off();
            }
        }
    }

    /// Process all active voices and mix to the output buffer.
    pub fn process(&mut self, ctx: &ProcessContext) -> &[f32] {
        let block_size = ctx.block_size;
        self.mix_buffer.resize(block_size, 0.0);
        self.mix_buffer.fill(0.0);
        self.voice_buffer.resize(block_size, 0.0);

        for voice in &mut self.voices {
            if !voice.active {
                continue;
            }
            voice.process(ctx, &mut self.voice_buffer);
            if !voice.active {
                self.active_voice_count = self.active_voice_count.saturating_sub(1);
            }
            for (out, &src) in self.mix_buffer.iter_mut().zip(self.voice_buffer.iter()) {
                *out += src;
            }
        }

        &self.mix_buffer
    }

    /// Number of currently active voices.
    pub fn active_count(&self) -> usize {
        self.active_voice_count
    }
}

/// A `Processor` adapter that wraps a `SynthVoicePool` so the pool's output can
/// flow through the signal graph as a normal node. This is the foundation that
/// lets per-track polyphonic synths feed buses, sends, and master FX chains —
/// previously the pool lived outside the graph entirely and its samples were
/// summed by the engine in a separate code path (see `audio/mod.rs` per-track
/// rendering). In Sprint α.0 this wrapper is additive: nothing in `AudioEngine`
/// uses it yet. Later sprints migrate the per-track path onto it.
pub struct VoicePoolNode {
    pool: SynthVoicePool,
}

impl VoicePoolNode {
    pub fn new(pool: SynthVoicePool) -> Self {
        Self { pool }
    }

    pub fn pool(&self) -> &SynthVoicePool {
        &self.pool
    }

    pub fn pool_mut(&mut self) -> &mut SynthVoicePool {
        &mut self.pool
    }

    pub fn note_on(&mut self, pitch: u8, velocity: f64, adsr: Option<(f64, f64, f32, f64)>) {
        self.pool.note_on(pitch, velocity, adsr);
    }

    pub fn note_off(&mut self, pitch: u8) {
        self.pool.note_off(pitch);
    }

    pub fn active_count(&self) -> usize {
        self.pool.active_count()
    }
}

impl Processor for VoicePoolNode {
    fn process(&mut self, ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        let mix = self.pool.process(ctx);
        let len = output.len().min(mix.len());
        output[..len].copy_from_slice(&mix[..len]);
        if len < output.len() {
            output[len..].fill(0.0);
        }
    }

    fn set_param(&mut self, _name: &str, _value: f32) {}

    fn reset(&mut self) {}

    fn debug_name(&self) -> &'static str {
        "VoicePool"
    }

    fn note_on(&mut self, pitch: u8, velocity: f64, adsr: Option<(f64, f64, f32, f64)>) {
        self.pool.note_on(pitch, velocity, adsr);
    }

    fn note_off(&mut self, pitch: u8) {
        self.pool.note_off(pitch);
    }

    fn active_count(&self) -> usize {
        self.pool.active_count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::graph::{Constant, PassThrough};
    use crate::audio::buffer::BufferPool;

    /// Owns a `BufferPool` and lends it to a `ProcessContext`.
    ///
    /// Replaces the previous `Box::leak` pattern, which permanently leaked the
    /// pool allocation — harmless in short-lived tests but incompatible with
    /// memory sanitizers and MIRI.
    struct TestCtx {
        buffers: BufferPool,
        sample_rate: f64,
        block_size: usize,
    }

    impl TestCtx {
        fn new(sample_rate: f64, block_size: usize) -> Self {
            Self { buffers: BufferPool::new(block_size, 8), sample_rate, block_size }
        }

        fn ctx(&mut self) -> ProcessContext<'_> {
            ProcessContext {
                sample_rate: self.sample_rate,
                block_size: self.block_size,
                channels: 1,
                buffers: &mut self.buffers,
                time_samples: 0,
                tempo: 120.0,
                time_sig: (4, 4),
                mod_sources: None,
            }
        }
    }

    fn rms(buf: &[f32]) -> f32 {
        let sum: f32 = buf.iter().map(|s| s * s).sum();
        (sum / buf.len() as f32).sqrt()
    }

    #[test]
    fn single_processor_chain_produces_output() {
        let template: Vec<Box<dyn Processor>> = vec![Box::new(Constant::new(0.5))];
        let mut pool = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
        pool.note_on(69, 0.8, None);

        let mut tc = TestCtx::new(44100.0, 256);
        let ctx = tc.ctx();
        let output = pool.process(&ctx);
        assert!(rms(output) > 0.01, "single-processor chain should produce output, got rms={}", rms(output));
    }

    #[test]
    fn three_processor_chain_passes_signal() {
        let template: Vec<Box<dyn Processor>> = vec![
            Box::new(Constant::new(0.5)),
            Box::new(PassThrough),
            Box::new(PassThrough),
        ];
        let mut pool = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
        pool.note_on(69, 0.8, None);

        let mut tc = TestCtx::new(44100.0, 256);
        let ctx = tc.ctx();
        let output = pool.process(&ctx);
        assert!(rms(output) > 0.01, "three-processor chain should pass signal through, got rms={}", rms(output));
    }

    #[test]
    fn saw_oscillator_through_voice_pool() {
        use crate::stdlib::osc::Saw;

        let template: Vec<Box<dyn Processor>> = vec![Box::new(Saw::new(440.0))];
        let mut pool = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
        pool.note_on(69, 0.8, None);

        let mut tc = TestCtx::new(44100.0, 256);
        let ctx = tc.ctx();
        let output = pool.process(&ctx);
        assert!(rms(output) > 0.01, "saw oscillator should produce output, got rms={}", rms(output));
    }

    #[test]
    fn lpf_reduces_energy() {
        use crate::stdlib::osc::Saw;
        use crate::stdlib::filter::Lpf;

        let dry_template: Vec<Box<dyn Processor>> = vec![Box::new(Saw::new(440.0))];
        let filtered_template: Vec<Box<dyn Processor>> = vec![
            Box::new(Saw::new(440.0)),
            Box::new(Lpf::new(500.0, 0.0)),
        ];

        let mut dry_pool = SynthVoicePool::new(&dry_template, 4, 256, 44100.0).unwrap();
        let mut filt_pool = SynthVoicePool::new(&filtered_template, 4, 256, 44100.0).unwrap();

        dry_pool.note_on(69, 0.8, None);
        filt_pool.note_on(69, 0.8, None);

        let mut tc1 = TestCtx::new(44100.0, 256);
        let dry_output = dry_pool.process(&tc1.ctx()).to_vec();

        let mut tc2 = TestCtx::new(44100.0, 256);
        let filt_output = filt_pool.process(&tc2.ctx()).to_vec();

        let dry_rms = rms(&dry_output);
        let filt_rms = rms(&filt_output);

        assert!(filt_rms < dry_rms, "filter should reduce energy: dry_rms={}, filt_rms={}", dry_rms, filt_rms);
        assert!(filt_rms > 0.001, "filter should not kill signal entirely, got rms={}", filt_rms);
    }

    #[test]
    fn note_off_releases_voice() {
        let template: Vec<Box<dyn Processor>> = vec![Box::new(Constant::new(0.5))];
        let mut pool = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
        pool.note_on(69, 0.8, None);
        assert_eq!(pool.active_count(), 1);

        pool.note_off(69);

        // Process several blocks to allow release envelope to finish
        let mut tc = TestCtx::new(44100.0, 256);
        let ctx = tc.ctx();
        for _ in 0..50 {
            pool.process(&ctx);
        }

        assert_eq!(pool.active_count(), 0, "voice should be released after note_off and release envelope");
    }

    #[test]
    fn voice_steal_keeps_active_count_capped() {
        let template: Vec<Box<dyn Processor>> = vec![Box::new(Constant::new(0.5))];
        let mut pool = SynthVoicePool::new(&template, 2, 256, 44100.0).unwrap();
        pool.note_on(60, 0.8, None);
        pool.note_on(64, 0.8, None);
        assert_eq!(pool.active_count(), 2);

        // Third note steals the oldest active voice; active count should stay capped.
        pool.note_on(67, 0.8, None);
        assert_eq!(pool.active_count(), 2);

        pool.note_off(60);
        pool.note_off(64);
        pool.note_off(67);
        let mut tc = TestCtx::new(44100.0, 256);
        let ctx = tc.ctx();
        for _ in 0..50 {
            pool.process(&ctx);
        }
        assert_eq!(pool.active_count(), 0);
    }

    #[test]
    fn peak_output_within_sane_range() {
        use crate::stdlib::osc::Saw;

        let template: Vec<Box<dyn Processor>> = vec![Box::new(Saw::new(440.0))];
        let mut pool = SynthVoicePool::new(&template, 8, 256, 44100.0).unwrap();

        // Trigger 4 simultaneous notes
        pool.note_on(60, 0.8, None);
        pool.note_on(64, 0.8, None);
        pool.note_on(67, 0.8, None);
        pool.note_on(72, 0.8, None);

        let mut tc = TestCtx::new(44100.0, 256);
        let ctx = tc.ctx();
        let output = pool.process(&ctx);

        let peak = output.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
        assert!(peak < 1.5, "peak should not clip: peak={}", peak);
        assert!(peak > 0.01, "output should not be silent: peak={}", peak);
    }

    #[test]
    fn graph_extracted_chain_produces_output() {
        // This test goes through the REAL code path: graph → extract_chain → clone → pool
        // (Our other tests create templates directly, bypassing graph extraction)
        use crate::stdlib::osc::Saw;
        use crate::stdlib::filter::Lpf;
        use crate::audio::graph::SignalGraph;

        let mut graph = SignalGraph::new(44100.0, 256, 1);
        let saw_id = graph.add_node(Box::new(Saw::new(440.0)));
        let lpf_id = graph.add_node(Box::new(Lpf::new(800.0, 0.5)));
        graph.connect(saw_id, lpf_id);

        let chain = graph.extract_chain(lpf_id);
        assert_eq!(chain.len(), 2, "chain should be [Saw, Lpf]");
        assert_eq!(chain[0], saw_id);
        assert_eq!(chain[1], lpf_id);

        let template = graph.clone_chain_processors(&chain)
            .expect("clone_chain_processors should succeed");
        assert_eq!(template.len(), 2);

        let mut pool = SynthVoicePool::new(&template, 4, 256, 44100.0)
            .expect("pool creation should succeed");
        pool.note_on(69, 0.8, None);

        let mut tc = TestCtx::new(44100.0, 256);
        let ctx = tc.ctx();
        let output = pool.process(&ctx);
        let r = rms(output);
        assert!(r > 0.01, "graph-extracted chain should produce output, got rms={}", r);
    }

    #[test]
    fn graph_extracted_modulated_chain_produces_output() {
        // Same as above but with lpf_mod-style modulation (LFO + Saw → Lpf)
        use crate::stdlib::osc::Saw;
        use crate::stdlib::filter::Lpf;
        use crate::audio::graph::SignalGraph;
        use crate::audio::modulation::{Lfo, LfoShape};

        let mut graph = SignalGraph::new(44100.0, 256, 1);
        let lfo_id = graph.add_node(Box::new(Lfo::new(4.0, LfoShape::Sine)));
        let saw_id = graph.add_node(Box::new(Saw::new(440.0)));
        let lpf_id = graph.add_node(Box::new(Lpf::new(300.0, 0.7).with_mod_depth(2000.0)));

        // lpf_mod connects LFO first, Arrow connects Saw second
        graph.connect(lfo_id, lpf_id);
        graph.connect(saw_id, lpf_id);

        let chain = graph.extract_chain(lpf_id);
        assert_eq!(chain.len(), 2, "chain should be [Saw, Lpf], not [LFO, Lpf]");
        assert_eq!(chain[0], saw_id, "first in chain should be Saw (audio), not LFO");
        assert_eq!(chain[1], lpf_id);

        let template = graph.clone_chain_processors(&chain)
            .expect("clone_chain_processors should succeed");

        let mut pool = SynthVoicePool::new(&template, 4, 256, 44100.0)
            .expect("pool creation should succeed");
        pool.note_on(69, 0.8, None);

        let mut tc = TestCtx::new(44100.0, 256);
        let ctx = tc.ctx();
        let output = pool.process(&ctx);
        let r = rms(output);
        assert!(r > 0.01, "modulated graph-extracted chain should produce output, got rms={}", r);
    }

    #[test]
    fn voice_pool_node_matches_bare_pool_output() {
        // Wrapping a pool as a Processor must not change its output. If this drifts,
        // every test downstream of α.1 silently changes meaning.
        use crate::stdlib::osc::Saw;

        let template: Vec<Box<dyn Processor>> = vec![Box::new(Saw::new(440.0))];
        let mut bare = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
        let wrapped_pool = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
        let mut node = VoicePoolNode::new(wrapped_pool);

        bare.note_on(69, 0.8, None);
        node.note_on(69, 0.8, None);

        let mut tc1 = TestCtx::new(44100.0, 256);
        let bare_out = bare.process(&tc1.ctx()).to_vec();

        let mut wrapped_out = vec![0.0f32; 256];
        let mut tc2 = TestCtx::new(44100.0, 256);
        node.process(&tc2.ctx(), &[], &mut wrapped_out);

        assert_eq!(
            bare_out, wrapped_out,
            "VoicePoolNode output must match bare SynthVoicePool output sample-for-sample"
        );
    }

    #[test]
    fn voice_pool_node_audio_flows_through_bus_fx_chain() {
        // The point of Sprint α.0: a polyphonic voice pool, once wrapped as a graph
        // node, can be wired into a bus and have its audio actually processed by the
        // bus's effect chain. This is the missing piece behind PL-000009 for the DAW.
        use crate::stdlib::osc::Saw;
        use crate::stdlib::filter::Lpf;
        use crate::audio::graph::SignalGraph;

        fn render(use_bus_fx: bool) -> f32 {
            let template: Vec<Box<dyn Processor>> = vec![Box::new(Saw::new(440.0))];
            let mut pool = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
            pool.note_on(69, 0.8, None);
            let node = VoicePoolNode::new(pool);

            let mut graph = SignalGraph::new(44100.0, 256, 1);
            let pool_id = graph.add_node(Box::new(node));

            let _ = graph.create_bus("master"); // NodeId accessed by name via get_bus_output
            assert!(graph.send_to_bus(pool_id, "master"));

            let output_id = if use_bus_fx {
                let lpf_id = graph.add_node(Box::new(Lpf::new(300.0, 0.0)));
                assert!(graph.set_bus_effects("master", lpf_id));
                lpf_id
            } else {
                graph.get_bus_output("master").expect("bus exists")
            };
            graph.set_output(output_id);

            let buffers = Box::leak(Box::new(BufferPool::new(256, 8)));
            let mut ctx = ProcessContext {
                sample_rate: 44100.0,
                block_size: 256,
            channels: 1,
                buffers,
                time_samples: 0,
                tempo: 120.0,
                time_sig: (4, 4),
                mod_sources: None,
            };
            let out = graph.process(&mut ctx).expect("graph has output");
            rms(out)
        }

        let dry = render(false);
        let filtered = render(true);

        assert!(dry > 0.01, "dry bus output must produce audio, got rms={}", dry);
        assert!(filtered > 0.0001, "filtered bus output must not be silent, got rms={}", filtered);
        assert!(
            filtered < dry * 0.8,
            "bus LPF must measurably reduce energy: dry={}, filtered={}",
            dry,
            filtered
        );
    }

    #[test]
    fn modulated_filter_produces_varying_output() {
        use crate::stdlib::osc::Saw;
        use crate::stdlib::filter::Lpf;
        use crate::audio::modulation::{Lfo, LfoShape};

        // Build a filter with embedded LFO mod_source (simulating voice pool extraction)
        let lfo: Box<dyn Processor> = Box::new(Lfo::new(4.0, LfoShape::Sine));
        let mut lpf = Lpf::new(300.0, 0.7).with_mod_depth(2000.0);
        lpf.set_mod_source(lfo);

        let template: Vec<Box<dyn Processor>> = vec![
            Box::new(Saw::new(440.0)),
            Box::new(lpf),
        ];

        let mut pool = SynthVoicePool::new(&template, 4, 4410, 44100.0).unwrap();
        pool.note_on(69, 0.8, None);

        let mut tc = TestCtx::new(44100.0, 4410);
        let ctx = tc.ctx();
        let output = pool.process(&ctx);

        // Should produce audible output
        let rms_val = rms(output);
        assert!(rms_val > 0.001, "modulated filter pool should produce output, got rms={}", rms_val);

        // Output should vary over time (the LFO sweeps the cutoff)
        let first_quarter: f32 = output[..1102].iter().map(|s| s * s).sum::<f32>() / 1102.0;
        let third_quarter: f32 = output[2205..3307].iter().map(|s| s * s).sum::<f32>() / 1102.0;
        let diff = (first_quarter - third_quarter).abs();
        assert!(diff > 0.0001, "output energy should vary across block due to LFO, diff={}", diff);
    }
}
