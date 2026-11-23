import { createMemo, createRoot, createSignal, onCleanup } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PlacementSource } from "./canvasPlacements";
import { mixViewOf } from "./mixView";
import type { OccurrencePreview } from "./occurrencePreview";
import { createPlayback } from "./playback";
import { createPhrasePlayback } from "./phrasePlayback";
import { createTrackPreview } from "./preview";
import { migrateSessionToProject, projectSongSession } from "./projectDocument";
import { createTransport } from "./transport";
import { loopOffset } from "./testing/fakeEngine";
import type { ProjectDocument, Session, TempoChange } from "./types";

// The playback owner runs through the real transport and phrase player
// against a fake engine. Every reply and every state event waits until the
// test lets it through. See `testing/fakeEngine.ts`.
const fake = await vi.hoisted(async () => (await import("./testing/fakeEngine")).createFakeEngine());
vi.mock("@tauri-apps/api/core", () => ({ invoke: fake.invoke, isTauri: () => true }));
vi.mock("@tauri-apps/api/event", () => ({ listen: fake.listen }));

const PHRASE = 7;
/** A macrotask that runs after every pending promise. Node's, which the fake
 *  timers leave alone. */
const nextTask = () => new Promise<void>((resolve) => (globalThis as unknown as { setImmediate: (run: () => void) => void }).setImmediate(resolve));
const environment = (globalThis as unknown as { process?: { env: Record<string, string | undefined> } }).process?.env ?? {};

function projectFixture(): ProjectDocument {
  const notes = [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }];
  return migrateSessionToProject({
    bpm: 120, time_signature: [4, 4], instruments: [],
    patterns: [{ id: PHRASE, name: "Hook", length_beats: 4096, notes, canvas_position: { x: 0, y: 0 } }],
    tracks: [{ id: 1, name: "Keys", instrument: "sine(@pitch)", volume: 1, clips: [{ id: 1, start_bars: 0, length_bars: 1024, notes, pattern_id: PHRASE }] }],
  } as unknown as Session);
}

/** A clip of track 1 heard by itself, as a song card's play button plays it. */
function regionOf(clipId: number, phraseId: number | null): { source: PlacementSource; build: () => OccurrencePreview } {
  const notes = [{ pitch: 62, start_beats: 0, length_beats: 1, velocity: 100 }];
  return {
    source: { kind: "song", songId: 1, trackId: 1, clipId },
    build: () => ({
      session: { bpm: 120, time_signature: [4, 4], tracks: [{ id: 1, name: "Keys", instrument: "sine(@pitch)", clips: [{ id: 1, start_bars: 0, length_bars: 1024, notes }] }] } as unknown as Session,
      trackId: 1, phraseId, lengthBeats: 4096, name: `Clip ${clipId}`,
    }),
  };
}

/** The owner with the real transport and phrase player, and the take flow of
 *  `App.tsx`: Record prepares a take, the end of the count-in starts it, and
 *  a cancel or a Stop ends it. */
/** The owner, once its subscription to the state events took effect, unless
 *  `subscribed` is false. With `boot`, the engine's stream starts after that
 *  and emits its state once. */
async function harness({ boot = true, subscribed = true } = {}) {
  const h = createHarness();
  await settle();
  if (subscribed) {
    fake.release("listen");
    await settle();
    // The page's first Stop, and the loop the page shows.
    for (let round = 0; round < 3; round++) {
      while (fake.release("stop") || fake.release("loop") || fake.execute() || fake.deliverEvent());
      await settle();
    }
  }
  if (boot) fake.boot();
  while (fake.deliverEvent());
  return h;
}

type Harness = Awaited<ReturnType<typeof harness>>;

/** The webview reloads: the old frontend is gone with its timers, and a new
 *  one subscribes while the engine runs on. No startup event comes. */
async function reload(h: Harness, { subscribed = true } = {}) {
  fake.reload();
  vi.clearAllTimers();
  h.dispose();
  // What the old page still had on its way dies with it.
  fake.pageGoes(true);
  for (let round = 0; round < 3; round++) await nextTask();
  fake.pageGoes(false);
  vi.clearAllTimers();
  return harness({ boot: false, subscribed });
}

function createHarness() {
  return createRoot((dispose) => {
    const [project, setProject] = createSignal(projectFixture());
    const songId = project().songs[0]!.id;
    // As in App, the session is a memo, so an unchanged song keeps its object
    // and a Play after Stop resumes it.
    const session = createMemo(() => projectSongSession(project(), songId) ?? null);
    const transport = createTransport();
    const phrasePlayback = createPhrasePlayback(createTrackPreview());
    onCleanup(() => phrasePlayback.dispose());
    const [countingIn, setCountingIn] = createSignal(false);
    const [capturing, setCapturing] = createSignal(false);
    const takes = { cancelled: 0, kept: 0 };
    const playback = createPlayback({
      project, activeSongId: () => songId, session, transport, phrasePlayback,
      enterSong: async () => true, changingSong: () => false,
      stopPreviews: () => {}, previewing: () => false,
      recording: () => countingIn() || capturing(), capturing,
      endTake: () => { setCapturing(false); takes.kept++; },
      tell: () => {},
    });
    let waitingTake: ReturnType<typeof playback.prepareTake> | null = null;
    const app = {
      record() {
        if (capturing() || countingIn()) return;
        playback.chooseTarget({ kind: "song", id: songId });
        setCountingIn(true);
        waitingTake = playback.prepareTake(() => { setCountingIn(false); takes.cancelled++; waitingTake = null; });
      },
      /** Returns the take's start, which resolves when the take knows. */
      countInEnds() {
        const take = waitingTake;
        if (!take || !countingIn()) return Promise.resolve(false);
        setCountingIn(false);
        waitingTake = null;
        return take.start(session()!).then((started) => { if (started) setCapturing(true); return started; });
      },
      setVolume(volume: number) {
        setProject((current) => ({ ...current, songs: current.songs.map((song) => ({ ...song,
          tracks: song.tracks.map((track) => ({ ...track, volume })) })) }) as ProjectDocument);
      },
      /** A tempo change, and the re-render that App asks for once it settles. */
      setTempo(bpm: number) {
        setProject((current) => ({ ...current, songs: current.songs.map((song) => ({ ...song, bpm })) }) as ProjectDocument);
        void playback.retimeSong(session()!);
      },
      /** A tempo-change edit, and the re-render that App asks for once it settles. */
      setTempoChanges(tempoChanges: TempoChange[]) {
        setProject((current) => ({ ...current, songs: current.songs.map((song) => ({ ...song, tempo_changes: tempoChanges })) }) as ProjectDocument);
        void playback.retimeSong(session()!);
      },
      /** A note edit, and the swap that App asks for while the song plays. */
      editNotes() {
        app.editContent();
        playback.swapSong();
      },
      editContent() {
        setProject((current) => ({ ...current, songs: current.songs.map((song) => ({ ...song, tracks: song.tracks.map((track) => ({ ...track,
          clips: track.clips.map((clip) => ({ ...clip, notes: [...clip.notes, { pitch: 64 + clip.notes.length, start_beats: 1, length_beats: 1, velocity: 90 }] })) })) })) }) as ProjectDocument);
      },
    };
    return { playback, transport, phrasePlayback, session, project, countingIn, capturing, takes, app, dispose, song: { kind: "song" as const, id: songId } };
  });
}

/** Lets the timers of the phrase player run, and every promise settle. */
async function settle() {
  for (let round = 0; round < 3; round++) {
    vi.advanceTimersByTime(60);
    await nextTask();
  }
}

/** Lets everything through, oldest first, until nothing waits and the owner
 *  sends nothing more. */
async function drainAll(each: () => void = () => {}) {
  for (let guard = 0; guard < 200; guard++) {
    await settle();
    if (!fake.busy()) return;
    while (fake.execute()) each();
    while (fake.deliverEvent()) each();
    for (const kind of ["listen", "reserve", "stop", "pause", "resume", "seek", "loop", "mix", "play", "swap", "prepare"] as const) while (fake.release(kind)) each();
    while (fake.startAsync()) each();
  }
  throw new Error(`The owner kept sending commands after everything was let through: ${fake.engine.commands.slice(-12).join(", ")}.`);
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "setInterval", "clearInterval"] });
  fake.reset();
  // Tests about other orderings let Tauri's runtime start every `async`
  // command at once. The generator and the seventh round do not.
  fake.startPromptly(true);
  fake.invoke.mockClear();
});
afterEach(async () => {
  await drainAll();
  vi.useRealTimers();
});

/** Plays the song until the engine runs it and the frontend has heard so. */
async function playingSong(h: Harness) {
  void h.playback.play(h.song);
  await drainAll();
  expect(fake.songSounds()).toBe(true);
  expect(h.transport.state()).toBe("playing");
}

describe("orderings the reviewer found in the eighth round", () => {
  it("does not start the song again by itself when a Stop came while its Resume was on the way", async () => {
    const h = await harness();
    await playingSong(h);
    void h.playback.stop();
    await drainAll();
    // The song is cached, so Play resumes it.
    void h.playback.play(h.song);
    await settle();
    expect(fake.waiting("resume")).toBe(1);
    void h.playback.stop();
    await settle();
    const stoppedAt = fake.engine.commands.length;
    // The Resume runs and plays, the Stop stops it, and both reply.
    for (let round = 0; round < 3; round++) {
      while (fake.execute() || fake.deliverEvent() || fake.release("resume") || fake.release("stop"));
      await settle();
    }
    await drainAll();
    expect(fake.engine.commands.slice(stoppedAt).filter((name) => name === "transport_reserve" || name === "transport_play")).toEqual([]);
    expect(fake.songSounds()).toBe(false);
    expect(h.playback.isPlaying()).toBe(false);
    h.dispose();
  });

  it("finishes a Stop that overtook a Play whose render failed, and plays again after", async () => {
    const h = await harness();
    void h.playback.play(h.song);
    await settle();
    expect(fake.waiting("play")).toBe(1);
    let stopped = false;
    void h.playback.stop().then(() => { stopped = true; });
    await settle();
    // The Stop runs, its event arrives and it replies, while the Play owes its reply.
    for (let round = 0; round < 3; round++) {
      while (fake.execute() || fake.deliverEvent() || fake.release("stop") || fake.release("loop"));
      await settle();
    }
    expect(fake.fail("play")).toBe(true);
    await drainAll();
    expect(stopped).toBe(true);
    void h.playback.play(h.song);
    await drainAll();
    expect(fake.songSounds()).toBe(true);
    expect(h.transport.state()).toBe("playing");
    h.dispose();
  });
});

describe("orderings the reviewer found in the seventh round", () => {
  it("keeps the song silent when Stop comes before Tauri's runtime starts the Play", async () => {
    fake.startPromptly(false);
    const h = await harness();
    void h.playback.play(h.song);
    await settle();
    // Every reply that runs at once comes back. The Play's body has not started.
    for (let round = 0; round < 3; round++) {
      while (fake.release("reserve") || fake.release("loop") || fake.execute() || fake.deliverEvent());
      await settle();
    }
    void h.playback.stop();
    await settle();
    while (fake.release("stop") || fake.execute() || fake.deliverEvent());
    await settle();
    expect(fake.spawnedWaiting()).toBe(1);
    await drainAll();
    expect(fake.songSounds()).toBe(false);
    expect(h.transport.state()).toBe("stopped");
    h.dispose();
  });
});

describe("a song with tempo changes", () => {
  it("loops over the samples its tempo map gives, and again after the changes move while it plays", async () => {
    const h = await harness();
    h.app.setTempoChanges([{ bar: 2, bpm: 60 }]);
    h.transport.setLoopRegion(4, 12);
    void h.playback.play(h.song);
    await drainAll();
    expect(fake.songSounds()).toBe(true);
    expect(fake.engine.loop).toEqual({ enabled: true, start: loopOffset(4, h.session()!), end: loopOffset(12, h.session()!) });
    // The end lies after the change, so a loop at one tempo would end elsewhere.
    expect(fake.engine.loop.end).not.toBe(loopOffset(12, h.session()!.bpm));

    h.app.setTempoChanges([{ bar: 1, bpm: 90 }]);
    await drainAll();
    expect(fake.songSounds()).toBe(true);
    expect(fake.engine.loop).toEqual({ enabled: true, start: loopOffset(4, h.session()!), end: loopOffset(12, h.session()!) });
    expect(fake.engine.staleLoopStarts).toBe(0);
    h.dispose();
  });

  it("reads the playhead through its tempo map", async () => {
    const h = await harness();
    h.app.setTempoChanges([{ bar: 2, bpm: 60 }]);
    void h.playback.playFromRuler(h.song, 12);
    await drainAll();
    expect(fake.songSounds()).toBe(true);
    expect(h.transport.positionBeats(h.session()!)).toBeCloseTo(12, 6);
    h.dispose();
  });
});

describe("an edit while the song plays", () => {
  it("reaches the playing song without a loop", async () => {
    const h = await harness();
    void h.playback.play(h.song);
    await drainAll();
    expect(fake.songSounds()).toBe(true);
    const swaps = fake.engine.commands.filter((command) => command === "transport_swap").length;
    h.app.editNotes();
    await drainAll();
    expect(fake.engine.commands.filter((command) => command === "transport_swap").length).toBe(swaps + 1);
    expect(fake.songSounds()).toBe(true);
    h.dispose();
  });
});

describe("orderings the reviewer found in the sixth round", () => {
  it("plays from the beat of a ruler click that came before the page's subscription took effect", async () => {
    const h = await harness({ subscribed: false });
    void h.playback.playFromRuler(h.song, 4);
    await settle();
    // Everything that can happen before the subscription takes effect does.
    for (let round = 0; round < 3; round++) {
      while (["stop", "seek", "loop", "play", "resume"].some((kind) => fake.release(kind as never)) || fake.execute() || fake.deliverEvent());
      await settle();
    }
    fake.release("listen");
    await drainAll();
    expect(fake.songSounds()).toBe(true);
    expect(fake.engine.cursor).toBe(4);
    h.dispose();
  });

  it("loops over a loop restored before the page's subscription took effect", async () => {
    const h = await harness({ subscribed: false });
    h.transport.setLoopRegion(4, 8);
    void h.playback.play(h.song);
    await settle();
    for (let round = 0; round < 3; round++) {
      while (["stop", "seek", "loop", "play", "resume"].some((kind) => fake.release(kind as never)) || fake.execute() || fake.deliverEvent());
      await settle();
    }
    fake.release("listen");
    await drainAll();
    expect(fake.songSounds()).toBe(true);
    expect(fake.engine.loop).toEqual({ enabled: true, start: loopOffset(4, 120), end: loopOffset(8, 120) });
    h.dispose();
  });
});

describe("orderings the reviewer found in the fifth round", () => {
  it("stops the first Play of a session when the engine's startup event was missed", async () => {
    const h = await harness({ boot: false });
    void h.playback.play(h.song);
    await settle();
    expect(fake.waiting("play")).toBe(1);
    void h.playback.stop();
    await settle();
    // The Stop runs first, and then the render finishes and queues its start.
    await drainAll();
    expect(fake.songSounds()).toBe(false);
    expect(h.transport.state()).toBe("stopped");
    h.dispose();
  });

  it("stops a render that the frontend before a reload left pending, when the new one presses Stop", async () => {
    let h = await harness();
    void h.playback.play(h.song);
    await settle();
    expect(fake.waiting("play")).toBe(1);
    // A marker click seeks past the owner, and the engine runs it while the
    // song renders.
    void h.transport.seek(4, h.session()!);
    await settle();
    while (fake.execute());
    h = await reload(h);
    while (fake.deliverEvent());
    await settle();
    void h.playback.stop();
    await settle();
    await drainAll();
    expect(fake.songSounds()).toBe(false);
    expect(h.transport.state()).toBe("stopped");
    h.dispose();
  });

  it("stops the song after a reload, because no press on the new page asked for it", async () => {
    let h = await harness();
    await playingSong(h);
    h = await reload(h);
    expect(h.playback.isPlaying()).toBe(false);
    await drainAll();
    expect(h.transport.state()).toBe(fake.engine.state);
    expect(fake.songSounds()).toBe(false);
    h.dispose();
  });

  it("says when the engine does not answer, keeps the wish, and follows the engine's next event", async () => {
    const h = await harness();
    void h.playback.play(h.song);
    await settle();
    while (fake.release("play") || fake.release("loop"));
    await settle();
    // The control thread does not run the start for longer than the transport waits.
    const sent = fake.engine.commands.length;
    vi.advanceTimersByTime(6000);
    await settle();
    expect(h.transport.error()).toBe("The audio engine did not answer within 5 seconds.");
    expect(h.playback.isPlaying()).toBe(true);
    expect(fake.engine.commands.slice(sent).filter((name) => name.startsWith("transport_"))).toEqual([]);
    await drainAll();
    expect(fake.songSounds()).toBe(true);
    expect(h.transport.state()).toBe("playing");
    expect(h.playback.isPlaying()).toBe(true);
    h.dispose();
  });
});

describe("orderings the reviewer found in the fourth round", () => {
  it("sends Stop at once while a tempo change renders the song again", async () => {
    const h = await harness();
    await playingSong(h);
    h.app.setTempo(140);
    // The new tempo is part of the mix, which the owner sends first. Then it
    // renders the song again, and that render is held.
    for (let guard = 0; guard < 10 && fake.waiting("play") === 0; guard++) {
      while (fake.release("mix") || fake.execute() || fake.deliverEvent());
      await settle();
    }
    expect(fake.waiting("play")).toBe(1);
    const stopsBefore = fake.engine.commands.filter((name) => name === "transport_stop").length;
    void h.playback.stop();
    await settle();
    // Nothing was released, and the engine already has the Stop.
    expect(fake.engine.commands.filter((name) => name === "transport_stop").length).toBe(stopsBefore + 1);
    await drainAll();
    expect(fake.songSounds()).toBe(false);
    expect(h.playback.isPlaying()).toBe(false);
    h.dispose();
  });

  it("ends the song that ends by itself while a fader move is in flight, and does not start it again", async () => {
    const h = await harness();
    await playingSong(h);
    h.app.setVolume(0.5);
    await settle();
    expect(fake.waiting("mix")).toBe(1);
    while (fake.execute());
    fake.songEnds();
    while (fake.deliverEvent());
    await settle();
    const starts = fake.engine.starts;
    await drainAll();
    expect(fake.engine.starts).toBe(starts);
    expect(fake.songSounds()).toBe(false);
    expect(h.playback.isPlaying()).toBe(false);
    h.dispose();
  });

  it("follows the engine when Play, Stop and Resume reply before the control thread runs them", async () => {
    const h = await harness();
    void h.playback.play(h.song);
    await settle();
    fake.release("play");
    await settle();
    while (fake.release("loop"));
    void h.playback.stop();
    await settle();
    while (fake.release("stop"));
    void h.playback.play(h.song);
    await settle();
    for (const kind of ["play", "resume", "stop", "seek", "loop"] as const) while (fake.release(kind));
    await settle();
    // The control thread runs them now, and only then are their events delivered.
    while (fake.execute());
    while (fake.deliverEvent());
    await drainAll();
    expect(h.transport.state()).toBe(fake.engine.state);
    expect(fake.songSounds()).toBe(true);
    expect(h.playback.isPlaying()).toBe(true);
    // A Stop press then reaches the engine and stops the song.
    void h.playback.stop();
    await drainAll();
    expect(fake.songSounds()).toBe(false);
    expect(h.transport.state()).toBe("stopped");
    h.dispose();
  });
});

describe("orderings the reviewer found", () => {
  it("does not let a take record when Stop came while its song's Play rendered", async () => {
    const h = await harness();
    h.app.record();
    const started = h.app.countInEnds();
    await settle();
    expect(fake.waiting("play")).toBe(1);
    void h.playback.stop();
    await settle();
    fake.release("play");
    await settle();
    await drainAll();
    expect(await started).toBe(false);
    expect(h.capturing()).toBe(false);
    expect(h.takes.cancelled).toBe(1);
    expect(fake.songSounds()).toBe(false);
    h.dispose();
  });

  it("keeps the newer song when an older Play replies after Stop and a new Play", async () => {
    const h = await harness();
    void h.playback.play(h.song);
    await settle();
    void h.playback.stop();
    h.app.editNotes();
    void h.playback.play(h.song);
    await settle();
    for (let guard = 0; guard < 50 && fake.busy(); guard++) {
      while (fake.release("stop") || fake.release("seek") || fake.release("loop") || fake.release("mix") || fake.release("resume"));
      fake.release("play", true);
      while (fake.execute());
      while (fake.deliverEvent());
      await settle();
    }
    await drainAll();
    expect(fake.songSounds()).toBe(true);
    // The engine renders the session as it was at the second Play, with the edit.
    expect(JSON.stringify(fake.engine.rendered)).toBe(JSON.stringify(h.session()));
    h.dispose();
  });

  it("sends a fader move made during the render, when the Play replies before the playing event", async () => {
    const h = await harness();
    void h.playback.play(h.song);
    await settle();
    h.app.setVolume(0);
    await settle();
    // The Play and its loop setting reply before the engine runs the start and
    // emits its playing event.
    fake.release("play");
    await settle();
    while (fake.release("loop"));
    await settle();
    while (fake.execute());
    expect(fake.waitingEvents()).toBeGreaterThan(0);
    while (fake.deliverEvent());
    await drainAll();
    expect(fake.songSounds()).toBe(true);
    expect(fake.engine.mix).toEqual(mixViewOf(h.session()!));
    expect(fake.engine.commands).toContain("transport_set_mix");
    h.dispose();
  });

  it("names the clip on the chip while an unlinked clip plays, and the target again when it ends", async () => {
    const h = await harness();
    const region = regionOf(2, null);
    void h.playback.playRegion(region.source, region.build);
    await drainAll();
    expect(h.playback.chip()).toEqual({ kind: "clip", name: "Clip 2" });
    void h.playback.togglePlay();
    await drainAll();
    expect(h.playback.chip()).toEqual({ kind: "song", name: "Song 1" });
    h.dispose();
  });
});

/** A small random number generator, so a failing sequence can be run again
 *  from its seed. */
function random(seed: number) {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

type Want = "nothing" | "song" | "phrase" | { region: number };
const PRESSES = ["play", "stop", "space", "pause", "ruler", "chooseSong", "choosePhrase", "region2", "region3", "record", "countInEnds", "tempo", "fader", "edit", "loop", "restoreLoop", "metronome"] as const;
const RELEASES = ["listen", "reserve", "play", "swap", "resume", "stop", "pause", "seek", "loop", "mix", "prepare", "event"] as const;
/** What happens outside the frontend: the control thread runs a queued
 *  command, Tauri's runtime starts the body of an `async` command, the song
 *  reaches its end, its playhead moves on, or the webview reloads. */
const ENGINE = ["run", "runtime", "songEnds", "advance", "reload"] as const;
/** Replies that can become an error: a render error for a Play, a refusal
 *  for the others. */
const FAILURES = ["play", "reserve", "resume", "stop", "pause", "seek", "loop"] as const;
type Step = (typeof PRESSES)[number] | `release ${(typeof RELEASES)[number]}` | `fail ${(typeof FAILURES)[number]}` | (typeof ENGINE)[number];

/** Runs one sequence of presses and releases, and returns the broken rules. */
async function runSequence(seed: number): Promise<{ steps: string[]; broken: string[] }> {
  vi.clearAllTimers();
  fake.reset();
  fake.startPromptly(false);
  const next = random(seed);
  // Half the sequences miss the engine's startup event.
  // The subscription to the state events takes effect only when a step
  // releases it, so presses can come before it.
  const boot = next() < 0.5;
  let h = await harness({ boot, subscribed: false });
  const regions = { 2: regionOf(2, null), 3: regionOf(3, PHRASE) };
  const steps: string[] = [boot ? "startup event" : "no startup event"];
  const broken = new Set<string>();
  // What the last press asked for, by the rules of the owner.
  let want = "nothing" as Want;
  // The step of the press that last changed `want`, and how many commands
  // the engine had received by then. A start counts for that press only when
  // its command was sent after it.
  let wantStep = -1;
  let wantSentAt = 0;
  let endedSincePress = false;
  // A press that keeps the song wished still reaches the engine, as a Resume.
  // Until it does, the press is newer than any end the engine reports.
  let continuedAt: number | null = null;
  // What each press asked for, from the command index it was made at. A start
  // is judged by the press before its command: a press that asked for no song
  // cannot cause one, directly or through anything the transport sent on the
  // way.
  const wantLog: Array<{ at: number; song: boolean }> = [{ at: 0, song: false }];
  let judgedStarts = 0;
  const judgeStarts = () => {
    for (; judgedStarts < fake.engine.startLog.length; judgedStarts++) {
      const orderAt = fake.engine.startLog[judgedStarts]!;
      const press = [...wantLog].reverse().find(({ at }) => at <= orderAt)!;
      // An engine that refused the Stop or the Pause of a press lets a start
      // through that the frontend cannot stop.
      if (!press.song && !failedSincePress) broken.add("a start played although the last press before it asked for no song");
    }
  };
  // A reply became an error after the last press. The owner's answer to an
  // error decides what plays then, so the checks of what the press asked for
  // do not apply.
  let failedSincePress = false;
  // The promises of the presses. Once everything is let through, none waits.
  // A reload drops the old page's presses with the page.
  const pending = {
    open: new Set<Promise<unknown>>(),
    track(promise: Promise<unknown>) {
      pending.open.add(promise);
      void promise.finally(() => { pending.open.delete(promise); });
    },
  };
  const ask = (next: Want, index: number) => {
    failedSincePress = false;
    wantLog.push({ at: fake.engine.commands.length, song: next === "song" });
    if (JSON.stringify(next) === JSON.stringify(want)) {
      if (want === "song") continuedAt = fake.engine.commands.length;
      return;
    }
    continuedAt = null;
    want = next;
    wantStep = index;
    wantSentAt = fake.engine.commands.length;
    endedSincePress = false;
  };
  // A press that asked the song to fall silent, while the engine may sound,
  // must reach the engine as a Stop or a Pause before any other reply.
  let silenceDue: number | null = null;
  const silencers = () => fake.engine.commands.filter((name) => name === "transport_stop" || name === "transport_pause").length;
  let target: "song" | "phrase" = "song";
  let take: "none" | "waiting" | "started" = "none";
  let takeStarts = 0;
  // The last ruler click, while nothing was pressed after it and the playhead
  // did not move.
  let ruler: { beat: number } | null = null;
  const cancelTake = () => { if (take === "waiting") { take = "none"; return true; } return false; };
  // Starts with a stale loop while the engine had refused a command of the
  // last press: the frontend could not prevent them.
  let excusedStaleLoopStarts = 0;
  const check = () => {
    if (fake.songSounds() && fake.phraseSounds()) broken.add("the song and a phrase sounded together");
    if (failedSincePress) excusedStaleLoopStarts = fake.engine.staleLoopStarts;
    judgeStarts();
  };

  const length = 6 + Math.floor(next() * 22);
  for (let index = 0; index < length; index++) {
    const roll = next();
    // A release or a failure picks among the replies that wait, when any do.
    const waitingOf = <K extends string>(kinds: readonly K[]) => {
      const found = kinds.filter((kind) => kind === "event" ? fake.waitingEvents() > 0 : fake.waiting(kind as never) > 0);
      return found.length > 0 ? found : kinds;
    };
    const pick = <K>(kinds: readonly K[]) => kinds[Math.floor(next() * kinds.length)]!;
    // Half the presses are the transport's own: Play, Stop, Space and Pause.
    const step: Step = roll < 0.2 ? pick(["play", "stop", "space", "pause"] as const)
      : roll < 0.4 ? pick(PRESSES)
      : roll < 0.55 ? pick(ENGINE)
      : roll < 0.62 ? `fail ${pick(waitingOf(FAILURES))}`
      : `release ${pick(waitingOf(RELEASES))}`;
    steps.push(step);
    const recording = take === "waiting" || h.capturing();
    const wantedSong = want === "song";
    if (step.startsWith("release ") && step !== "release event" && silenceDue != null) {
      if (silencers() <= silenceDue) broken.add("a press that asked for silence reached the engine only after another reply");
      silenceDue = null;
    }
    if ((PRESSES as readonly string[]).includes(step) || step === "advance" || step === "reload") ruler = null;
    const silencersBefore = silencers();
    // After an error the owner may have left the song before this press, so
    // the press has no silence of its own to send.
    const reliable = !failedSincePress;
    const mayHaveSounded = fake.songSounds() || fake.engine.state === "paused" || fake.startPending();
    switch (step) {
      case "play":
        if (!cancelTake()) { ask(target, index); pending.track(h.playback.play(target === "song" ? h.song : { kind: "phrase", id: PHRASE })); }
        else pending.track(h.playback.play(h.playback.target()!));
        break;
      case "stop":
        if (!cancelTake()) ask("nothing", index);
        pending.track(h.playback.stop());
        break;
      // Space, pause and a second press on a clip act on what the UI shows at
      // the press, which is what the user sees.
      case "space":
        if (!cancelTake()) ask(h.playback.isPlaying() ? "nothing" : target, index);
        pending.track(h.playback.togglePlay());
        break;
      case "ruler": {
        const beat = Math.floor(next() * 16);
        if (!cancelTake() && !recording) { target = "song"; ask("song", index); ruler = { beat }; }
        pending.track(h.playback.playFromRuler(h.song, beat));
        break;
      }
      case "chooseSong": case "choosePhrase": {
        const kind = step === "chooseSong" ? "song" : "phrase";
        if (!recording && kind !== target) { target = kind; ask("nothing", index); }
        h.playback.chooseTarget(kind === "song" ? h.song : { kind: "phrase", id: PHRASE });
        break;
      }
      case "region2": case "region3": {
        const id = step === "region2" ? 2 : 3;
        const region = regions[id];
        if (!cancelTake() && !recording) {
          if (h.playback.playingRegion() && JSON.stringify(h.playback.playingRegion()) === JSON.stringify(region.source)) ask("nothing", index);
          else { ask({ region: id }, index); if (id === 3) target = "phrase"; }
        }
        pending.track(h.playback.playRegion(region.source, region.build));
        break;
      }
      case "record":
        if (!recording) {
          if (target !== "song") { target = "song"; ask("nothing", index); }
          take = "waiting";
        }
        h.app.record();
        break;
      case "countInEnds":
        if (take === "waiting") {
          take = "started";
          ask("song", index);
          takeStarts++;
        }
        pending.track(h.app.countInEnds());
        break;
      case "tempo": h.app.setTempo(90 + Math.floor(next() * 60)); break;
      case "fader": h.app.setVolume(Math.round(next() * 10) / 10); break;
      case "edit": h.app.editNotes(); break;
      case "loop": if (h.transport.loopRegion()) h.transport.toggleLoop(); else h.transport.setLoopRegion(0, 8); break;
      // The app restores a project's saved loop when it opens the project,
      // also while it starts. A saved loop may be off.
      case "restoreLoop":
        h.transport.setLoopRegion(4, 8);
        if (next() < 0.3) h.transport.toggleLoop();
        break;
      case "metronome": h.playback.toggleMetronome(); break;
      case "pause": {
        if (!cancelTake()) {
          const asked = target === "song" ? "song" : "phrase";
          const shown = h.playback.sounding();
          const playingIt = asked === "song" ? shown?.kind === "song" : shown?.kind === "phrase";
          ask(playingIt ? "nothing" : asked, index);
        }
        pending.track(h.playback.pauseOrResume());
        break;
      }
      case "run": fake.execute(); break;
      case "runtime": fake.startAsync(); break;
      case "advance": fake.advance(); break;
      case "reload":
        // A reload while a phrase sounds or prepares is not modelled: the
        // engine keeps the old frontend's previews.
        if (fake.phraseSounds() || fake.waiting("prepare") > 0) { steps[steps.length - 1] = "reload skipped"; break; }
        // The new frontend has no press behind it, so it wants nothing.
        h = await reload(h, { subscribed: false });
        wantLog.push({ at: fake.engine.commands.length, song: false });
        failedSincePress = false;
        pending.open.clear();
        want = "nothing";
        wantSentAt = fake.engine.commands.length;
        target = "song";
        take = "none";
        takeStarts = 0;
        continuedAt = null;
        endedSincePress = false;
        break;
      case "songEnds":
        // The song that the engine started after the last press ends that
        // press's wish. A song from before it does not.
        // A start that a press asked for and the engine has not run yet plays
        // after the end, so the end does not end that press's wish.
        const pressUnsent = continuedAt != null && !fake.engine.commands.slice(continuedAt).some((name) => name === "transport_resume" || name === "transport_play");
        if (fake.songEnds() && want === "song" && fake.engine.lastStartSentAt >= wantSentAt && !fake.freshStartPending() && !pressUnsent) {
          want = "nothing";
          endedSincePress = true;
          if (h.capturing()) take = "none";
        }
        break;
      default: {
        if (step.startsWith("fail ")) {
          if (fake.fail(step.slice("fail ".length) as (typeof FAILURES)[number])) failedSincePress = true;
          else steps[steps.length - 1] = `${step} (nothing to fail)`;
          break;
        }
        const kind = step.slice("release ".length) as (typeof RELEASES)[number];
        if (kind === "event") fake.deliverEvent();
        else fake.release(kind);
      }
    }
    if (reliable && wantedSong && want !== "song" && wantStep === index && mayHaveSounded) silenceDue = silenceDue ?? silencersBefore;
    await nextTask();
    vi.advanceTimersByTime(60);
    await nextTask();
    check();
    if (environment.PLAYBACK_TRACE) {
      console.log(`${index} ${step}: want ${JSON.stringify(want)} sounding ${JSON.stringify(h.playback.sounding())} believed ${h.transport.state()} engine ${fake.engine.state} cursor ${fake.engine.cursor} loop ${JSON.stringify(fake.engine.loop)} serial ${fake.engine.serial} ended ${fake.engine.ended} queued ${fake.queued()} events ${fake.waitingEvents()} fresh ${fake.freshStartPending()}`);
    }
  }
  try {
    await drainAll(check);
  } catch (error) {
    broken.add("the owner kept sending commands after everything was let through");
    if (environment.PLAYBACK_TRACE) console.log(String(error));
    await drainAll().catch(() => {});
  }

  if (environment.PLAYBACK_TRACE) console.log(`commands: ${fake.engine.commands.filter((name) => name.startsWith("transport")).join(", ")}; cursor ${fake.engine.cursor}`);
  // A take that started and was not cancelled records only while its song plays.
  if (h.capturing() && !fake.songSounds()) broken.add("a take records while its song is silent");
  if (!failedSincePress && take === "started" && !h.capturing() && h.takes.kept === 0 && h.takes.cancelled === 0 && want === "song") broken.add("a take never started and was never cancelled");
  if (h.capturing()) want = "song";
  const sounds = fake.songSounds() ? "song" : fake.phraseSounds() ? "phrase" : "nothing";
  const expected = want === "nothing" ? "nothing" : want === "song" ? "song" : "phrase";
  if (!failedSincePress && sounds !== expected) broken.add(`${sounds} sounds where the last press asked for ${expected}`);
  if (!failedSincePress && fake.songSounds() && JSON.stringify(fake.engine.mix) !== JSON.stringify(mixViewOf(h.session()!))) broken.add("the engine plays an older mix");
  // A page that never heard the engine does not believe anything yet.
  if (h.transport.known() && h.transport.state() !== fake.engine.state) broken.add(`the frontend believes ${h.transport.state()} while the engine is ${fake.engine.state}`);
  if (endedSincePress && fake.songSounds()) broken.add("a song that ended by itself started again without a press");
  if (fake.engine.staleLoopStarts > excusedStaleLoopStarts) broken.add("a song started with its loop set for another tempo or tempo map");
  if (fake.engine.lateStarts > 0) broken.add("a start the page asked for before a Stop or a Pause played after it");
  const region = h.transport.loopRegion();
  const timing = h.session()!;
  const shownLoop = { enabled: h.transport.loopEnabled() && region != null, start: region ? loopOffset(region[0], timing) : 0, end: region ? loopOffset(region[1], timing) : 0 };
  if (!failedSincePress && JSON.stringify(fake.engine.loop) !== JSON.stringify(shownLoop)) {
    broken.add(shownLoop.enabled === fake.engine.loop.enabled ? "the engine loops over other samples than the UI shows" : `the engine's loop is ${fake.engine.loop.enabled ? "on" : "off"} where the UI shows it ${shownLoop.enabled ? "on" : "off"}`);
  }
  // A re-render at another tempo keeps the beat through whole samples, so it
  // may move the playhead by less than a sample.
  if (!failedSincePress && ruler && want === "song" && fake.songSounds() && Math.abs(fake.heardAt(fake.engine.cursor) - fake.heardAt(ruler.beat)) > 0.001) {
    broken.add("the song does not play from the beat of the ruler click");
  }
  const chip = (h.playback as { chip?: () => { kind: string } }).chip;
  if (chip) {
    const shown = chip().kind;
    const expectedChip = typeof want === "object" && want.region === 2 ? "clip" : target;
    if (shown !== expectedChip) broken.add(`the chip shows ${shown} where Space acts on ${expectedChip}`);
  }
  // Whatever failed, nothing is left waiting: every press has finished, a
  // Play pressed now reaches the engine and plays, and a Stop after it
  // finishes.
  if (pending.open.size > 0) broken.add("a press never finished after everything was let through");
  // A take that counts in takes the next press for itself.
  if (h.countingIn()) await h.playback.stop();
  const playFrom = fake.engine.commands.length;
  wantLog.push({ at: playFrom, song: true });
  void h.playback.play(h.song);
  await drainAll(check).catch(() => {});
  const reached = fake.engine.commands.slice(playFrom).some((name) => name === "transport_play" || name === "transport_resume");
  if (!reached) broken.add("a Play pressed after everything was let through did not reach the engine");
  else if (!fake.songSounds()) broken.add("a Play pressed after everything was let through did not play");
  let stopFinished = false;
  wantLog.push({ at: fake.engine.commands.length, song: false });
  void h.playback.stop().then(() => { stopFinished = true; });
  await drainAll(check).catch(() => {});
  if (!stopFinished) broken.add("a Stop pressed after everything was let through never finished");
  h.dispose();
  return { steps, broken: [...broken] };
}

describe("every ordering of presses and replies", () => {
  it("ends with what the last press asked for, and never sounds two players together", async () => {
    const runs = Number(environment.PLAYBACK_ORDERINGS ?? 1500);
    const firstSeed = Number(environment.PLAYBACK_SEED ?? 1);
    const failures: string[] = [];
    const kinds = new Map<string, number>();
    for (let seed = firstSeed; seed < firstSeed + runs; seed++) {
      const { steps, broken } = await runSequence(seed);
      for (const rule of broken) kinds.set(rule, (kinds.get(rule) ?? 0) + 1);
      if (broken.length > 0) failures.push(`seed ${seed}: ${broken.join("; ")}\n  steps: ${steps.join(", ")}`);
    }
    if (failures.length > 0) {
      console.log(`${failures.length} of ${runs} sequences broke a rule.`);
      for (const [rule, count] of kinds) console.log(`  ${count}x ${rule}`);
      if (environment.PLAYBACK_LIST) for (const failure of failures) console.log(failure);
    }
    expect(failures.slice(0, 3)).toEqual([]);
  }, 120000);
});

