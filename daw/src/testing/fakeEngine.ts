import { vi } from "vitest";
import { mixViewOf, type MixView } from "../mixView";
import { sameTiming, tempoMapOf, type SongTiming } from "../tempoMap";
import type { Session, TempoChange } from "../types";

type Handler = (event: { payload: unknown }) => unknown;

/** The kinds of reply a test can hold and release. */
export const REPLY_KINDS = ["listen", "reserve", "play", "swap", "resume", "stop", "pause", "seek", "loop", "mix", "prepare"] as const;
export type ReplyKind = (typeof REPLY_KINDS)[number];

/** A command the engine has queued and not run yet. */
interface Queued { name: string; serial?: number; run: () => void }

/** A reply that waits for the test. `orphan` is set when the frontend that
 *  sent the command is gone: the command still acts, and nobody hears back.
 *  `refuse` undoes the command for a reply that becomes an error, and is
 *  false when the command can no longer be refused. */
interface Held { act: () => unknown; reply: (value: unknown) => void; fail: (error: Error) => void; refuse: () => boolean; orphan: boolean }

/** A song at `bpm` in 4/4 without tempo changes. */
const steady = (bpm: number): SongTiming => ({ bpm, time_signature: [4, 4] });

/** A position in interleaved samples, as `transport_seek` and
 *  `transport_set_loop` convert a beat: through the tempo map of the timing
 *  they receive. A number is a song at that tempo without tempo changes. */
export function loopOffset(beat: number, timing: SongTiming | number) {
  return tempoMapOf(typeof timing === "number" ? steady(timing) : timing).frameAt(beat, 44100) * 2;
}

/** The song timing a seek or loop command carries. */
function timingArgs(args: Record<string, unknown>): SongTiming {
  return {
    bpm: args.bpm as number,
    tempo_changes: (args.tempoChanges as TempoChange[] | undefined) ?? [],
    time_signature: (args.timeSignature as [number, number] | undefined) ?? [4, 4],
  };
}

/** Where the playhead goes after `beats` more beats, as the song player moves
 *  it: inside a loop it wraps from the loop end to the loop start, and a
 *  playhead at or past the loop end jumps to the loop start. */
function advanced(at: number, beats: number, loop: { start: number; end: number } | null) {
  if (!loop) return at + beats;
  let position = at >= loop.end ? loop.start : at;
  position += beats;
  while (position >= loop.end) position = loop.start + (position - loop.end);
  return position;
}

/** A fake of the audio engine behind the transport and the phrase player, for
 *  tests that drive the playback owner through the real `transport.ts` and
 *  `phrasePlayback.ts`.
 *
 *  It works as the Rust engine does. A transport command is acknowledged when
 *  it is queued, so its reply means "queued". The control thread runs queued
 *  commands later, one at a time and in order, and emits a state event when
 *  it runs one. A Play first renders on a worker: its render finishes when the
 *  test releases it, and only then is its start queued and its reply sent.
 *  The song can also end by itself, and its playhead moves. A test holds and
 *  lets through each of these separately: replies, runs of queued commands,
 *  and state events.
 *
 *  The engine sends one state event when its stream starts (`boot`), and none
 *  when a frontend subscribes. A subscription to the state events takes
 *  effect when the test releases its reply, and an event emitted before that
 *  never reaches it. A frontend that subscribes later knows nothing until it
 *  sends a command or another event arrives. `reload` replaces the
 *  frontend while the engine runs on, as a reload of the webview does.
 *
 *  Tauri runs a command that is not `async` when its message arrives, and
 *  spawns an `async` one on its runtime: the body, with the extraction of its
 *  arguments, starts when the runtime first polls the task, at a later step
 *  (`startAsync`). `transport_play` and `transport_swap` are `async`.
 *
 *  The song player has a channel of its own, which the audio callback drains
 *  within one block. A finished render hands its song and mix to the player
 *  through it, and a mix change goes through it too, so both act in the order
 *  they were sent, without waiting for the control thread.
 *
 *  Each transport command takes a number from one counter when the engine
 *  receives it, and its reply carries that number. A Play takes its number
 *  before it renders. The control thread remembers the newest number it ran
 *  and puts it in every state event, emits an event after every numbered
 *  command, drops a start that is older than the newest Stop or Pause it ran,
 *  and drops a re-render's start when the song is no longer playing. */
export function createFakeEngine() {
  const listeners = new Map<string, Set<Handler>>();
  const held = new Map<ReplyKind, Held[]>(REPLY_KINDS.map((kind) => [kind, []]));
  /** Events emitted and not delivered yet, with the listeners there were at
   *  the time. */
  const events: Array<{ name: string; payload: unknown; to: Handler[] }> = [];
  const queue: Queued[] = [];
  /** Starts that a press asked for and the engine has not run yet: a fresh
   *  Play that renders or waits in the queue, or a Resume. A re-render of the
   *  playing song is not one. */
  const freshStarts = new Set<object>();
  /** Bodies of `async` commands the runtime has not started. `orphan` is set
   *  when the page that sent one is gone. */
  const spawned: Array<{ start: () => void; orphan: boolean }> = [];
  /** When set, the runtime starts an `async` command's body at once, and a
   *  reserve replies at once, for tests about other orderings. */
  let prompt = false;
  /** While set, the page that sends is gone: its commands never arrive. */
  let pageGone = false;
  /** Runs `body` when the runtime starts the task, and replies with its result. */
  function spawn<T>(body: () => Promise<T>): Promise<T> {
    return new Promise<T>((resolve, reject) => {
      const task = { orphan: false, start: () => {
        body().then((value) => { if (!task.orphan) resolve(value); },
          // The task's own rejection reason, passed on unchanged; it is a string when the backend refuses a command.
          // eslint-disable-next-line @typescript-eslint/prefer-promise-reject-errors
          (error) => { if (!task.orphan) reject(error); });
      } };
      if (prompt) task.start();
      else spawned.push(task);
    });
  }
  const engine = {
    state: "stopped" as "stopped" | "playing" | "paused",
    loaded: false,
    /** The song player holds a song, from the last finished render. */
    hasSong: false,
    rendered: null as Session | null,
    mix: null as MixView | null,
    /** The newest number handed to a command. */
    issued: 0,
    /** The newest serial the control thread ran. */
    serial: 0,
    /** The newest serial of a Stop or a Pause it ran. A start older than that
     *  was overtaken. */
    silenced: 0,
    /** True when the song stopped at its end, until the next Stop or start. */
    ended: false,
    /** How many times a song started: by a queued start or a resume. */
    starts: 0,
    /** For the last start that ran, how many commands had been sent when its
     *  command was sent. */
    lastStartSentAt: -1,
    /** The playhead, in beats. */
    cursor: 0,
    /** The loop region in interleaved samples, as the last loop command that
     *  ran set it. */
    loop: { enabled: false, start: 0, end: 0 },
    /** The song timing the last loop command converted with. */
    loopTiming: null as SongTiming | null,
    /** Starts that ran while the loop was on and set for another timing than
     *  the song's. */
    staleLoopStarts: 0,
    /** The newest command index of a Stop or a Pause that ran. */
    silencedAt: -1,
    /** Starts the page asked for before a Stop or a Pause that already ran. */
    lateStarts: 0,
    /** The command index of each reserve, by its number. */
    reservedAt: new Map<number, number>(),
    /** For every start that ran, the command index of its command, or of its
     *  reserve. */
    startLog: [] as number[],
    /** The newest generation each preview client asked for. */
    desired: new Map<number, number>(),
    /** The generation of the graph that sounds, per preview client. */
    graphs: new Map<number, number>(),
    commands: [] as string[],
  };
  /** The loop region in beats of the song the engine holds. */
  const activeLoop = () => {
    if (!engine.loop.enabled || engine.loop.end <= engine.loop.start) return null;
    const map = tempoMapOf(engine.rendered ?? steady(120));
    return { start: map.beatAt(engine.loop.start / 2 / 44100), end: map.beatAt(engine.loop.end / 2 / 44100) };
  };
  /** Where the song sounds from when it starts at the cursor. */
  const heardAt = (beat: number) => advanced(beat, 0, activeLoop());

  const emitState = () => events.push({ name: "transport://state", to: [...listeners.get("transport://state") ?? []], payload: {
    state: engine.state,
    position_samples: tempoMapOf(engine.rendered ?? steady(120)).frameAt(engine.cursor, 44100) * 2,
    total_samples: 44100 * 2 * 600, sample_rate: 44100, channels: 2, rendering: false,
    serial: engine.serial, ended: engine.ended,
  } });

  function later<T>(kind: ReplyKind, act: () => T, refuse: () => boolean = () => true): Promise<T> {
    return new Promise<T>((resolve, reject) => held.get(kind)!.push({ act, reply: resolve as (value: unknown) => void, fail: reject, refuse, orphan: false }));
  }

  /** A refusal of a command that runs at once: it never reached the queue.
   *  Not possible once the control thread ran it. */
  const unqueue = (item: Queued) => () => {
    const index = queue.indexOf(item);
    if (index < 0) return false;
    queue.splice(index, 1);
    return true;
  };

  /** Queues a control command. A command with a serial always emits a state
   *  event when it runs. One without emits only when it changed the state. */
  function enqueue(name: string, serial: number | undefined, change: (silenced: number) => boolean, orderAt = -1): Queued {
    const item: Queued = { name, serial, run: () => {
      if (serial != null) engine.serial = Math.max(engine.serial, serial);
      if (serial != null && (name === "stop" || name === "pause")) engine.silenced = Math.max(engine.silenced, serial);
      if (name === "stop" || name === "pause") engine.silencedAt = Math.max(engine.silencedAt, orderAt);
      const changed = change(engine.silenced);
      if (changed || serial != null) emitState();
    } };
    queue.push(item);
    return item;
  }

  /** A start runs. `orderAt` is when the page fixed its place among the
   *  commands: its reserve, or the command itself. */
  function started(sentAt: number, orderAt = sentAt) {
    if (orderAt < engine.silencedAt) engine.lateStarts++;
    engine.startLog.push(orderAt);
    if (engine.loop.enabled && !(engine.loopTiming && engine.rendered && sameTiming(engine.loopTiming, engine.rendered))) engine.staleLoopStarts++;
    engine.state = "playing";
    engine.ended = false;
    engine.starts++;
    engine.lastStartSentAt = sentAt;
    engine.cursor = heardAt(engine.cursor);
  }

  /** A preview client asks for `generation`. An older graph of the client stops. */
  function requested(clientId: number, generation: number) {
    if (generation < (engine.desired.get(clientId) ?? 0)) return;
    engine.desired.set(clientId, generation);
    if (engine.graphs.has(clientId) && engine.graphs.get(clientId) !== generation) engine.graphs.delete(clientId);
  }

  const invoke = vi.fn(async (command: string, args?: Record<string, unknown>): Promise<unknown> => {
    if (pageGone) return new Promise(() => {});
    engine.commands.push(command);
    const sentAt = engine.commands.length - 1;
    const client = args?.clientId as number;
    const generation = args?.generation as number;
    // A command that runs at once takes its number when it arrives.
    const numbered = ["transport_resume", "transport_pause", "transport_stop", "transport_seek"].includes(command);
    const serial = numbered ? ++engine.issued : undefined;
    switch (command) {
      case "transport_reserve": {
        const reserved = ++engine.issued;
        engine.reservedAt.set(reserved, sentAt);
        return prompt ? reserved : later("reserve", () => reserved);
      }
      case "transport_play": {
        const onlyIfPlaying = args?.onlyIfPlaying === true;
        const start = {};
        if (!onlyIfPlaying) freshStarts.add(start);
        // The body takes its number when the runtime starts it, unless the
        // page reserved one.
        return spawn(() => {
          const given = args?.serial as number | undefined;
          if (given != null && (given < 1 || given > engine.issued)) return Promise.reject(new Error("transport_play needs a number from transport_reserve"));
          const serial = given ?? ++engine.issued;
          const orderAt = given != null ? engine.reservedAt.get(given) ?? sentAt : sentAt;
          return later("play", () => {
          const session = args!.session as Session;
          // The finished render hands the song and its mix to the song player
          // at once, then queues its start for the control thread.
          engine.hasSong = true;
          engine.rendered = session;
          engine.mix = mixViewOf(session);
          enqueue("play", serial, (silenced) => {
            freshStarts.delete(start);
            if (serial != null && serial < silenced) return false;
            if (onlyIfPlaying && engine.state !== "playing") return false;
            engine.loaded = true;
            started(sentAt, orderAt);
            return true;
          }, orderAt);
          return serial;
          }, () => { freshStarts.delete(start); return true; });
        });
      }
      case "transport_swap": return spawn(() => later("swap", () => {
        const session = args!.session as Session;
        engine.hasSong = true;
        engine.rendered = session;
        engine.mix = mixViewOf(session);
      }));
      case "transport_resume": {
        const start = {};
        freshStarts.add(start);
        const item = enqueue("resume", serial, (silenced) => {
          freshStarts.delete(start);
          if (serial != null && serial < silenced) return false;
          if (!engine.loaded || engine.state === "playing") return false;
          started(sentAt);
          return true;
        }, sentAt);
        return later("resume", () => serial, () => { freshStarts.delete(start); return unqueue(item)(); });
      }
      case "transport_pause":
        // A Pause leaves the mark of a natural end alone, as the engine does.
      {
        const item = enqueue("pause", serial, () => {
          if (engine.state !== "playing") return false;
          engine.state = "paused";
          return true;
        }, sentAt);
        return later("pause", () => serial, unqueue(item));
      }
      case "transport_stop": {
        const item = enqueue("stop", serial, () => { engine.state = "stopped"; engine.ended = false; engine.cursor = 0; return true; }, sentAt);
        return later("stop", () => serial, unqueue(item));
      }
      case "transport_seek": {
        const beat = Math.max(0, args!.beat as number);
        const item = enqueue("seek", serial, () => { engine.cursor = engine.state === "playing" ? heardAt(beat) : beat; return true; });
        return later("seek", () => serial, unqueue(item));
      }
      case "transport_set_loop": {
        const timing = timingArgs(args!);
        const loop = { enabled: args!.enabled as boolean, start: loopOffset(args!.startBeat as number, timing), end: loopOffset(args!.endBeat as number, timing) };
        const item = enqueue("loop", undefined, () => { engine.loop = loop; engine.loopTiming = timing; return false; });
        return later("loop", () => undefined, unqueue(item));
      }
      case "transport_set_mix":
        // The song player applies a mix within one audio block.
        if (engine.hasSong) engine.mix = args!.mix as MixView;
        return later("mix", () => undefined);
      case "preview_prepare_requested": requested(client, generation); return;
      case "preview_prepare":
        requested(client, generation);
        return later("prepare", () => {
          if (engine.desired.get(client) === generation) engine.graphs.set(client, generation);
        });
      case "preview_stop_all":
        if (engine.graphs.get(client) === generation) engine.graphs.delete(client);
        return;
      case "preview_dispose": engine.graphs.delete(client); return;
      case "preview_set_sounding": case "preview_set_bend": return;
    }
    throw new Error(`no backend for ${command}`);
  });

  // A subscription gets the events emitted after it, and no snapshot.
  const listen = vi.fn(async (name: string, handler: Handler) => {
    const set = listeners.get(name) ?? new Set<Handler>();
    listeners.set(name, set);
    const subscribe = () => {
      set.add(handler);
      return () => { set.delete(handler); };
    };
    return name === "transport://state" ? later("listen", subscribe) : subscribe();
  });

  return {
    engine, invoke, listen,
    /** True when the phrase player's graph sounds. */
    phraseSounds: () => engine.graphs.size > 0,
    songSounds: () => engine.state === "playing",
    /** True when a start that a press asked for has not run yet. */
    freshStartPending: () => freshStarts.size > 0,
    /** True when the engine may start the song: a start is rendering or queued. */
    startPending: () => spawned.length > 0 || held.get("play")!.length > 0 || queue.some(({ name }) => name === "play" || name === "resume"),
    /** The runtime starts the oldest `async` command it has not started.
     *  False when none waits. */
    startAsync() {
      const next = spawned.shift();
      next?.start();
      return next != null;
    },
    spawnedWaiting: () => spawned.length,
    /** See `pageGone`. */
    pageGoes(gone: boolean) { pageGone = gone; },
    /** See `prompt`. */
    startPromptly(on: boolean) { prompt = on; },
    /** True when a loop region keeps the song from reaching its end. */
    looping: () => activeLoop() != null,
    /** Where a song that starts at `beat` sounds from. */
    heardAt,
    waiting: (kind: ReplyKind) => held.get(kind)!.length,
    waitingEvents: () => events.length,
    queued: () => queue.length,
    /** Lets the oldest held reply of `kind` act and reply. False when none waits. */
    release(kind: ReplyKind, newest = false) {
      const list = held.get(kind)!;
      const next = newest ? list.pop() : list.shift();
      if (!next) return false;
      const value = next.act();
      if (!next.orphan) next.reply(value);
      return true;
    },
    /** The oldest held reply of `kind` becomes an error: a render error for a
     *  Play, a refusal for the others. False when none waits, or when the
     *  command already ran and can no longer be refused. */
    fail(kind: ReplyKind) {
      const list = held.get(kind)!;
      const next = list[0];
      if (!next || !next.refuse()) return false;
      list.shift();
      if (!next.orphan) next.fail(new Error(kind === "play" ? "render: a sound did not compile" : `${kind}: refused`));
      return true;
    },
    /** The control thread runs the oldest queued command. False when none waits. */
    execute() {
      const next = queue.shift();
      next?.run();
      return next != null;
    },
    /** The song reaches its end by itself. False when it was not playing, or
     *  when a loop region keeps it from its end. */
    songEnds() {
      if (engine.state !== "playing" || activeLoop()) return false;
      engine.state = "stopped";
      engine.ended = true;
      engine.cursor = 0;
      emitState();
      return true;
    },
    /** The playhead of the playing song moves on one beat. */
    advance() {
      if (engine.state !== "playing") return false;
      engine.cursor = advanced(engine.cursor, 1, activeLoop());
      return true;
    },
    /** The engine's stream starts and emits its state once. */
    boot() { emitState(); },
    /** The frontend is replaced, as a reload of the webview does. The engine
     *  goes on with what it received, and the old frontend hears nothing more. */
    reload() {
      for (const list of held.values()) for (const entry of list) entry.orphan = true;
      for (const task of spawned) task.orphan = true;
    },
    /** Delivers the oldest state event. False when none waits. */
    deliverEvent() {
      const next = events.shift();
      if (!next) return false;
      // Those listening when it was emitted, and still listening: a page that
      // is gone hears nothing.
      const now = listeners.get(next.name);
      for (const handler of next.to) if (now?.has(handler)) handler({ payload: next.payload });
      return true;
    },
    /** True while a reply, a queued command or an event waits. */
    busy: () => spawned.length > 0 || events.length > 0 || queue.length > 0 || REPLY_KINDS.some((kind) => held.get(kind)!.length > 0),
    /** Forgets everything held, and starts from a silent engine. */
    reset() {
      for (const list of held.values()) list.length = 0;
      events.length = 0;
      queue.length = 0;
      spawned.length = 0;
      pageGone = false;
      freshStarts.clear();
      Object.assign(engine, {
        state: "stopped", loaded: false, hasSong: false, rendered: null, mix: null, issued: 0, serial: 0, silenced: 0, ended: false,
        starts: 0, lastStartSentAt: -1, cursor: 0, loop: { enabled: false, start: 0, end: 0 }, loopTiming: null, staleLoopStarts: 0,
        silencedAt: -1, lateStarts: 0, startLog: [], commands: [],
      });
      engine.desired.clear();
      engine.reservedAt.clear();
      engine.graphs.clear();
    },
  };
}

export type FakeEngine = ReturnType<typeof createFakeEngine>;
