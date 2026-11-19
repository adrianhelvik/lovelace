import { createSignal, onCleanup, onMount } from "solid-js";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import { keepBarAndBeat } from "./barPosition";
import { mixViewOf } from "./mixView";
import type { PlayState, Session, TransportStateEvent } from "./types";

export function samplesToBeats(
  samples: number,
  channels: number,
  sampleRate: number,
  bpm: number,
): number {
  if (channels === 0 || sampleRate === 0 || bpm === 0) return 0;
  const samplesPerBeat = sampleRate * (60 / bpm);
  return samples / channels / samplesPerBeat;
}

export function formatBBT(beats: number, beatsPerBar: number): string {
  const totalSubBeats = Math.floor(beats * 24);
  const totalBeats = Math.floor(totalSubBeats / 24);
  const tick = totalSubBeats % 24;
  const bar = Math.floor(totalBeats / beatsPerBar) + 1;
  const beat = (totalBeats % beatsPerBar) + 1;
  return `${bar}.${beat}.${String(tick).padStart(2, "0")}`;
}

export interface TransportApi {
  state: () => PlayState;
  positionSamples: () => number;
  totalSamples: () => number;
  sampleRate: () => number;
  channels: () => number;
  positionBeats: (bpm: number) => number;
  totalBeats: (bpm: number) => number;
  error: () => string | null;
  /** Whether the loop region is currently active. */
  loopEnabled: () => boolean;
  /** `[startBeat, endBeat]` of the loop region, or `null` if none is set. */
  loopRegion: () => [number, number] | null;
  /** Whether a metronome click is mixed into playback. */
  metronomeEnabled: () => boolean;
  /** Master output peak (linear 0..1+, with VU decay) — left / right. 0 when not playing. */
  level: () => { l: number; r: number };
  /** True while a streaming render is still filling the playback buffer ahead of
   *  the playhead (sprint 582) — drives a subtle "rendering ahead" hint. */
  rendering: () => boolean;
  play: (session: Session) => Promise<void>;
  /** Bring an edit into the playing song without stopping it. Only tracks
   *  whose content changed re-render, on background threads; each keeps
   *  playing its old audio until the new render reaches the playhead, then
   *  crossfades. No-op unless currently playing. */
  liveSwap: (session: Session, endBeat: number) => Promise<void>;
  /** Send the session's fader, pan, mute, solo and master settings to the
   *  playing song. Heard within a few milliseconds, with no re-render. Does
   *  nothing while stopped: the next Play carries them. */
  setMix: (session: Session) => Promise<void>;
  /** Re-render `session` while playing and keep the bar and beat the
   *  playhead is on, after a tempo or time-signature change. Returns false
   *  (and does nothing) when the engine is not playing a song render. */
  retime: (session: Session) => Promise<boolean>;
  /** True while the engine plays a song render whose tempo, bar length or
   *  swing differ from `session`. Such an edit needs `retime`, wherever it
   *  came from: a control, undo or redo. */
  needsRetime: (session: Session) => boolean;
  pause: () => Promise<void>;
  stop: () => Promise<void>;
  seek: (beat: number, bpm: number) => Promise<void>;
  /** Toggle the metronome; if currently playing, re-render and restart. */
  toggleMetronome: (session: Session) => Promise<void>;
  /** Set the loop region (beats) and enable looping. */
  setLoopRegion: (startBeat: number, endBeat: number, bpm: number) => Promise<void>;
  /** Toggle looping on/off (no-op if no region is set). */
  toggleLoop: (bpm: number) => Promise<void>;
  /** Remove the loop region entirely. */
  clearLoop: (bpm: number) => Promise<void>;
  /** Forget the cached render. The next `play(session)` will re-render via
   *  `transport_play` instead of resuming whatever buffer is in the engine.
   *  Use after something else has loaded a different buffer (e.g.
   *  auditioning a `.lace` script). */
  invalidateRender: () => void;
}

export function createTransport(): TransportApi {
  const [state, setState] = createSignal<PlayState>("stopped");
  const [positionSamples, setPositionSamples] = createSignal(0);
  const [totalSamples, setTotalSamples] = createSignal(0);
  const [sampleRate, setSampleRate] = createSignal(44100);
  const [channels, setChannels] = createSignal(2);
  const [error, setError] = createSignal<string | null>(null);

  const [metronomeEnabled, setMetronomeEnabled] = createSignal(false);
  const [rendering, setRendering] = createSignal(false);
  const [level, setLevel] = createSignal<{ l: number; r: number }>({ l: 0, r: 0 });
  const [loopEnabled, setLoopEnabled] = createSignal(false);
  const [loopStart, setLoopStart] = createSignal(0);
  const [loopEnd, setLoopEnd] = createSignal(0);
  const hasRegion = () => loopEnd() > loopStart();
  const loopRegion = (): [number, number] | null =>
    hasRegion() ? [loopStart(), loopEnd()] : null;

  async function pushLoop(bpm: number) {
    if (!isTauri()) {
      setError(null);
      return;
    }
    try {
      await invoke("transport_set_loop", {
        enabled: loopEnabled() && hasRegion(),
        startBeat: loopStart(),
        endBeat: loopEnd(),
        bpm,
      });
    } catch (e) {
      setError(String(e));
    }
  }

  let unlisten: Array<() => void> = [];

  onMount(async () => {
    const u1 = await listen<TransportStateEvent>("transport://state", (e) => {
      const p = e.payload;
      setState(p.state);
      setPositionSamples(p.position_samples);
      setTotalSamples(p.total_samples);
      setSampleRate(p.sample_rate);
      setChannels(p.channels);
      setRendering(p.rendering === true && p.state === "playing");
      if (p.state !== "playing") setLevel({ l: 0, r: 0 });
    });
    const u2 = await listen<number>("transport://position", (e) => {
      setPositionSamples(e.payload);
    });
    const u3 = await listen<string>("transport://error", (e) => {
      setError(e.payload);
    });
    const u4 = await listen<{ l: number; r: number }>("transport://level", (e) => {
      setLevel(e.payload);
    });
    unlisten = [u1, u2, u3, u4];
  });

  onCleanup(() => unlisten.forEach((fn) => fn()));

  // The session + metronome flag we last rendered into the playback buffer.
  // If they're unchanged when the user hits Play (from stopped *or* paused) we
  // just resume the existing buffer from wherever the cursor sits — which is 0
  // after a stop, so play→stop→play replays from the top without re-rendering.
  // Any edit produces a fresh session object, which forces a re-render here.
  let lastRenderedSession: Session | null = null;
  let lastRenderedMetro = false;
  // Tempo, bar length and swing of the song render in the engine. Tempo and
  // bar length turn the playhead's sample position into beats. Null when the
  // engine holds no song render (see `invalidateRender`).
  let engineTiming: { bpm: number; beatsPerBar: number; swing: number } | null = null;
  const timingOf = (session: Session) => ({
    bpm: session.bpm,
    beatsPerBar: session.time_signature[0],
    swing: session.swing ?? 0,
  });

  async function seek(beat: number, bpm: number) {
    try {
      await invoke("transport_seek", { beat, bpm });
    } catch (e) {
      setError(String(e));
    }
  }

  async function doPlay(session: Session) {
    setError(null);
    try {
      if (
        state() !== "playing" &&
        session === lastRenderedSession &&
        metronomeEnabled() === lastRenderedMetro
      ) {
        await invoke("transport_resume");
        return;
      }
      lastRenderedSession = session;
      lastRenderedMetro = metronomeEnabled();
      engineTiming = timingOf(session);
      await invoke("transport_play", { session, metronome: metronomeEnabled() });
      await pushLoop(session.bpm);
    } catch (e) {
      setError(String(e));
    }
  }

  return {
    state,
    positionSamples,
    totalSamples,
    sampleRate,
    channels,
    positionBeats: (bpm) =>
      samplesToBeats(positionSamples(), channels(), sampleRate(), bpm),
    totalBeats: (bpm) =>
      samplesToBeats(totalSamples(), channels(), sampleRate(), bpm),
    error,
    loopEnabled,
    loopRegion,
    metronomeEnabled,
    level,
    rendering,
    play: doPlay,
    liveSwap: async (session, endBeat) => {
      if (state() !== "playing") return;
      try {
        await invoke("transport_swap", {
          session,
          metronome: metronomeEnabled(),
          endBeat,
        });
        // The engine now plays this session, so Play after a pause resumes it.
        lastRenderedSession = session;
        lastRenderedMetro = metronomeEnabled();
        engineTiming = timingOf(session);
      } catch (e) {
        setError(String(e));
      }
    },
    setMix: async (session) => {
      if (state() === "stopped") return;
      try {
        await invoke("transport_set_mix", { mix: mixViewOf(session) });
      } catch (e) {
        setError(String(e));
      }
    },
    pause: async () => {
      try {
        await invoke("transport_pause");
      } catch (e) {
        setError(String(e));
      }
    },
    stop: async () => {
      if (!isTauri()) {
        setState("stopped");
        setPositionSamples(0);
        setLevel({ l: 0, r: 0 });
        setError(null);
        return;
      }
      try {
        await invoke("transport_stop");
      } catch (e) {
        setError(String(e));
      }
    },
    retime: async (session) => {
      const from = engineTiming;
      if (state() !== "playing" || !from) return false;
      const beat = samplesToBeats(positionSamples(), channels(), sampleRate(), from.bpm);
      const target = keepBarAndBeat(beat, from.beatsPerBar, session.time_signature[0]);
      // The engine keeps its sample position across a re-render, so seek
      // afterwards. The re-render also sends the loop region at the new tempo.
      await doPlay(session);
      await seek(target, session.bpm);
      return true;
    },
    needsRetime: (session) => {
      const from = engineTiming;
      if (state() !== "playing" || !from) return false;
      const to = timingOf(session);
      return to.bpm !== from.bpm || to.beatsPerBar !== from.beatsPerBar || to.swing !== from.swing;
    },
    seek,
    setLoopRegion: async (startBeat, endBeat, bpm) => {
      const a = Math.max(0, Math.min(startBeat, endBeat));
      const b = Math.max(startBeat, endBeat);
      setLoopStart(a);
      setLoopEnd(b);
      setLoopEnabled(b > a);
      await pushLoop(bpm);
    },
    toggleLoop: async (bpm) => {
      if (!hasRegion()) return;
      setLoopEnabled((v) => !v);
      await pushLoop(bpm);
    },
    clearLoop: async (bpm) => {
      setLoopStart(0);
      setLoopEnd(0);
      setLoopEnabled(false);
      await pushLoop(bpm);
    },
    toggleMetronome: async (session) => {
      setMetronomeEnabled((v) => !v);
      if (state() === "playing") await doPlay(session);
    },
    /** Forget the cached render. After this, the next `play(session)` will
     *  always re-render via `transport_play` instead of resuming the buffer
     *  currently in the engine. Used when something else has loaded a
     *  different buffer into the engine (e.g. auditioning a `.lace` script). */
    invalidateRender: () => {
      lastRenderedSession = null;
      engineTiming = null;
    },
  };
}
