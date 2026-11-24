import { vi } from "vitest";
import { loopOffset } from "./fakeEngine";

type Handler = (event: { payload: unknown }) => unknown;
export type HeldCommand = "preview_prepare" | "transport_stop" | "transport_play" | "start_recording" | "listen";

/** A fake of the desktop backend for tests that mount the whole app.
 *
 *  Audio files are two seconds long. The transport reports the state each
 *  command leaves it in, as the engine does. Each transport command takes a
 *  number when it arrives and replies with it, and each state event carries
 *  the newest number that took effect. Any command it does not know fails, as
 *  it does outside the desktop app.
 *
 *  The real backend answers every command later. A test can hold a command
 *  with `hold`, and the command then takes effect and replies only when the
 *  test calls `release`. A held transport Stop or Play changes the transport
 *  state at release time, which is the worst order the engine could produce.
 *  The fake keeps every event listener, so listeners that pile up show. */
export function createFakeTauri() {
  const listeners = new Map<string, Set<Handler>>();
  const holding = new Set<HeldCommand>();
  const held = new Map<HeldCommand, Array<() => void>>();
  const failing = new Map<string, string>();
  const answers = new Map<string, unknown>();
  /** The loop region in interleaved samples, as the engine converts it. */
  let loop = { enabled: false, start: 0, end: 0 };

  const emit = (name: string, payload: unknown) => Promise.all([...listeners.get(name) ?? []].map((handler) => handler({ payload })));
  const listening = (name: string) => listeners.get(name)?.size ?? 0;
  let issued = 0;
  let ran = 0;
  let current: "playing" | "paused" | "stopped" = "stopped";
  /** Command `serial` takes effect and leaves the transport in `state`. */
  const transportState = (serial: number, state = current) => {
    current = state;
    ran = Math.max(ran, serial);
    void emit("transport://state", { state, position_samples: 0, total_samples: 44100 * 2 * 8, sample_rate: 44100, channels: 2, serial: ran, ended: false });
    return serial;
  };

  /** Runs `effect` now, or at release time while `command` is held. */
  function answer<T>(command: HeldCommand, effect: () => T): Promise<T> {
    if (!holding.has(command)) return Promise.resolve(effect());
    return new Promise<T>((resolve) => {
      const queue = held.get(command) ?? [];
      held.set(command, queue);
      queue.push(() => resolve(effect()));
    });
  }

  const invoke = vi.fn(async (command: string, _args?: unknown): Promise<unknown> => {
    const failure = failing.get(command);
    if (failure) throw new Error(failure);
    if (answers.has(command)) {
      const reply = answers.get(command);
      return typeof reply === "function" ? (reply as (args: unknown) => unknown)(_args) : reply;
    }
    switch (command) {
      case "read_audio_duration": return 2;
      case "analyze_beats": return { duration_seconds: 2, hits: [], tempo: null };
      case "read_audio_peaks": return { left: Array.from({ length: 64 }, (_, i) => Math.abs(Math.sin(i / 4))), right: null };
      case "vocal_view": return { duration: 2, hop: 0.5, sung: [null, 60, 60, null], target: [null, 60, 60, null],
        notes: [{ start: 0.5, end: 1.5, sung: 60, tuned: 60, target: 60, edited: false }], key: null };
      case "transport_reserve": return ++issued;
      case "transport_play": case "transport_resume": {
        const serial = command === "transport_play" ? (_args as { serial: number }).serial : ++issued;
        return answer("transport_play", () => transportState(serial, "playing"));
      }
      case "transport_pause": return transportState(++issued, current === "playing" ? "paused" : current);
      case "transport_stop": {
        const serial = ++issued;
        return answer("transport_stop", () => transportState(serial, "stopped"));
      }
      case "transport_seek": return transportState(++issued);
      case "transport_set_loop": {
        const { enabled, startBeat, endBeat, bpm } = _args as { enabled: boolean; startBeat: number; endBeat: number; bpm: number };
        loop = { enabled, start: loopOffset(startBeat, bpm), end: loopOffset(endBeat, bpm) };
        return;
      }
      case "preview_prepare": return answer("preview_prepare", () => undefined);
      case "start_recording": return answer("start_recording", () => ({ sample_rate: 44100, channels: 1 }));
      case "cancel_recording": return [];
      case "stop_recording": return { path: "/takes/take.wav", sample_rate: 44100, channels: 1, duration_secs: 1, start_beat: 0, latency_hint_ms: 0 };
    }
    if (command.startsWith("preview_")) return;
    throw new Error(`no backend for ${command}`);
  });

  const listen = vi.fn((name: string, handler: Handler) => answer("listen", () => {
    const set = listeners.get(name) ?? new Set<Handler>();
    listeners.set(name, set);
    set.add(handler);
    return () => { set.delete(handler); };
  }));

  /** The app window, for its title. */
  const appWindow = { setTitle: vi.fn<(title: string) => Promise<void>>(() => Promise.resolve()) };

  return {
    invoke, listen, emit, listening, appWindow,
    /** Holds every later `command` until `release`. */
    hold: (command: HeldCommand) => { holding.add(command); },
    /** Lets later `command`s through at once. Those already held keep waiting. */
    stopHolding: (command: HeldCommand) => { holding.delete(command); },
    /** How many `command`s wait for release. */
    waiting: (command: HeldCommand) => held.get(command)?.length ?? 0,
    /** Stops holding `command`, and lets every held one take effect and reply. */
    release(command: HeldCommand) {
      holding.delete(command);
      for (const resume of held.get(command)?.splice(0) ?? []) resume();
    },
    /** Makes `command` reply `value`, for a command the fake does not know.
     *  A function as `value` replies what it returns for the command's
     *  arguments. */
    respond: (command: string, value: unknown) => { answers.set(command, value); },
    /** The loop the engine was last told. */
    engineLoop: () => loop,
    /** Makes `command` fail with `message`. */
    fail: (command: string, message: string) => { failing.set(command, message); },
    calls: (command: string) => invoke.mock.calls.filter(([name]) => name === command),
    reset() {
      issued = 0;
      ran = 0;
      current = "stopped";
      loop = { enabled: false, start: 0, end: 0 };
      answers.clear();
      holding.clear();
      held.clear();
      failing.clear();
      invoke.mockClear();
      listen.mockClear();
    },
  };
}

/** Waits until every promise chain that needs no timer has finished. After a
 *  release, nothing that the released reply set off is still on its way,
 *  except work behind a timer. */
export const drain = () => new Promise((resolve) => setTimeout(resolve, 0));
