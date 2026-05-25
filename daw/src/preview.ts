// A tiny Web-Audio note-preview synth for the piano roll.
//
// The DAW's "real" audio runs entirely in the Rust engine: a session is
// rendered to a sample buffer and streamed (see transport.ts / src-tauri). That
// path is great for playback but far too slow for interactive auditioning — you
// can't re-render the song every time the cursor crosses a note. So previewing
// (option-drag scrubbing, key clicks) uses this independent browser-side synth.
//
// It deliberately does *not* try to reproduce the track's instrument; it's a
// neutral "what pitch is this" voice, the same role FL Studio's Playback/Scrub
// preview plays. One voice per sounding pitch, refcounted so overlapping notes
// of the same pitch don't double-trigger or cut each other off.

/** MIDI note number → frequency in Hz (A4 = 69 = 440 Hz, equal temperament). */
function midiToFreq(midi: number): number {
  return 440 * 2 ** ((midi - 69) / 12);
}

interface Voice {
  osc: OscillatorNode;
  gain: GainNode;
  /** Sustain level the gain ramped up to — read back at note-off so the
   *  release ramp starts from the right place even mid-attack. */
  level: number;
  /** How many notes of this pitch are currently under the cursor. The voice
   *  stays alive until this hits zero, so a chord with a doubled pitch or two
   *  abutting same-pitch notes sustains cleanly. */
  refs: number;
}

export interface NotePreview {
  /** Reconcile the set of currently-sounding pitches with `active` (a map of
   *  pitch → velocity 0..1). Pitches present in `active` but not yet sounding
   *  start; pitches sounding but absent from `active` stop. Already-sounding
   *  pitches are left untouched (no retrigger). This single diff is what makes
   *  scrubbing "play newly encountered notes and release ones the cursor left". */
  setSounding(active: ReadonlyMap<number, number>): void;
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

  function startVoice(pitch: number, velocity: number) {
    const c = ensureCtx();
    if (!c || !master) return;
    const now = c.currentTime;
    const level = Math.max(0, Math.min(1, velocity)) * 0.5 + 0.1;
    const osc = c.createOscillator();
    osc.type = "sawtooth";
    osc.frequency.value = midiToFreq(pitch);
    // A fixed low-pass tames the sawtooth's fizz into a rounder preview tone.
    const filter = c.createBiquadFilter();
    filter.type = "lowpass";
    filter.frequency.value = 3200;
    filter.Q.value = 0.7;
    const gain = c.createGain();
    gain.gain.setValueAtTime(0, now);
    gain.gain.linearRampToValueAtTime(level, now + ATTACK);
    osc.connect(filter).connect(gain).connect(master);
    osc.start();
    voices.set(pitch, { osc, gain, level, refs: 1 });
  }

  function stopVoice(pitch: number) {
    const v = voices.get(pitch);
    if (!v || !ctx) return;
    voices.delete(pitch);
    const now = ctx.currentTime;
    v.gain.gain.cancelScheduledValues(now);
    v.gain.gain.setValueAtTime(v.level, now);
    v.gain.gain.linearRampToValueAtTime(0.0001, now + RELEASE);
    v.osc.stop(now + RELEASE + 0.01);
    v.osc.onended = () => {
      v.osc.disconnect();
      v.gain.disconnect();
    };
  }

  return {
    setSounding(active) {
      // Stop voices whose pitch is no longer active.
      for (const pitch of [...voices.keys()]) {
        if (!active.has(pitch)) stopVoice(pitch);
      }
      // Start voices for newly-active pitches (leave sustaining ones alone).
      for (const [pitch, velocity] of active) {
        if (!voices.has(pitch)) startVoice(pitch, velocity);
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
      }
      voices.clear();
      if (ctx) void ctx.close();
      ctx = null;
      master = null;
    },
  };
}
