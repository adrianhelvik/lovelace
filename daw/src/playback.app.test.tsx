// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Session } from "./types";

// The app runs against the shared fake backend. See `testing/fakeTauri.ts`.
const tauri = await vi.hoisted(async () => (await import("./testing/fakeTauri")).createFakeTauri());
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke, isTauri: () => true }));
vi.mock("@tauri-apps/api/event", () => ({ listen: tauri.listen }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => tauri.appWindow }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(async () => null), save: vi.fn(async () => null), ask: vi.fn(async () => true), confirm: vi.fn(async () => true), message: vi.fn() }));

import App from "./App";
import { migrateSessionToProject } from "./projectDocument";
import { loopOffset } from "./testing/fakeEngine";
import { TAKE_CANCELLED } from "./playbackMessages";
import { previewErrorMessage } from "./preview";
import { drain } from "./testing/fakeTauri";
import { dismissToast, toastList } from "./toasts";

const EMPTY_SONG = '"Song 1" has nothing to play yet. Drop an audio file or a phrase on it, then press Play.';

async function startApp() {
  render(() => <App />);
  await waitFor(() => expect(tauri.listening("tauri://drag-drop")).toBe(1), { timeout: 10000 });
  await waitFor(() => expect(tauri.listening("transport://state")).toBe(1));
  await screen.findByText("Start with a sound");
}

async function dropFile(path: string, element: Element) {
  document.elementFromPoint = () => element;
  await tauri.emit("tauri://drag-drop", { paths: [path], position: { x: 0, y: 0 } });
}

/** Put an audio clip in Song 1 and a loose idea called "voice" on the
 *  canvas. The idea is then the play target. */
async function songWithClipAndIdea() {
  await startApp();
  await dropFile("/takes/drums.wav", document.querySelector("[data-song-drop]")!);
  await waitFor(() => expect(document.querySelector("[data-song-placement]")).not.toBeNull());
  await dropFile("/takes/voice.wav", screen.getByLabelText("Open phrase workspace"));
  await waitFor(() => expect(playTarget()).toBe("Playback target: voice"));
}

const ideaCard = () => screen.findByLabelText("voice, phrase card");
const vocalEditor = () => screen.queryByRole("dialog", { name: "Vocal editor" });
const playTarget = () => document.querySelector('[aria-label^="Playback target:"]')!.getAttribute("aria-label");
const calls = tauri.calls;
/** The previews the phrase player asked for. The live MIDI preview of an
 *  armed track prepares notes, and does not count. */
const prepared = () => calls("preview_prepare").map(([, args]) => args as { session: Session; trackId: number; startBeat: number; clientId: number; generation: number; content: string })
  .filter((args) => args.content === "phrase");
const songPlays = () => calls("transport_play").length + calls("transport_resume").length;
const playButton = () => screen.getByRole("button", { name: /^(Play|Stop)$/ });
const emptySongToasts = () => toastList().filter((toast) => toast.message === EMPTY_SONG);
/** Lets every held Stop take effect and reply. */
async function releaseStops() {
  tauri.release("transport_stop");
  await drain();
}
const space = (init: KeyboardEventInit = {}, target: Element | Window = window) => fireEvent.keyDown(target, { key: " ", code: "Space", ...init });

/** The keydown handlers on `window` that are still attached. */
function trackWindowKeyHandlers() {
  const attached = new Set<unknown>();
  const add = window.addEventListener.bind(window);
  const remove = window.removeEventListener.bind(window);
  vi.spyOn(window, "addEventListener").mockImplementation((...args: Parameters<Window["addEventListener"]>) => {
    if (args[0] === "keydown") attached.add(args[1]);
    add(...args);
  });
  vi.spyOn(window, "removeEventListener").mockImplementation((...args: Parameters<Window["removeEventListener"]>) => {
    if (args[0] === "keydown") attached.delete(args[1]);
    remove(...args);
  });
  return attached;
}

/** Plays Song 1, which has a clip. */
async function playSong() {
  await fireEvent.click(screen.getByLabelText("Target song playback"));
  await fireEvent.click(playButton());
  await waitFor(() => expect(songPlays()).toBe(1));
  // The transport counts as playing once the Play has replied.
  await drain();
  expect(playButton().getAttribute("aria-label")).toBe("Stop");
}

async function openIdeaEditor() {
  await fireEvent.keyDown(await ideaCard(), { key: "Enter" });
  await waitFor(() => expect(vocalEditor()).not.toBeNull());
  now += 1000;
}

async function clickRuler(clientX: number) {
  const ruler = await waitFor(() => {
    const found = document.querySelector<HTMLElement>("[data-vocal-ruler]");
    expect(found).not.toBeNull();
    return found!;
  });
  await fireEvent.pointerDown(ruler, { button: 0, pointerId: 2, clientX });
  await fireEvent.pointerUp(window, { button: 0, pointerId: 2, clientX });
}

let now = 0;
beforeEach(() => {
  window.matchMedia = ((query: string) => ({ matches: true, media: query, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {}, onchange: null, dispatchEvent: () => false }));
  now = 10_000;
  vi.spyOn(performance, "now").mockImplementation(() => now);
  tauri.reset();
  // The app keeps its open panels here; a panel left open by one test would still be open for the next.
  window.localStorage.clear();
  for (const toast of toastList()) dismissToast(toast.id);
});
afterEach(() => {
  cleanup();
  for (const toast of toastList()) dismissToast(toast.id);
  vi.restoreAllMocks();
});

describe("the startup order", () => {
  it("loops over the saved region of the project that reopens while the page subscribes", async () => {
    const notes = [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }];
    const project = migrateSessionToProject({
      bpm: 120, time_signature: [4, 4], instruments: [], patterns: [],
      tracks: [{ id: 1, name: "Keys", instrument: "sine(@pitch)", volume: 1, clips: [{ id: 1, start_bars: 0, length_bars: 4, notes }] }],
      loop_region: { start_beats: 4, end_beats: 8, enabled: true },
    } as unknown as Session);
    tauri.respond("recents_get", ["/projects/loop.lvld"]);
    tauri.respond("open_project", project);
    tauri.hold("listen");
    render(() => <App />);
    // The app reopens the project and restores its loop while the
    // subscriptions wait.
    await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
    await drain();
    await drain();
    tauri.release("listen");
    await waitFor(() => expect(tauri.listening("transport://state")).toBe(1));
    await drain();
    fireEvent.click(playButton());
    await waitFor(() => expect(songPlays()).toBe(1));
    await drain();
    expect(tauri.engineLoop()).toEqual({ enabled: true, start: loopOffset(4, 120), end: loopOffset(8, 120) });
  });
});

describe("Play plays the target, whichever key or button starts it", () => {
  it("plays the idea from its start on Shift+Space and Alt+Space, and keeps the idea as the target", async () => {
    await songWithClipAndIdea();
    await openIdeaEditor();
    await space({ shiftKey: true });
    await waitFor(() => expect(prepared()).toHaveLength(1));
    expect(prepared()[0]!.startBeat).toBe(0);
    await space();
    await space({ altKey: true });
    await waitFor(() => expect(prepared()).toHaveLength(2));
    expect(prepared()[1]!.startBeat).toBe(0);
    // An idea's start never reaches the transport, so a song that played would
    // have played before its preview was asked for.
    expect(playTarget()).toBe("Playback target: voice");
    expect(songPlays()).toBe(0);
  }, 30000);

  it("plays the idea on Shift+Space when the song is empty, and says nothing about the song", async () => {
    await startApp();
    await dropFile("/takes/voice.wav", screen.getByLabelText("Open phrase workspace"));
    await waitFor(() => expect(playTarget()).toBe("Playback target: voice"));
    await openIdeaEditor();
    await space({ shiftKey: true });
    await waitFor(() => expect(prepared()).toHaveLength(1));
    // The sentence about the song comes only from a start of the song, and
    // this press started the idea.
    expect(emptySongToasts()).toHaveLength(0);
    expect(playTarget()).toBe("Playback target: voice");
  }, 30000);

  it("plays the idea on P, the same as the pause button, while a song has a clip", async () => {
    await songWithClipAndIdea();
    await fireEvent.keyDown(window, { key: "p" });
    await waitFor(() => expect(prepared()).toHaveLength(1));
    await waitFor(() => expect(playButton().getAttribute("aria-label")).toBe("Stop"));
    await fireEvent.click(screen.getByRole("button", { name: "Pause" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "Resume" })).toBeTruthy());
    await fireEvent.keyDown(window, { key: "p" });
    await waitFor(() => expect(prepared()).toHaveLength(2));
    expect(playTarget()).toBe("Playback target: voice");
    expect(songPlays()).toBe(0);
  }, 30000);

  it("runs Play once per Space after the app was mounted again, as a reload in development does", async () => {
    const keyHandlers = trackWindowKeyHandlers();
    await startApp();
    await space();
    await waitFor(() => expect(emptySongToasts()).toHaveLength(1));
    const perApp = keyHandlers.size;
    cleanup();
    // The menu bar's key listener goes once its menu events have registered.
    await waitFor(() => expect(keyHandlers.size).toBe(0));
    for (const toast of toastList()) dismissToast(toast.id);
    await startApp();
    await space();
    await waitFor(() => expect(emptySongToasts()).toHaveLength(1));
    expect(keyHandlers.size).toBe(perApp);
    expect(emptySongToasts()[0]!.count).toBe(1);
  }, 30000);

  it("runs Play once per press on an empty song, and a test can count the presses", async () => {
    await startApp();
    await fireEvent.click(playButton());
    await waitFor(() => expect(emptySongToasts()[0]?.count).toBe(1));
    await fireEvent.click(playButton());
    await waitFor(() => expect(emptySongToasts()[0]?.count).toBe(2));
    expect(emptySongToasts()).toHaveLength(1);
    expect(songPlays()).toBe(0);
  }, 30000);
});

describe("choosing a target", () => {
  it("stops the song when an idea is opened", async () => {
    await songWithClipAndIdea();
    await fireEvent.click(screen.getByLabelText("Target song playback"));
    expect(playTarget()).toBe("Playback target: Song 1");
    await fireEvent.click(playButton());
    await waitFor(() => expect(playButton().getAttribute("aria-label")).toBe("Stop"));
    await openIdeaEditor();
    expect(playTarget()).toBe("Playback target: voice");
    await waitFor(() => expect(playButton().getAttribute("aria-label")).toBe("Play"));
  }, 30000);

  it("makes the song the target when the editor of one of its clips opens, so Space and the ruler play the song", async () => {
    await songWithClipAndIdea();
    await fireEvent.click(screen.getByLabelText("Open advanced editor for Song 1"));
    await fireEvent.click(screen.getByLabelText("Target phrase playback"));
    await waitFor(() => expect(playTarget()).toBe("Playback target: voice"));
    const clip = await waitFor(() => {
      const found = document.querySelector<HTMLElement>("[data-clip-id]:not([data-song-placement])");
      expect(found).not.toBeNull();
      return found!;
    });
    await fireEvent.dblClick(clip);
    await waitFor(() => expect(vocalEditor()).not.toBeNull());
    expect(playTarget()).toBe("Playback target: Song 1");
    now += 1000;
    await space();
    await waitFor(() => expect(songPlays()).toBe(1));
    await space();
    await clickRuler(120);
    await waitFor(() => expect(songPlays()).toBe(2));
    expect(prepared()).toHaveLength(0);
  }, 30000);

  it("plays the idea from the spot clicked on the ruler of its editor, and makes it the target, after the Song chip was chosen", async () => {
    await songWithClipAndIdea();
    await openIdeaEditor();
    await fireEvent.click(screen.getByLabelText("Target song playback"));
    expect(playTarget()).toBe("Playback target: Song 1");
    await clickRuler(360);
    await waitFor(() => expect(playTarget()).toBe("Playback target: voice"));
    await waitFor(() => expect(prepared()).toHaveLength(1));
    expect(prepared()[0]!.startBeat).toBeGreaterThan(0);
    expect(songPlays()).toBe(0);
  }, 30000);

  it("stops the idea and says so in a sentence when an undo removes it", async () => {
    await startApp();
    await dropFile("/takes/voice.wav", screen.getByLabelText("Open phrase workspace"));
    await waitFor(() => expect(playTarget()).toBe("Playback target: voice"));
    await fireEvent.click(playButton());
    await waitFor(() => expect(playButton().getAttribute("aria-label")).toBe("Stop"));
    await fireEvent.keyDown(window, { key: "z", metaKey: true });
    await waitFor(() => expect(playTarget()).toBe("Playback target: Song 1"));
    expect(playButton().getAttribute("aria-label")).toBe("Play");
    expect(toastList().map((toast) => toast.message)).toContain('Since "voice" is gone, Play now plays "Song 1".');
  }, 30000);
});

describe("the playback target follows the last thing clicked", () => {
  it("makes a phrase the target when its card is clicked while nothing plays", async () => {
    await songWithClipAndIdea();
    await fireEvent.click(screen.getByLabelText("Target song playback"));
    expect(playTarget()).toBe("Playback target: Song 1");
    await fireEvent.click(await ideaCard());
    await waitFor(() => expect(playTarget()).toBe("Playback target: voice"));
  }, 30000);

  it("keeps the song as the target while it plays, when a phrase card is clicked", async () => {
    await songWithClipAndIdea();
    await playSong();
    await fireEvent.click(await ideaCard());
    await drain();
    expect(playTarget()).toBe("Playback target: Song 1");
    expect(playButton().getAttribute("aria-label")).toBe("Stop");
  }, 30000);
});

describe("undo while the song plays", () => {
  it("keeps the song playing through an undo and a redo", async () => {
    await songWithClipAndIdea();
    await playSong();
    const stopsBefore = calls("transport_stop").length;
    await fireEvent.keyDown(window, { key: "z", metaKey: true });
    await drain();
    await fireEvent.keyDown(window, { key: "z", metaKey: true, shiftKey: true });
    await drain();
    expect(calls("transport_stop").length).toBe(stopsBefore);
    expect(playButton().getAttribute("aria-label")).toBe("Stop");
  }, 30000);
});

describe("Space on a focused idea card", () => {
  it("plays the idea once, and a second Space stops it", async () => {
    await songWithClipAndIdea();
    const card = await ideaCard();
    const reachedWindow = vi.fn();
    window.addEventListener("keydown", reachedWindow);
    card.focus();
    await space({}, card);
    // The preview reports its first voices once it is ready. A second start
    // would have asked for a second preview before that.
    await waitFor(() => expect(calls("preview_set_sounding").length).toBeGreaterThan(0));
    expect(prepared()).toHaveLength(1);
    expect(playButton().getAttribute("aria-label")).toBe("Stop");
    await space({}, card);
    await waitFor(() => expect(playButton().getAttribute("aria-label")).toBe("Play"));
    expect(reachedWindow).not.toHaveBeenCalled();
    expect(prepared()).toHaveLength(1);
    window.removeEventListener("keydown", reachedWindow);
  }, 30000);
});

describe("an idea whose preview is still being prepared", () => {
  it("shows Stop, and Stop keeps the late preview silent", async () => {
    await songWithClipAndIdea();
    tauri.hold("preview_prepare");
    await fireEvent.click(playButton());
    await waitFor(() => expect(tauri.waiting("preview_prepare")).toBe(1));
    expect(playButton().getAttribute("aria-label")).toBe("Stop");
    await space();
    await waitFor(() => expect(playButton().getAttribute("aria-label")).toBe("Play"));
    const pending = prepared()[0]!;
    // The engine plays a prepared preview only while no newer preparation was
    // requested for the same preview client.
    const retired = calls("preview_prepare_requested").some(([, args]) => {
      const request = args as { clientId: number; generation: number };
      return request.clientId === pending.clientId && request.generation > pending.generation;
    });
    expect(retired).toBe(true);
    tauri.release("preview_prepare");
    await drain();
    expect(playButton().getAttribute("aria-label")).toBe("Play");
    expect(prepared()).toHaveLength(1);
  }, 30000);

  it("plays an edit made during the preparation once it is ready", async () => {
    await songWithClipAndIdea();
    await openIdeaEditor();
    tauri.hold("preview_prepare");
    await space();
    await waitFor(() => expect(tauri.waiting("preview_prepare")).toBe(1));
    tauri.stopHolding("preview_prepare");
    await fireEvent.input(screen.getByLabelText("Tune slider"), { target: { value: "0.5" } });
    await waitFor(() => expect(prepared().length).toBeGreaterThanOrEqual(2), { timeout: 3000 });
    tauri.release("preview_prepare");
    const { session, trackId } = prepared()[prepared().length - 1]!;
    expect(session.tracks.find((track) => track.id === trackId)!.clips[0]!.audio).toBe('vocal(file("/takes/voice.wav"), tune: 0.5)');
    await waitFor(() => expect(playButton().getAttribute("aria-label")).toBe("Stop"));
  }, 30000);
});

describe("messages from the audio engine", () => {
  it("shows a sentence for a failed song render, and keeps the engine's words in the title", async () => {
    await startApp();
    tauri.emit("transport://error", "render: unknown function `wobble`");
    const banner = await screen.findByRole("alert");
    expect(banner.textContent).not.toContain("render:");
    expect(banner.querySelector("[data-message]")!.textContent).toBe("One sound in this song could not be built, so its track is silent. Undo the last sound change, or open the sound to fix it.");
    expect(banner.title).toBe("render: unknown function `wobble`");
  }, 30000);

  it("lays the message over the screen without moving it, and closes it until the next problem", async () => {
    await startApp();
    tauri.emit("transport://error", "stream: device lost");
    const banner = await screen.findByRole("alert");
    // The message sits in a layer over the work area. The layer's place in
    // the layout has no height, so the screen does not move.
    const layer = banner.parentElement!;
    expect(layer.className).toContain("absolute");
    expect(layer.parentElement!.className).toContain("h-0");
    await fireEvent.click(screen.getByRole("button", { name: "Close the message" }));
    expect(screen.queryByRole("alert")).toBeNull();
    tauri.emit("transport://error", "stream: device lost again");
    expect(await screen.findByRole("alert")).toBeTruthy();
  }, 30000);

  it("shows a sentence when a phrase's preview cannot be prepared", async () => {
    await startApp();
    await dropFile("/takes/voice.wav", screen.getByLabelText("Open phrase workspace"));
    await waitFor(() => expect(playTarget()).toBe("Playback target: voice"));
    vi.spyOn(console, "error").mockImplementation(() => {});
    tauri.fail("preview_prepare", "preview compile: unknown function `wobble`");
    await fireEvent.click(playButton());
    await waitFor(() => expect(toastList().map((toast) => toast.message)).toContain(previewErrorMessage("preview compile: unknown function `wobble`", "voice")));
    const messages = toastList().map((toast) => toast.message).join("\n");
    expect(messages).not.toContain("Preview unavailable");
    expect(messages).not.toContain("wobble");
    await waitFor(() => expect(playButton().getAttribute("aria-label")).toBe("Play"));
  }, 30000);
});

describe("reading a dropped audio file", () => {
  it("asks the backend for the length and the waveform of audio, which covers WAV and MP3", async () => {
    await startApp();
    await dropFile("/takes/voice.mp3", screen.getByLabelText("Open phrase workspace"));
    await waitFor(() => expect(calls("read_audio_duration")).toHaveLength(1));
    await waitFor(() => expect(calls("read_audio_peaks").length).toBeGreaterThan(0));
    expect(tauri.invoke.mock.calls.some(([name]) => String(name).startsWith("read_wav"))).toBe(false);
  }, 30000);
});

describe("a Stop that the transport answers late", () => {
  it("plays the chosen idea when Space comes before the song's Stop has ended", async () => {
    await songWithClipAndIdea();
    await playSong();
    tauri.hold("transport_stop");
    await openIdeaEditor();
    await space();
    await releaseStops();
    await waitFor(() => expect(prepared()).toHaveLength(1));
    expect(playButton().getAttribute("aria-label")).toBe("Stop");
    expect(playTarget()).toBe("Playback target: voice");
    expect(songPlays()).toBe(1);
  }, 30000);

  it("does not start a region after Stop, when Stop came while the region waited for the song to stop", async () => {
    await songWithClipAndIdea();
    await playSong();
    tauri.hold("transport_stop");
    await fireEvent.click(screen.getByLabelText("Play voice"));
    expect(playButton().getAttribute("aria-label")).toBe("Stop");
    await fireEvent.click(playButton());
    await releaseStops();
    expect(prepared()).toHaveLength(0);
    expect(playButton().getAttribute("aria-label")).toBe("Play");
    expect(playTarget()).toBe("Playback target: voice");
    expect(songPlays()).toBe(1);
  }, 30000);
});

describe("regions of a card", () => {
  it("plays a second region when it is pressed while the first plays, and only that region's button shows Stop", async () => {
    await startApp();
    const songCard = () => document.querySelector("[data-song-drop]")!;
    await dropFile("/takes/drums.wav", songCard());
    await dropFile("/takes/bass.wav", songCard());
    await waitFor(() => expect(document.querySelectorAll("[data-song-placement]")).toHaveLength(2));
    await fireEvent.click(screen.getByLabelText("Play drums"));
    await waitFor(() => expect(prepared()).toHaveLength(1));
    expect(screen.getByLabelText("Stop drums")).toBeTruthy();
    await fireEvent.click(screen.getByLabelText("Play bass"));
    await waitFor(() => expect(prepared()).toHaveLength(2));
    expect(screen.getByLabelText("Stop bass")).toBeTruthy();
    expect(screen.getByLabelText("Play drums")).toBeTruthy();
    expect(playButton().getAttribute("aria-label")).toBe("Stop");
    await fireEvent.click(screen.getByLabelText("Stop bass"));
    await waitFor(() => expect(screen.getByLabelText("Play bass")).toBeTruthy());
    expect(playButton().getAttribute("aria-label")).toBe("Play");
  }, 30000);
});

describe("a Play that the transport answers late", () => {
  it("leaves the song stopped when Stop comes before the song's Play has replied", async () => {
    await songWithClipAndIdea();
    await fireEvent.click(screen.getByLabelText("Target song playback"));
    tauri.hold("transport_play");
    await fireEvent.click(playButton());
    await waitFor(() => expect(tauri.waiting("transport_play")).toBe(1));
    expect(playButton().getAttribute("aria-label")).toBe("Stop");
    await fireEvent.click(playButton());
    tauri.release("transport_play");
    await drain();
    expect(playButton().getAttribute("aria-label")).toBe("Play");
    expect(playTarget()).toBe("Playback target: Song 1");
  }, 30000);
});

describe("backend listeners", () => {
  const events = ["tauri://drag-drop", "midi://event", "transport://state", "transport://position", "transport://error", "transport://level",
    "menu://action", "menu://open-recent", "transport://track-levels", "transport://bus-levels", "transport://loudness", "transport://gain-reduction", "transport://modulation", "agent://request",
    "audio://status", "audio://notice", "transport://cpu"];
  const counts = () => Object.fromEntries(events.map((name) => [name, tauri.listening(name)]));
  const each = (count: number) => Object.fromEntries(events.map((name) => [name, count]));

  it("removes every listener when the app unmounts, and a second mount adds one of each", async () => {
    await startApp();
    await waitFor(() => expect(counts()).toEqual(each(1)));
    cleanup();
    // The menu bar's events go once their registration has replied.
    await waitFor(() => expect(counts()).toEqual(each(0)));
    await startApp();
    await waitFor(() => expect(counts()).toEqual(each(1)));
  }, 30000);

  it("removes a listener whose registration finishes after the app unmounted", async () => {
    tauri.hold("listen");
    render(() => <App />);
    await waitFor(() => expect(tauri.waiting("listen")).toBe(events.length));
    cleanup();
    tauri.release("listen");
    await drain();
    expect(counts()).toEqual(each(0));
  }, 30000);
});

describe("a take", () => {
  const recordButton = () => screen.getByRole("button", { name: /^(start|stop) recording$/ });
  const takeCancelled = () => toastList().filter((toast) => toast.message === TAKE_CANCELLED);

  it("is cancelled by Space during its count-in, and Space does nothing else", async () => {
    await songWithClipAndIdea();
    await fireEvent.click(recordButton());
    await waitFor(() => expect(calls("start_recording")).toHaveLength(1));
    await space();
    await waitFor(() => expect(calls("cancel_recording")).toHaveLength(1));
    expect(takeCancelled()).toHaveLength(1);
    expect(recordButton().getAttribute("aria-label")).toBe("start recording");
    expect(playButton().getAttribute("aria-label")).toBe("Play");
    expect(prepared()).toHaveLength(0);
    expect(songPlays()).toBe(0);
  }, 30000);

  it("is cancelled by Space before its recording has opened", async () => {
    await songWithClipAndIdea();
    tauri.hold("start_recording");
    await fireEvent.click(recordButton());
    await waitFor(() => expect(tauri.waiting("start_recording")).toBe(1));
    await space();
    tauri.release("start_recording");
    await waitFor(() => expect(calls("cancel_recording")).toHaveLength(1));
    expect(takeCancelled()).toHaveLength(1);
    expect(recordButton().getAttribute("aria-label")).toBe("start recording");
    expect(songPlays()).toBe(0);
  }, 30000);

  it("ends and is kept when Stop is pressed while it records", async () => {
    await songWithClipAndIdea();
    await playSong();
    await fireEvent.click(recordButton());
    await waitFor(() => expect(recordButton().getAttribute("aria-label")).toBe("stop recording"));
    await space();
    await waitFor(() => expect(calls("stop_recording")).toHaveLength(1));
    await waitFor(() => expect(recordButton().getAttribute("aria-label")).toBe("start recording"));
    expect(playButton().getAttribute("aria-label")).toBe("Play");
    expect(calls("cancel_recording")).toHaveLength(0);
  }, 30000);
});

