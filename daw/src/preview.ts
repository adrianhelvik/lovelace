// A tiny Web-Audio note-preview synth for the piano roll.
//
// The DAW's "real" audio runs entirely in the Rust engine: a session is
// rendered to a sample buffer and streamed (see transport.ts / src-tauri). That
// path is great for playback but far too slow for interactive auditioning — you
// can't re-render the song every time the cursor crosses a note. So previewing
// (option-drag scrubbing, key clicks) uses this independent browser-side synth.
//
// It approximates the *track's own* instrument — oscillator shape, filter, and
// amplitude envelope — parsed from the instrument expression (see
// `setInstrument`). It is not the Rust engine (no FM, supersaw detune, physical
// models), but matching osc + filter + ADSR means dragging the filter/envelope
// in the shape view and then auditioning a note actually *sounds* different —
// the see→grab→hear loop. One voice per sounding pitch, refcounted so
// overlapping notes of the same pitch don't double-trigger or cut each other.

import {
  extractFilter,
  extractEnvelope,
  extractOscType,
  extractMorph,
  morphHarmonics,
  type Envelope,
  type Filter,
  type Morph,
} from "./synthShape";

/** MIDI note number → frequency in Hz (A4 = 69 = 440 Hz, equal temperament). */
function midiToFreq(midi: number): number {
  return 440 * 2 ** ((midi - 69) / 12);
}

/** The slice of an instrument the browser preview can reproduce. */
interface PreviewSpec {
  osc: OscillatorType;
  filter: Filter | null;
  env: Envelope | null;
  /** Set when the instrument leads with a wavetable-morph oscillator — the
   *  preview reproduces its exact morphed timbre via a `PeriodicWave` instead of
   *  a built-in `osc.type`, so sculpting the morph is audible. */
  morph: Morph | null;
}

/** Web-Audio `BiquadFilterNode` type for a Lovelace filter kind (ladder → a
 *  plain lowpass; the 4-pole steepness isn't reproducible here). */
function biquadType(kind: Filter["kind"]): BiquadFilterType {
  switch (kind) {
    case "hpf":
      return "highpass";
    case "bpf":
      return "bandpass";
    default:
      return "lowpass"; // lpf, ladder
  }
}

/** A voice's sounding parameters. A bare number is shorthand for a centred
 *  voice at that velocity; the object form carries a per-note stereo pan
 *  (−1 L … +1 R) so the roll's Pan lane is audible while auditioning. */
export type VoiceParams = number | { velocity: number; pan?: number };

function voiceVelocity(p: VoiceParams): number {
  return typeof p === "number" ? p : p.velocity;
}
function voicePan(p: VoiceParams): number {
  return typeof p === "number" ? 0 : (p.pan ?? 0);
}

interface Voice {
  osc: OscillatorNode;
  gain: GainNode;
  /** Constant-power stereo panner carrying the note's per-note pan. */
  panner: StereoPannerNode;
  /** Sustain level the gain ramped up to — read back at note-off so the
   *  release ramp starts from the right place even mid-attack. */
  level: number;
  /** Release time (s) this voice should use at note-off — captured from the
   *  envelope in force when it started, so retuning the instrument mid-sustain
   *  doesn't change a voice's tail. */
  release: number;
  /** How many notes of this pitch are currently under the cursor. The voice
   *  stays alive until this hits zero, so a chord with a doubled pitch or two
   *  abutting same-pitch notes sustains cleanly. */
  refs: number;
}

export interface NotePreview {
  /** Point the preview at a track's instrument expression so auditioned notes
   *  take its oscillator, filter, and envelope. Safe to call often (e.g. on
   *  every keystroke while sculpting); only affects voices started afterwards. */
  setInstrument(expression: string): void;
  /** Reconcile the set of currently-sounding pitches with `active` (a map of
   *  pitch → {@link VoiceParams}: a velocity 0..1, optionally with a stereo
   *  pan −1..+1). Pitches present in `active` but not yet sounding
   *  start; pitches sounding but absent from `active` stop. Already-sounding
   *  pitches are left untouched (no retrigger). This single diff is what makes
   *  scrubbing "play newly encountered notes and release ones the cursor left". */
  setSounding(active: ReadonlyMap<number, VoiceParams>): void;
  /** Apply a pitch bend to every sounding voice and to voices started later,
   *  as a signed semitone offset (0 = no bend). Used by live MIDI play (sprint
   *  574); the piano-roll preview never calls it (stays at 0). */
  setBend(semitones: number): void;
  /** Release every sounding voice (e.g. on pointer-up / unmount). */
  stopAll(): void;
  /** Tear the audio graph down for good. */
  dispose(): void;
}

const ATTACK = 0.006; // seconds — short, just enough to avoid a click
const RELEASE = 0.06; // seconds — gentle tail so note-off isn't a click either
const MASTER_GAIN = 0.22; // headroom for a handful of simultaneous voices

export function createNotePreview(): NotePreview {
  let ctx: AudioContext | null = null;
  let master: GainNode | null = null;
  const voices = new Map<number, Voice>();
  // Current instrument approximation. Defaults to a neutral, lightly-filtered
  // sawtooth until setInstrument is called.
  let spec: PreviewSpec = { osc: "sawtooth", filter: null, env: null, morph: null };
  // Cache the built PeriodicWave so we don't rebuild it for every previewed note
  // — only when the morph position (or context) changes.
  let morphWave: { wave: PeriodicWave; morph: number } | null = null;
  // Current pitch bend in cents (semitones × 100), applied to every voice's
  // oscillator `detune`. Live MIDI pitch-bend drives this; 0 = no bend.
  let bendCents = 0;

  /** A `PeriodicWave` for the current morph position, matching the engine's
   *  morphed harmonic content. Cached until the morph value changes. */
  function morphPeriodicWave(c: AudioContext, morph: number): PeriodicWave {
    if (morphWave && morphWave.morph === morph) return morphWave.wave;
    const imag = morphHarmonics(morph, 32);
    const real = new Float32Array(imag.length); // pure sine series → no cosine terms
    const wave = c.createPeriodicWave(real, imag, { disableNormalization: false });
    morphWave = { wave, morph };
    return wave;
  }

  /** Lazily create (and resume) the AudioContext. Must be called from within a
   *  user-gesture handler the first time so the browser's autoplay policy lets
   *  audio through — the option+right-click scrub gesture qualifies. */
  function ensureCtx(): AudioContext | null {
    if (!ctx) {
      const Ctor =
        window.AudioContext ??
        (window as unknown as { webkitAudioContext?: typeof AudioContext })
          .webkitAudioContext;
      if (!Ctor) return null;
      ctx = new Ctor();
      master = ctx.createGain();
      master.gain.value = MASTER_GAIN;
      master.connect(ctx.destination);
    }
    if (ctx.state === "suspended") void ctx.resume();
    return ctx;
  }

  function startVoice(pitch: number, velocity: number, pan: number) {
    const c = ensureCtx();
    if (!c || !master) return;
    const now = c.currentTime;
    const level = Math.max(0, Math.min(1, velocity)) * 0.5 + 0.1;
    const osc = c.createOscillator();
    if (spec.morph) {
      osc.setPeriodicWave(morphPeriodicWave(c, spec.morph.morph));
    } else {
      osc.type = spec.osc;
    }
    osc.frequency.value = midiToFreq(pitch);
    osc.detune.value = bendCents; // inherit the live pitch-bend, if any
    // Amplitude envelope: the instrument's ADSR attack/decay/sustain when it has
    // one, else the short click-free default attack.
    const env = spec.env;
    const attack = env ? Math.max(0.001, env.attack) : ATTACK;
    const sustainLevel = env ? level * env.sustain : level;
    const clampHz = (f: number) => Math.max(20, Math.min(20000, f));

    // Reproduce the instrument's filter; without one, a gentle lowpass still
    // tames a raw saw/square's fizz into a rounder preview tone.
    const filter = c.createBiquadFilter();
    if (spec.filter) {
      filter.type = biquadType(spec.filter.kind);
      filter.Q.value = Math.max(0.0001, Math.min(30, spec.filter.q));
      const base = spec.filter.cutoff;
      const depth = spec.filter.velDepth ?? 0;
      if (spec.filter.velTracking && depth) {
        // lpf_vel: cutoff opens with velocity at note-on (engine sprint 549).
        filter.frequency.value = clampHz(base + Math.max(0, Math.min(1, velocity)) * depth);
      } else if (spec.filter.envTracking && depth && env) {
        // lpf_env: cutoff sweeps with the amp envelope (sprint 552) — ramp the
        // filter frequency on the same A/D/S shape as the gain.
        filter.frequency.setValueAtTime(clampHz(base), now);
        filter.frequency.linearRampToValueAtTime(clampHz(base + depth), now + attack);
        if (env.decay > 0) {
          filter.frequency.linearRampToValueAtTime(clampHz(base + depth * env.sustain), now + attack + env.decay);
        }
      } else {
        filter.frequency.value = clampHz(base);
      }
    } else {
      filter.type = "lowpass";
      filter.frequency.value = 3200;
      filter.Q.value = 0.7;
    }
    const gain = c.createGain();
    gain.gain.setValueAtTime(0, now);
    gain.gain.linearRampToValueAtTime(level, now + attack);
    if (env && env.decay > 0) {
      gain.gain.linearRampToValueAtTime(Math.max(0.0001, sustainLevel), now + attack + env.decay);
    }
    // Per-note stereo placement. StereoPannerNode uses an equal-power
    // (constant-power) pan law — the same sin/cos √-power balance the engine
    // applies (J. O. Smith, "Physical Audio Signal Processing"; DAFX §), so a
    // note drawn hard-left in the Pan lane auditions hard-left too.
    const panner = c.createStereoPanner();
    panner.pan.value = Math.max(-1, Math.min(1, pan));
    osc.connect(filter).connect(gain).connect(panner).connect(master);
    osc.start();
    voices.set(pitch, { osc, gain, panner, level: sustainLevel, release: env ? Math.max(0.01, env.release) : RELEASE, refs: 1 });
  }

  function stopVoice(pitch: number) {
    const v = voices.get(pitch);
    if (!v || !ctx) return;
    voices.delete(pitch);
    const now = ctx.currentTime;
    v.gain.gain.cancelScheduledValues(now);
    v.gain.gain.setValueAtTime(v.level, now);
    v.gain.gain.linearRampToValueAtTime(0.0001, now + v.release);
    v.osc.stop(now + v.release + 0.01);
    v.osc.onended = () => {
      v.osc.disconnect();
      v.gain.disconnect();
      v.panner.disconnect();
    };
  }

  return {
    setInstrument(expression) {
      const expr = expression?.trim() ?? "";
      spec = {
        osc: extractOscType(expr),
        filter: extractFilter(expr),
        env: extractEnvelope(expr),
        morph: extractMorph(expr),
      };
    },
    setSounding(active) {
      // Stop voices whose pitch is no longer active.
      for (const pitch of [...voices.keys()]) {
        if (!active.has(pitch)) stopVoice(pitch);
      }
      // Start voices for newly-active pitches; update the pan of ones already
      // sounding (so dragging the Pan lane over a held audition moves it live).
      for (const [pitch, params] of active) {
        const existing = voices.get(pitch);
        if (!existing) {
          startVoice(pitch, voiceVelocity(params), voicePan(params));
        } else if (ctx) {
          const p = Math.max(-1, Math.min(1, voicePan(params)));
          existing.panner.pan.setTargetAtTime(p, ctx.currentTime, 0.005);
        }
      }
    },
    setBend(semitones) {
      bendCents = semitones * 100;
      if (!ctx) return;
      const now = ctx.currentTime;
      for (const v of voices.values()) {
        // A short ramp avoids zipper noise on a fast bend sweep.
        v.osc.detune.cancelScheduledValues(now);
        v.osc.detune.setTargetAtTime(bendCents, now, 0.005);
      }
    },
    stopAll() {
      for (const pitch of [...voices.keys()]) stopVoice(pitch);
    },
    dispose() {
      for (const v of voices.values()) {
        try {
          v.osc.stop();
        } catch {
          // already stopped — fine
        }
        v.osc.disconnect();
        v.gain.disconnect();
        v.panner.disconnect();
      }
      voices.clear();
      if (ctx) void ctx.close();
      ctx = null;
      master = null;
    },
  };
}
