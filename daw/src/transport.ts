import { batch, createSignal, onMount } from "solid-js";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import { keepBarAndBeat } from "./barPosition";
import { mixViewOf } from "./mixView";
import { removeOnCleanup } from "./subscription";
import { beatAtSample, sameTiming, tempoMapOf, type SongTiming } from "./tempoMap";
import type { PlayState, Session, TempoChange, TransportStateEvent } from "./types";

export function formatBBT(beats: number, beatsPerBar: number): string {
  const totalSubBeats = Math.floor(beats * 24);
  const totalBeats = Math.floor(totalSubBeats / 24);
  const tick = totalSubBeats % 24;
  const bar = Math.floor(totalBeats / beatsPerBar) + 1;
  const beat = (totalBeats % beatsPerBar) + 1;
  return `${bar}.${beat}.${String(tick).padStart(2, "0")}`;
}

/** A loop setting as the engine receives it. The engine turns its beats into
 *  samples through the tempo map of `bpm`, `tempoChanges` and
 *  `timeSignature`, so the setting is right only for a song with that timing. */
export interface EngineLoop {
  enabled: boolean;
  startBeat: number;
  endBeat: number;
  bpm: number;
  tempoChanges: TempoChange[];
  timeSignature: [number, number];
}

/** The song timing the engine converts a loop with. */
const loopTiming = (loop: EngineLoop): SongTiming =>
  ({ bpm: loop.bpm, time_signature: loop.timeSignature, tempo_changes: loop.tempoChanges });

export const sameLoop = (a: EngineLoop | null, b: EngineLoop | null) =>
  a === b || (a != null && b != null && a.enabled === b.enabled && a.startBeat === b.startBeat && a.endBeat === b.endBeat
    && sameTiming(loopTiming(a), loopTiming(b)));

/** The arguments `transport_seek` and `transport_set_loop` take to turn beats
 *  into samples the way the render places them. */
const engineTimingArgs = (timing: SongTiming) => ({
  bpm: timing.bpm,
  tempoChanges: timing.tempo_changes ?? [],
  timeSignature: timing.time_signature,
});

export interface TransportApi {
  /** What the engine does, as the newest state event that reflects every
   *  command sent says. */
  state: () => PlayState;
  /** Counts the state events taken as the engine's state. */
  reports: () => number;
  /** True once a state event was taken as the engine's state. Before that,
   *  `state` is only a default. */
  known: () => boolean;
  /** True after the engine did not answer a command in time, until its next
   *  state event. */
  unanswered: () => boolean;
  positionSamples: () => number;
  totalSamples: () => number;
  sampleRate: () => number;
  channels: () => number;
  /** The playhead in beats of a song with `timing`. */
  positionBeats: (timing: SongTiming) => number;
  /** The length of the engine's song in beats of a song with `timing`. */
  totalBeats: (timing: SongTiming) => number;
  error: () => string | null;
  /** Counts the times the song reached its end by itself. */
  ended: () => number;
  /** Whether the loop the UI shows is on. */
  loopEnabled: () => boolean;
  /** `[startBeat, endBeat]` of the loop the UI shows, or `null` if none is set. */
  loopRegion: () => [number, number] | null;
  /** The loop the UI shows, as the engine needs it for a song with `timing`. */
  loopFor: (timing: SongTiming) => EngineLoop;
  /** The loop the engine was last told, or null when unknown, as when a page
   *  starts. */
  engineLoop: () => EngineLoop | null;
  /** Tells the engine `loop`. Only the playback owner calls this. */
  sendLoop: (loop: EngineLoop) => Promise<boolean>;
  /** Whether a metronome click is mixed into playback. */
  metronomeEnabled: () => boolean;
  /** Master output peak (linear 0..1+, with VU decay) — left / right. 0 when not playing. */
  level: () => { l: number; r: number };
  /** True while a streaming render is still filling the playback buffer ahead of
   *  the playhead (sprint 582) — drives a subtle "rendering ahead" hint. */
  rendering: () => boolean;
  /** Plays `session`. Resolves false when the engine refused or did not
   *  answer. `unanswered` tells the two apart. */
  play: (session: Session) => Promise<boolean>;
  /** Bring an edit into the playing song without stopping it. Only tracks
   *  whose content changed re-render, on background threads; each keeps
   *  playing its old audio until the new render reaches the playhead, then
   *  crossfades. No-op unless currently playing. */
  liveSwap: (session: Session, endBeat: number) => Promise<void>;
  /** Send the session's fader, pan, mute, solo and master settings to the
   *  playing song. Heard within a few milliseconds, with no re-render. Does
   *  nothing while stopped: the next Play carries them. "Playing" starts with
   *  the Play's reply, so a mix sent right after it is not lost. */
  setMix: (session: Session) => Promise<void>;
  /** Re-render `session` while playing, after a tempo, tempo-change or
   *  time-signature change. Resolves the beat to seek to so the playhead keeps its bar and
   *  beat, or null when the engine is not playing a song render (then it does
   *  nothing) or the re-render did not play. */
  retime: (session: Session) => Promise<number | null>;
  /** True while the engine plays a song render whose tempo, tempo changes,
   *  bar length or swing differ from `session`. Such an edit needs `retime`, wherever it
   *  came from: a control, undo or redo. */
  needsRetime: (session: Session) => boolean;
  pause: () => Promise<void>;
  /** Resumes the loaded song where it stands. Does nothing while it plays. */
  resume: () => Promise<boolean>;
  /** Resolves true once the engine ran the Stop. */
  stop: () => Promise<boolean>;
  /** Moves the playhead to `beat` of a song with `timing`. */
  seek: (beat: number, timing: SongTiming) => Promise<void>;
  /** Toggle the metronome; if currently playing, re-render and restart. */
  toggleMetronome: (session: Session) => Promise<void>;
  /** Set the loop region (beats) and turn the loop on. The playback owner
   *  brings the engine in line. */
  setLoopRegion: (startBeat: number, endBeat: number) => void;
  /** Toggle looping on/off (no-op if no region is set). */
  toggleLoop: () => void;
  /** Remove the loop region entirely. */
  clearLoop: () => void;
  /** Forget the cached render. The next `play(session)` will re-render via
   *  `transport_play` instead of resuming whatever buffer is in the engine.
   *  Use after something else has loaded a different buffer (e.g.
   *  auditioning a `.lace` script). */
  invalidateRender: () => void;
}

/** How long a command waits for the engine's event before it gives up. */
const ENGINE_ANSWER_MS = 5000;
export const ENGINE_SILENT = "The audio engine did not answer within 5 seconds.";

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

  const loopFor = (timing: SongTiming): EngineLoop =>
    ({ enabled: loopEnabled() && hasRegion(), startBeat: loopStart(), endBeat: loopEnd(), ...engineTimingArgs(timing) });
  const [engineLoop, setEngineLoop] = createSignal<EngineLoop | null>(null);

  /** Tells the engine `loop`. The loop command has no number: the engine
   *  queues it in order with the other commands, so it is done when queued. */
  async function sendLoop(loop: EngineLoop): Promise<boolean> {
    if (!isTauri()) {
      setError(null);
      return true;
    }
    setEngineLoop(loop);
    try {
      await invoke("transport_set_loop", { ...loop });
      return true;
    } catch (e) {
      setError(String(e));
      if (engineLoop() === loop) setEngineLoop(null);
      return false;
    }
  }

  // Every Play, Resume, Pause, Stop and Seek takes a number
  // from the engine when the engine receives it, and its reply carries that
  // number. A command received later has a higher number, whichever frontend
  // sent it. The engine runs commands later, in order, and puts the newest
  // number it has run in each state event.
  //
  // So an event is the engine's state once every command has replied and the
  // event's number is at least the newest reply's. Until then the newest event
  // waits here: an event can arrive before the reply of the command it
  // reflects. A command is done when an event with its number is the state.
  // A natural end is such an event that says the song ended by itself. When
  // no event with a command's number comes in time, the engine did not
  // answer, and the next event is taken as its state, whatever its number.
  // Until the subscription to the state events has taken effect, an event
  // the engine emits never arrives. A command sent before then is done when
  // its event arrives, or else once the subscription took effect: it is
  // queued, and every later command runs after it. The state stays unknown
  // until an event arrives, which the next command's event does at the latest.
  let listening = false;
  let markListening: () => void = () => {};
  const subscription = new Promise<void>((resolve) => { markListening = resolve; });
  let repliesDue = 0;
  let newestQueued = 0;
  let engineRan = 0;
  let adopted = 0;
  let waitingEvent: TransportStateEvent | null = null;
  let takeNextEvent = false;
  const [ended, setEnded] = createSignal(0);
  const [reports, setReports] = createSignal(0);
  const known = () => reports() > 0;
  const [unanswered, setUnanswered] = createSignal(false);
  /** Commands that wait to be done. `timer` runs until the engine answers. */
  const waiting: Array<{ serial: number; done: (ran: boolean) => void; timer?: ReturnType<typeof setTimeout> }> = [];

  /** Takes the waiting event as the engine's state when it reflects every
   *  command sent. */
  function adoptWaitingEvent() {
    const p = waitingEvent;
    if (!p) return;
    if (!takeNextEvent && (repliesDue > 0 || p.serial < newestQueued)) return;
    waitingEvent = null;
    takeNextEvent = false;
    adopted = p.serial;
    batch(() => {
      const before = state();
      setState(p.state);
      if (p.ended && p.state === "stopped" && before === "playing") setEnded((count) => count + 1);
      if (p.state !== "playing") setLevel({ l: 0, r: 0 });
      setUnanswered(false);
      setReports((count) => count + 1);
    });
    for (const entry of waiting.filter((item) => item.serial <= adopted)) {
      waiting.splice(waiting.indexOf(entry), 1);
      clearTimeout(entry.timer);
      entry.done(true);
    }
  }

  /** Resolves true once the state reflects command `serial`. Resolves false
   *  when the engine does not answer in time. */
  function ran(serial: number) {
    if (adopted >= serial) return Promise.resolve(true);
    return new Promise<boolean>((done) => {
      const entry: (typeof waiting)[number] = { serial, done };
      waiting.push(entry);
      if (engineRan >= serial) return;
      entry.timer = setTimeout(() => {
        waiting.splice(waiting.indexOf(entry), 1);
        setError(ENGINE_SILENT);
        takeNextEvent = true;
        setUnanswered(true);
        done(false);
      }, ENGINE_ANSWER_MS);
    });
  }

  /** Sends `command`, and resolves true once the engine ran it. Resolves
   *  false when the engine refused it or did not answer. */
  async function numbered(command: string, args?: Record<string, unknown>): Promise<boolean> {
    const sentListening = listening;
    repliesDue++;
    let serial: number | null = null;
    try {
      serial = await (args ? invoke<number>(command, args) : invoke<number>(command));
    } catch (e) {
      setError(String(e));
    } finally {
      // Every reply, good or bad, ends here. An event that waited for this
      // reply may be the state now.
      repliesDue--;
      if (serial != null) newestQueued = Math.max(newestQueued, serial);
      adoptWaitingEvent();
    }
    if (serial == null) return false;
    if (sentListening) return ran(serial);
    // Its event may have come before anyone listened.
    await subscription;
    return true;
  }

  onMount(() => {
    const subscribed = listen<TransportStateEvent>("transport://state", (e) => {
      const p = e.payload;
            // An event with an older number than one already seen was emitted
      // before it, and says nothing newer.
      if (p.serial < engineRan) return;
      engineRan = p.serial;
      setPositionSamples(p.position_samples);
      setTotalSamples(p.total_samples);
      setSampleRate(p.sample_rate);
      setChannels(p.channels);
      setRendering(p.rendering === true && p.state === "playing");
      // The engine answered these. They are done once the state reflects them.
      for (const entry of waiting) if (entry.serial <= engineRan) clearTimeout(entry.timer);
      waitingEvent = p;
      adoptWaitingEvent();
    });
    removeOnCleanup(subscribed);
    const nowListening = () => { listening = true; markListening(); };
    void subscribed.then(nowListening, nowListening);
    removeOnCleanup(listen<number>("transport://position", (e) => {
      setPositionSamples(e.payload);
    }));
    removeOnCleanup(listen<string>("transport://error", (e) => {
      setError(e.payload);
    }));
    removeOnCleanup(listen<{ l: number; r: number }>("transport://level", (e) => {
      setLevel(e.payload);
    }));
  });

  // The session + metronome flag we last rendered into the playback buffer.
  // If they're unchanged when the user hits Play (from stopped *or* paused) we
  // just resume the existing buffer from wherever the cursor sits — which is 0
  // after a stop, so play→stop→play replays from the top without re-rendering.
  // Any edit produces a fresh session object, which forces a re-render here.
  let lastRenderedSession: Session | null = null;
  let lastRenderedMetro = false;
  // Tempo, tempo changes, bar length and swing of the song render in the
  // engine. All but swing turn the playhead's sample position into beats.
  // Null when the engine holds no song render (see `invalidateRender`).
  let engineTiming: (SongTiming & { swing: number }) | null = null;
  const timingOf = (session: Session) => ({
    bpm: session.bpm,
    time_signature: session.time_signature,
    tempo_changes: session.tempo_changes,
    swing: session.swing ?? 0,
  });
  const positionIn = (samples: number, timing: SongTiming) =>
    beatAtSample(tempoMapOf(timing), samples, channels(), sampleRate());

  async function seek(beat: number, timing: SongTiming) {
    await numbered("transport_seek", { beat, ...engineTimingArgs(timing) });
  }

  /** Plays `session`. A re-render of the playing song sets `onlyIfPlaying`,
   *  so the engine does not start a song that stopped meanwhile. */
  async function doPlay(session: Session, onlyIfPlaying = false): Promise<boolean> {
    setError(null);
    if (
      state() !== "playing" &&
      session === lastRenderedSession &&
      metronomeEnabled() === lastRenderedMetro
    ) {
      const resumed = await numbered("transport_resume");
      // A Resume that did not lead to playing ends here. The engine may hold
      // no song, so the next Play renders. Whether to play again is the
      // owner's decision, made from what is wished then.
      if (resumed && state() !== "playing") lastRenderedSession = null;
      return resumed;
    }
    // `transport_play` is `async` in Tauri, so it would take its number when
    // the runtime first polls it, maybe after a Stop sent behind it. The
    // reserve is not `async`: it takes the number when its message arrives.
    // Nothing is sent between the reserve and the Play it belongs to.
    const metronome = metronomeEnabled();
    let serial: number;
    try {
      serial = await invoke<number>("transport_reserve");
    } catch (e) {
      setError(String(e));
      return false;
    }
    lastRenderedSession = session;
    lastRenderedMetro = metronome;
    engineTiming = timingOf(session);
    const queued = numbered("transport_play", { session, metronome, onlyIfPlaying, serial });
    // The engine turns the loop into samples with the tempo map it receives.
    // A render with another timing needs it again, before the render's start.
    const loop = loopFor(session);
    if (!sameLoop(loop, engineLoop())) await sendLoop(loop);
    return queued;
  }

  return {
    state,
    reports,
    known,
    unanswered,
    positionSamples,
    totalSamples,
    sampleRate,
    channels,
    positionBeats: (timing) => positionIn(positionSamples(), timing),
    totalBeats: (timing) => positionIn(totalSamples(), timing),
    error,
    ended,
    loopEnabled,
    loopRegion,
    loopFor,
    engineLoop,
    sendLoop,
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
    pause: async () => { await numbered("transport_pause"); },
    resume: () => numbered("transport_resume"),
    stop: async () => {
      if (!isTauri()) {
        setState("stopped");
        // Outside the desktop app this is the whole engine.
        setReports((count) => count + 1);
        setPositionSamples(0);
        setLevel({ l: 0, r: 0 });
        setError(null);
        return true;
      }
      return numbered("transport_stop");
    },
    retime: async (session) => {
      const from = engineTiming;
      if (state() !== "playing" || !from) return null;
      const beat = positionIn(positionSamples(), from);
      const target = keepBarAndBeat(beat, from.time_signature[0], session.time_signature[0]);
      // The engine keeps its sample position across a re-render, so the
      // caller seeks to `target` afterwards, if it still wants the song. The
      // re-render also sends the loop region at the new tempo.
      const ran = await doPlay(session, true);
      return ran && state() === "playing" ? target : null;
    },
    needsRetime: (session) => {
      const from = engineTiming;
      if (state() !== "playing" || !from) return false;
      const to = timingOf(session);
      return !sameTiming(to, from) || to.swing !== from.swing;
    },
    seek,
    setLoopRegion: (startBeat, endBeat) => {
      const a = Math.max(0, Math.min(startBeat, endBeat));
      const b = Math.max(startBeat, endBeat);
      batch(() => {
        setLoopStart(a);
        setLoopEnd(b);
        setLoopEnabled(b > a);
      });
    },
    toggleLoop: () => {
      if (!hasRegion()) return;
      setLoopEnabled((v) => !v);
    },
    clearLoop: () => {
      batch(() => {
        setLoopStart(0);
        setLoopEnd(0);
        setLoopEnabled(false);
      });
    },
    toggleMetronome: async (session) => {
      setMetronomeEnabled((v) => !v);
      if (state() === "playing") await doPlay(session, true);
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
