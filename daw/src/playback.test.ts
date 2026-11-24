import { createRoot, createSignal } from "solid-js";
import { describe, expect, it, vi } from "vitest";
import { createPlayback } from "./playback";
import type { PhrasePlayback, PhraseSound } from "./phrasePlayback";
import { createSong, migrateSessionToProject, projectSongSession } from "./projectDocument";
import type { SongTiming } from "./tempoMap";
import type { EngineLoop } from "./transport";
import type { PlayState, ProjectDocument, Session } from "./types";

function idea(lengthBeats: number) {
  return { id: 7, name: "sailor", length_beats: lengthBeats, canvas_position: { x: 0, y: 0 },
    notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }] };
}

/** The owner with a fake transport and a fake idea player. The idea plays
 *  `position` beats in. While `holdStops` is set, the transport's Stop takes
 *  effect and replies only when the test calls `releaseStops`. */
function setup() {
  const [project, setProject] = createSignal<ProjectDocument>(migrateSessionToProject(
    { bpm: 120, time_signature: [4, 4], tracks: [], instruments: [], patterns: [idea(8)] } as unknown as Session));
  const [state, setState] = createSignal<PlayState>("stopped");
  const [active, setActive] = createSignal<PhraseSound | null>(null);
  const [position, setPosition] = createSignal(0);
  const [recording, setRecording] = createSignal(false);
  const heldStops: Array<() => void> = [];
  const heldPlays: Array<() => void> = [];
  const control = { holdStops: false, holdPlays: false, loopRegion: null as [number, number] | null };
  const phrasePlayback = {
    active, positionBeats: position, dispose: vi.fn(),
    play: vi.fn(({ sound }: { sound: PhraseSound }) => { setActive(sound); return Promise.resolve(true); }),
    stop: vi.fn(() => setActive(null)),
  } as unknown as PhrasePlayback & { play: ReturnType<typeof vi.fn> };
  const [ended] = createSignal(0);
  // The engine has the loop the UI shows, so the owner does not send it.
  let loopTold: EngineLoop | null = { enabled: false, startBeat: 0, endBeat: 0, bpm: 120, tempoChanges: [], timeSignature: [4, 4] };
  const transport = {
    state, ended, reports: () => 1, known: () => true, unanswered: () => false, loopRegion: () => control.loopRegion, loopEnabled: () => false,
    loopFor: (timing: SongTiming): EngineLoop => ({ enabled: false, startBeat: 0, endBeat: 0, bpm: timing.bpm,
      tempoChanges: timing.tempo_changes ?? [], timeSignature: timing.time_signature }),
    engineLoop: () => loopTold,
    sendLoop: vi.fn((loop: EngineLoop) => { loopTold = loop; return Promise.resolve(true); }),
    // A held Play renders in the background, as `transport_play` does, and
    // starts the song when it is released, whatever came in between.
    play: vi.fn(() => control.holdPlays
      ? new Promise<boolean>((resolve) => heldPlays.push(() => { setState("playing"); resolve(true); }))
      : (setState("playing"), Promise.resolve(true))),
    resume: vi.fn(() => { setState("playing"); return Promise.resolve(true); }),
    needsRetime: vi.fn(() => false),
    liveSwap: vi.fn(async () => {}),
    setMix: vi.fn(async () => {}),
    pause: vi.fn(() => { setState("paused");  return Promise.resolve(); }),
    stop: vi.fn(() => control.holdStops
      ? new Promise<boolean>((resolve) => heldStops.push(() => { setState("stopped"); resolve(true); }))
      : (setState("stopped"), Promise.resolve(true))),
    seek: vi.fn(async () => {}),
    /** Renders the playing song again at a new tempo, as the engine does. */
    // eslint-disable-next-line solid/reactivity -- a fake engine call: playback calls it from send(), outside any tracked scope
    retime: vi.fn(() => Promise.resolve(state() === "playing" ? (setState("playing"), 0) : null)),
    toggleMetronome: vi.fn(async () => {}),
  };
  const tell = vi.fn();
  const [activeSong, setActiveSong] = createSignal<number | null>(null);
  const activeSongId = () => activeSong() ?? project().songs[0]!.id;
  /** Song navigation. A test replaces it to make it stop what plays first. */
  const navigation = { enterSong: (songId: number) => { setActiveSong(songId); return Promise.resolve(true); } };
  const playback = createPlayback({
    project, activeSongId,
    session: () => projectSongSession(project(), activeSongId()) ?? null,
    transport, phrasePlayback, enterSong: (songId) => navigation.enterSong(songId), changingSong: () => false,
    stopPreviews: () => {}, previewing: () => false, recording, capturing: () => false, endTake: () => {}, tell,
  });
  // The tests below count the Stops after the page's first one.
  expect(transport.stop).toHaveBeenCalledOnce();
  transport.stop.mockClear();
  /** Lets every held Stop take effect, then waits until the owner has acted
   *  on the replies. No timer runs in the owner, so one macrotask is enough. */
  const releaseStops = async () => {
    control.holdStops = false;
    heldStops.splice(0).forEach((release) => release());
    await new Promise((resolve) => setTimeout(resolve, 0));
  };
  /** Lets every held Play start the song and reply. */
  const releasePlays = async () => {
    control.holdPlays = false;
    heldPlays.splice(0).forEach((release) => release());
    await new Promise((resolve) => setTimeout(resolve, 0));
  };
  /** Gives a song a clip, so Play has something to play. */
  const fillSong = (which = 0) => setProject((current) => ({ ...current, songs: current.songs.map((song, index) => index !== which ? song
    : { ...song, tracks: [{ id: 1, name: "Keys", clips: [{ id: 1, start_bars: 0, length_bars: 2, notes: [], pattern_id: 7 }] }] }) }) as ProjectDocument);
  return { playback, phrasePlayback, transport, tell, setProject, project, setPosition, setRecording, control, releaseStops, releasePlays, fillSong, state, navigation, setActiveSong };
}

describe("the playback owner", () => {
  it("puts the playhead at the start of the selected bars when Stop is pressed", async () => {
    await createRoot(async (dispose) => {
      const { playback, transport, control, fillSong } = setup();
      fillSong();
      await playback.togglePlay();
      expect(playback.isPlaying()).toBe(true);
      control.loopRegion = [8, 16];
      await playback.togglePlay();
      expect(transport.seek).toHaveBeenLastCalledWith(8, expect.anything());
      dispose();
    });
  });

  it("leaves the playhead where the engine puts it when Stop is pressed with no bars selected", async () => {
    await createRoot(async (dispose) => {
      const { playback, transport, fillSong } = setup();
      fillSong();
      await playback.togglePlay();
      transport.seek.mockClear();
      await playback.togglePlay();
      expect(transport.seek).not.toHaveBeenCalled();
      dispose();
    });
  });

  it("plays an edited idea from its start when the edit made it shorter than the spot it played from", async () => {
    await createRoot(async (dispose) => {
      const { playback, phrasePlayback, setProject, project, setPosition } = setup();
      playback.chooseTarget({ kind: "phrase", id: 7 });
      await playback.togglePlay();
      setPosition(7.5);
      setProject({ ...project(), patterns: [idea(4)] });
      playback.replayEditedIdea();
      await Promise.resolve();
      expect(phrasePlayback.play).toHaveBeenLastCalledWith(expect.objectContaining({ sound: { kind: "phrase", id: 7 }, startBeat: 0, lengthBeats: 4 }));
      dispose();
    });
  });

  it("keeps the spot of an edited idea when it is still inside the idea", async () => {
    await createRoot(async (dispose) => {
      const { playback, phrasePlayback, setPosition } = setup();
      playback.chooseTarget({ kind: "phrase", id: 7 });
      await playback.togglePlay();
      setPosition(3);
      playback.replayEditedIdea();
      await Promise.resolve();
      expect(phrasePlayback.play).toHaveBeenLastCalledWith(expect.objectContaining({ startBeat: 3 }));
      dispose();
    });
  });

  it("stops what plays when another target is chosen, and leaves it playing when the same one is chosen again", async () => {
    await createRoot(async (dispose) => {
      const { playback, transport } = setup();
      const songId = playback.target()!.id;
      await playback.togglePlay();
      expect(transport.play).not.toHaveBeenCalled();
      playback.chooseTarget({ kind: "phrase", id: 7 });
      await playback.togglePlay();
      expect(playback.sounding()).toEqual({ kind: "phrase", id: 7 });
      playback.chooseTarget({ kind: "phrase", id: 7 });
      expect(playback.isPlaying()).toBe(true);
      playback.chooseTarget({ kind: "song", id: songId });
      expect(playback.isPlaying()).toBe(false);
      dispose();
    });
  });

  it("pauses an idea at its spot and resumes it from there", async () => {
    await createRoot(async (dispose) => {
      const { playback, phrasePlayback, setPosition } = setup();
      playback.chooseTarget({ kind: "phrase", id: 7 });
      await playback.pauseOrResume();
      setPosition(2.5);
      await playback.pauseOrResume();
      expect(playback.playState()).toBe("paused");
      await playback.pauseOrResume();
      expect(phrasePlayback.play).toHaveBeenLastCalledWith(expect.objectContaining({ startBeat: 2.5 }));
      expect(playback.playState()).toBe("playing");
      dispose();
    });
  });

  it("says once per press that an empty song has nothing to play, and never on a quiet restart", async () => {
    await createRoot(async (dispose) => {
      const { playback, tell } = setup();
      await playback.togglePlay();
      await playback.togglePlay();
      expect(tell).toHaveBeenCalledTimes(2);
      expect(tell).toHaveBeenLastCalledWith('"Song 1" has nothing to play yet. Drop an audio file or a phrase on it, then press Play.');
      playback.replayEditedIdea();
      expect(tell).toHaveBeenCalledTimes(2);
      dispose();
    });
  });

  it("plays nothing and stops nothing when an idea's Play button is pressed while a take records", async () => {
    await createRoot(async (dispose) => {
      const { playback, phrasePlayback, transport, setRecording, fillSong } = setup();
      fillSong();
      const song = playback.target()!;
      await playback.togglePlay();
      expect(playback.sounding()).toEqual(song);
      setRecording(true);
      transport.stop.mockClear();
      await playback.playOrStop({ kind: "phrase", id: 7 });
      expect(phrasePlayback.play).not.toHaveBeenCalled();
      expect(transport.stop).not.toHaveBeenCalled();
      expect(playback.target()).toEqual(song);
      expect(playback.sounding()).toEqual(song);
      dispose();
    });
  });

  it("only moves the idea's start point when its ruler is clicked while a take records", async () => {
    await createRoot(async (dispose) => {
      const { playback, phrasePlayback, transport, setRecording, fillSong } = setup();
      fillSong();
      const song = playback.target()!;
      await playback.togglePlay();
      setRecording(true);
      transport.stop.mockClear();
      await playback.playFromRuler({ kind: "phrase", id: 7 }, 2);
      expect(phrasePlayback.play).not.toHaveBeenCalled();
      expect(transport.stop).not.toHaveBeenCalled();
      expect(playback.target()).toEqual(song);
      expect(playback.phrasePlayheadBeats(7)).toBe(2);
      dispose();
    });
  });

  it("plays the song after the Stop that choosing it sent has ended, so that Stop cannot end the song", async () => {
    await createRoot(async (dispose) => {
      const { playback, transport, control, releaseStops, fillSong, state } = setup();
      fillSong();
      const song = playback.target()!;
      playback.chooseTarget({ kind: "phrase", id: 7 });
      await playback.togglePlay();
      control.holdStops = true;
      playback.chooseTarget(song);
      const started = playback.togglePlay();
      await releaseStops();
      await started;
      expect(transport.play).toHaveBeenCalledTimes(1);
      expect(state()).toBe("playing");
      expect(playback.target()).toEqual(song);
      expect(playback.sounding()).toEqual(song);
      dispose();
    });
  });

  it("ends stopped when Stop comes right after a Play, with the Stop answered late", async () => {
    await createRoot(async (dispose) => {
      const { playback, transport, control, releaseStops, fillSong, state } = setup();
      fillSong();
      const song = playback.target()!;
      playback.chooseTarget({ kind: "phrase", id: 7 });
      await playback.togglePlay();
      control.holdStops = true;
      playback.chooseTarget(song);
      void playback.play(song);
      void playback.stopAll();
      await releaseStops();
      expect(transport.stop).toHaveBeenCalled();
      expect(state()).toBe("stopped");
      expect(playback.target()).toEqual(song);
      expect(playback.playState()).toBe("stopped");
      dispose();
    });
  });

  it("counts the song as stopped once it asked the transport to stop, so Space then plays the chosen idea", async () => {
    await createRoot(async (dispose) => {
      const { playback, phrasePlayback, control, releaseStops, fillSong, state } = setup();
      fillSong();
      await playback.togglePlay();
      control.holdStops = true;
      playback.chooseTarget({ kind: "phrase", id: 7 });
      expect(playback.isPlaying()).toBe(false);
      const started = playback.togglePlay();
      await releaseStops();
      expect(await started).toBe(true);
      expect(phrasePlayback.play).toHaveBeenCalledTimes(1);
      expect(state()).toBe("stopped");
      expect(playback.sounding()).toEqual({ kind: "phrase", id: 7 });
      expect(playback.target()).toEqual({ kind: "phrase", id: 7 });
      dispose();
    });
  });

  it("plays no region and stops nothing when a region is pressed while a take records", async () => {
    await createRoot(async (dispose) => {
      const { playback, phrasePlayback, transport, setRecording, fillSong } = setup();
      fillSong();
      const song = playback.target()!;
      await playback.togglePlay();
      setRecording(true);
      transport.stop.mockClear();
      const region = { session: { bpm: 120, time_signature: [4, 4], tracks: [{ id: 1, name: "Keys", clips: [{ id: 1, start_bars: 0, length_bars: 1,
        notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }] }] }] } as unknown as Session, trackId: 1, phraseId: 7, lengthBeats: 4, name: "Keys" };
      expect(await playback.playRegion({ kind: "loose", id: 1 }, () => region)).toBe(false);
      expect(phrasePlayback.play).not.toHaveBeenCalled();
      expect(transport.stop).not.toHaveBeenCalled();
      expect(playback.target()).toEqual(song);
      dispose();
    });
  });

  it("cancels a waiting take on a press of Stop, and the press does nothing else", async () => {
    await createRoot(async (dispose) => {
      const { playback, transport, fillSong } = setup();
      fillSong();
      const cancelled = vi.fn();
      const take = playback.prepareTake(cancelled);
      await playback.stop();
      expect(cancelled).toHaveBeenCalledWith(true);
      expect(transport.stop).not.toHaveBeenCalled();
      expect(await take.start({} as Session)).toBe(false);
      expect(transport.play).not.toHaveBeenCalled();
      dispose();
    });
  });

  it("cancels a waiting take on Space, and Space plays nothing", async () => {
    await createRoot(async (dispose) => {
      const { playback, phrasePlayback, transport, fillSong } = setup();
      fillSong();
      playback.chooseTarget({ kind: "phrase", id: 7 });
      const cancelled = vi.fn();
      const take = playback.prepareTake(cancelled);
      await playback.togglePlay();
      await playback.togglePlay();
      expect(cancelled).toHaveBeenCalledOnce();
      expect(cancelled).toHaveBeenCalledWith(true);
      expect(await take.start({} as Session)).toBe(false);
      expect(phrasePlayback.play).toHaveBeenCalledOnce();
      expect(transport.play).not.toHaveBeenCalled();
      dispose();
    });
  });

  it("cancels a waiting take without a press when everything stops for another reason", async () => {
    await createRoot(async (dispose) => {
      const { playback } = setup();
      const cancelled = vi.fn();
      playback.prepareTake(cancelled);
      await playback.stopAll();
      expect(cancelled).toHaveBeenCalledWith(false);
      dispose();
    });
  });

  it("starts a take's song when nothing came in between", async () => {
    await createRoot(async (dispose) => {
      const { playback, transport, state } = setup();
      const cancelled = vi.fn();
      const take = playback.prepareTake(cancelled);
      expect(await take.start({} as Session)).toBe(true);
      expect(transport.play).toHaveBeenCalledOnce();
      expect(state()).toBe("playing");
      expect(cancelled).not.toHaveBeenCalled();
      dispose();
    });
  });

  it("starts a take's song after a Stop that was still on its way", async () => {
    await createRoot(async (dispose) => {
      const { playback, transport, control, releaseStops, state } = setup();
      control.holdStops = true;
      void playback.stopAll();
      const take = playback.prepareTake(vi.fn());
      const started = take.start({} as Session);
      await releaseStops();
      expect(await started).toBe(true);
      expect(transport.play).toHaveBeenCalledOnce();
      expect(state()).toBe("playing");
      dispose();
    });
  });

  describe("regions", () => {
    /** The preview of a clip with one note, alone on track `trackId`. */
    const preview = (trackId: number, phraseId: number | null) => ({
      session: { bpm: 120, time_signature: [4, 4], tracks: [{ id: trackId, name: "Keys", clips: [{ id: 1, start_bars: 0, length_bars: 1,
        notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }] }] }] } as unknown as Session,
      trackId, phraseId, lengthBeats: 4, name: "Keys" });
    const unlinked = (clipId: number) => ({ source: { kind: "song" as const, songId: 1, trackId: 1, clipId }, preview: preview(1, null) });
    const linked = (placementId: number) => ({ source: { kind: "loose" as const, id: placementId }, preview: preview(9, 7) });
    const press = (playback: ReturnType<typeof setup>["playback"], region: ReturnType<typeof unlinked> | ReturnType<typeof linked>) =>
      playback.playRegion(region.source, () => region.preview);

    it("plays a second unlinked region of the same track, where it stopped the first one before", async () => {
      await createRoot(async (dispose) => {
        const { playback, phrasePlayback } = setup();
        const first = unlinked(1);
        const second = unlinked(2);
        await press(playback, first);
        expect(playback.sounding()).toEqual({ kind: "region", source: first.source, phraseId: null, name: "Keys" });
        await press(playback, second);
        expect(phrasePlayback.play).toHaveBeenCalledTimes(2);
        expect(playback.sounding()).toEqual({ kind: "region", source: second.source, phraseId: null, name: "Keys" });
        expect(playback.isPlaying()).toBe(true);
        dispose();
      });
    });

    it("plays a second occurrence of the same idea, and the chip shows the idea", async () => {
      await createRoot(async (dispose) => {
        const { playback, phrasePlayback } = setup();
        await press(playback, linked(1));
        await press(playback, linked(2));
        expect(phrasePlayback.play).toHaveBeenCalledTimes(2);
        expect(playback.sounding()).toEqual({ kind: "region", source: linked(2).source, phraseId: 7, name: "Keys" });
        expect(playback.target()).toEqual({ kind: "phrase", id: 7 });
        dispose();
      });
    });

    it("stops a region when the same region is pressed again", async () => {
      await createRoot(async (dispose) => {
        const { playback, phrasePlayback } = setup();
        await press(playback, unlinked(1));
        await press(playback, unlinked(1));
        expect(phrasePlayback.play).toHaveBeenCalledTimes(1);
        expect(playback.sounding()).toBeNull();
        expect(playback.isPlaying()).toBe(false);
        dispose();
      });
    });
  });

  describe("song navigation", () => {
    function twoSongs() {
      const harness = setup();
      harness.setProject(createSong(harness.project()).project);
      harness.fillSong(1);
      const second = { kind: "song" as const, id: harness.project().songs[1]!.id };
      return { ...harness, second };
    }

    it("stops what plays before it opens a song, without cancelling the start that opens it", async () => {
      await createRoot(async (dispose) => {
        const { playback, transport, state, navigation, setActiveSong, second } = twoSongs();
        navigation.enterSong = async (songId) => {
          await playback.stopForSongChange();
          setActiveSong(songId);
          return true;
        };
        playback.chooseTarget(second);
        await playback.togglePlay();
        await new Promise((resolve) => setTimeout(resolve, 0));
        expect(transport.play).toHaveBeenCalledOnce();
        expect(state()).toBe("playing");
        expect(playback.sounding()).toEqual(second);
        dispose();
      });
    });

    it("lets a Stop pressed while a song opens win", async () => {
      await createRoot(async (dispose) => {
        const { playback, transport, state, navigation, setActiveSong, second } = twoSongs();
        let open!: () => void;
        navigation.enterSong = async (songId) => {
          await playback.stopForSongChange();
          await new Promise<void>((resolve) => { open = resolve; });
          setActiveSong(songId);
          return true;
        };
        playback.chooseTarget(second);
        void playback.togglePlay();
        await Promise.resolve();
        await playback.stop();
        open();
        await new Promise((resolve) => setTimeout(resolve, 0));
        expect(transport.play).not.toHaveBeenCalled();
        expect(state()).toBe("stopped");
        expect(playback.isPlaying()).toBe(false);
        dispose();
      });
    });

    it("ends stopped when navigation that the owner did not ask for stops a song that was starting", async () => {
      await createRoot(async (dispose) => {
        const { playback, control, releaseStops, fillSong, state } = setup();
        fillSong();
        const song = playback.target()!;
        playback.chooseTarget({ kind: "phrase", id: 7 });
        control.holdStops = true;
        playback.chooseTarget(song);
        void playback.play(song);
        void playback.stopForSongChange();
        await releaseStops();
        expect(state()).toBe("stopped");
        expect(playback.isPlaying()).toBe(false);
        dispose();
      });
    });
  });

  describe("a song whose Play is still rendering", () => {
    it("stays silent when a phrase starts before the render has finished", async () => {
      await createRoot(async (dispose) => {
        const { playback, phrasePlayback, control, releasePlays, fillSong, state } = setup();
        fillSong();
        const song = playback.target()!;
        control.holdPlays = true;
        const songStart = playback.play(song);
        await Promise.resolve();
        playback.chooseTarget({ kind: "phrase", id: 7 });
        await playback.play({ kind: "phrase", id: 7 });
        await releasePlays();
        await songStart;
        expect(phrasePlayback.play).toHaveBeenCalledOnce();
        expect(state()).toBe("stopped");
        expect(playback.sounding()).toEqual({ kind: "phrase", id: 7 });
        dispose();
      });
    });

    it("sends a mixer change made during the render once the song plays", async () => {
      await createRoot(async (dispose) => {
        const { playback, transport, control, releasePlays, fillSong, project, setProject } = setup();
        fillSong();
        control.holdPlays = true;
        const started = playback.play(playback.target()!);
        await Promise.resolve();
        setProject({ ...project(), songs: project().songs.map((song) => ({ ...song, tracks: song.tracks.map((track) => ({ ...track, volume: 0.5 })) })) });
        await releasePlays();
        await started;
        expect(transport.setMix).toHaveBeenCalledOnce();
        const [sent] = transport.setMix.mock.calls[0] as unknown as [Session];
        expect(sent.tracks[0]!.volume).toBe(0.5);
        dispose();
      });
    });
  });

  it("sends a refused Stop once, and does not send it again until another press", async () => {
    await createRoot(async (dispose) => {
      const { playback, transport, fillSong, state } = setup();
      fillSong();
      await playback.togglePlay();
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(state()).toBe("playing");
      // The engine refuses: the transport reports an error and keeps playing.
      transport.stop.mockImplementation(() => Promise.resolve(false));
      void playback.stop();
      for (let turn = 0; turn < 20; turn++) await Promise.resolve();
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(transport.stop).toHaveBeenCalledOnce();
      void playback.stop();
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(transport.stop).toHaveBeenCalledTimes(2);
      dispose();
    });
  });
});

