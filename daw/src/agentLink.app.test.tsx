// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Session, VideoDocument } from "./types";

const tauri = await vi.hoisted(async () => (await import("./testing/fakeTauri")).createFakeTauri());
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke, isTauri: () => true }));
vi.mock("@tauri-apps/api/event", () => ({ listen: tauri.listen }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => tauri.appWindow }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(() => Promise.resolve(null)), save: vi.fn(() => Promise.resolve(null)), ask: vi.fn(() => Promise.resolve(true)), confirm: vi.fn(() => Promise.resolve(true)), message: vi.fn() }));

import App from "./App";
import { AGENT_REQUEST_EVENT, type AgentReply } from "./agentLink";
import { migrateSessionToProject } from "./projectDocument";

Element.prototype.scrollIntoView = vi.fn();
beforeEach(() => {
  tauri.reset();
  tauri.respond("agent_reply", null);
});
afterEach(cleanup);

async function startWithSong(video?: VideoDocument) {
  const notes = [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 100 }];
  const project = migrateSessionToProject({
    bpm: 120, time_signature: [4, 4], instruments: [], patterns: [],
    tracks: [{ id: 1, name: "Keys", instrument: "saw(@pitch)", volume: 1, effects: [],
      clips: [{ id: 1, start_bars: 0, length_bars: 4, notes }] }],
  } as unknown as Session);
  if (video) project.songs[0]!.video = video;
  tauri.respond("recents_get", ["/projects/keys.lvld"]);
  tauri.respond("open_project", project);
  render(() => <App />);
  await waitFor(() => expect(tauri.calls("open_project")).toHaveLength(1));
  await waitFor(() => expect(tauri.listening(AGENT_REQUEST_EVENT)).toBe(1), { timeout: 10000 });
  await waitFor(() => expect(lastTitle()).toMatch(/^keys/));
}

let nextId = 0;
/** Sends one agent call to the page and waits for its answer. */
async function ask(request: Record<string, unknown>): Promise<AgentReply> {
  const id = ++nextId;
  void tauri.emit(AGENT_REQUEST_EVENT, { id, ...request });
  return waitForReply(id);
}

async function waitForReply(id: number): Promise<AgentReply> {
  let reply: AgentReply | undefined;
  await waitFor(() => {
    const call = tauri.calls("agent_reply").find(([, args]) => (args as { id: number }).id === id);
    expect(call).toBeTruthy();
    reply = (call![1] as { reply: AgentReply }).reply;
  });
  return reply!;
}

type Read = { song: Session; base: string; project_path: string | null; unsaved: boolean };
async function read(): Promise<Read> {
  const reply = await ask({ call: "read" });
  if (!("ok" in reply)) throw new Error(`read failed: ${JSON.stringify(reply)}`);
  return reply.ok as Read;
}

type VideoRead = { song_base: string; source: string | null; path: string | null; base: string; unsaved: boolean };
async function readVideo(): Promise<VideoRead> {
  const reply = await ask({ call: "read_video" });
  if (!("ok" in reply)) throw new Error(`read_video failed: ${JSON.stringify(reply)}`);
  return reply.ok as VideoRead;
}

const lastTitle = () => tauri.appWindow.setTitle.mock.lastCall?.[0] ?? "";
const withVolume = (song: Session, volume: number): Session =>
  ({ ...song, tracks: song.tracks.map((track) => (track.name === "Keys" ? { ...track, volume } : track)) });

it("applies an agent's change as one undo step, shows a notice and marks the project edited", async () => {
  await startWithSong();
  const before = await read();
  expect(before.project_path).toBe("/projects/keys.lvld");
  expect(before.unsaved).toBe(false);

  const reply = await ask({ call: "apply", base: before.base, song: withVolume(before.song, 0.5), changes: 2 });
  expect(reply).toEqual({ ok: { notice: "Agent: 2 changes" } });
  const after = await read();
  expect(after.song.tracks[0]!.volume).toBe(0.5);
  expect(after.unsaved).toBe(true);
  await waitFor(() => expect(lastTitle()).toContain("(edited)"));
  expect(screen.getByRole("group", { name: "Agent: 2 changes" })).toBeTruthy();

  fireEvent.keyDown(document.body, { key: "z", metaKey: true });
  await waitFor(async () => expect((await read()).song).toEqual(before.song));
  expect((await read()).unsaved).toBe(false);
}, 30000);

it("undoes the agent's change from the notice's Undo button", async () => {
  await startWithSong();
  const before = await read();
  await ask({ call: "apply", base: before.base, song: withVolume(before.song, 0.25), changes: 1 });
  const notice = screen.getByRole("group", { name: "Agent: 1 change" });
  fireEvent.click(within(notice).getByRole("button", { name: "Undo" }));
  await waitFor(async () => expect((await read()).song.tracks[0]!.volume).toBe(1));
  expect(screen.queryByRole("group", { name: "Agent: 1 change" })).toBeNull();
}, 30000);

it("refuses a change made against a song the person changed since the read", async () => {
  await startWithSong();
  const first = await read();
  await ask({ call: "apply", base: first.base, song: withVolume(first.song, 0.5), changes: 1 });
  const reply = await ask({ call: "apply", base: first.base, song: withVolume(first.song, 0.1), changes: 1 });
  expect(reply).toMatchObject({ stale: true });
  expect((reply as { error: string }).error).toMatch(/^The song changed in the window/);
  expect((await read()).song.tracks[0]!.volume).toBe(0.5);
}, 30000);

it("waits for the person to let go of a drag before it applies a change", async () => {
  await startWithSong();
  const before = await read();
  fireEvent.pointerDown(document.body, { button: 0 });
  const id = ++nextId;
  void tauri.emit(AGENT_REQUEST_EVENT, { id, call: "apply", base: before.base, song: withVolume(before.song, 0.5), changes: 1 });
  await new Promise((resolve) => setTimeout(resolve, 300));
  expect(tauri.calls("agent_reply").some(([, args]) => (args as { id: number }).id === id)).toBe(false);
  fireEvent.pointerUp(document.body, { button: 0 });
  expect(await waitForReply(id)).toEqual({ ok: { notice: "Agent: 1 change" } });
  expect((await read()).song.tracks[0]!.volume).toBe(0.5);
}, 30000);

it("tells the agent what the person is looking at", async () => {
  await startWithSong();
  fireEvent.click(await screen.findByRole("button", { name: "Show arrangement" }));
  fireEvent.click(await screen.findByRole("button", { name: /^Open effects for Keys/ }));
  const reply = await ask({ call: "state" });
  expect(reply).toMatchObject({ ok: {
    project_path: "/projects/keys.lvld",
    unsaved: false,
    track_panel: { kind: "track", id: 1, name: "Keys", path: "/tracks/0" },
    playing: false,
    playhead_bars: 0,
    playhead_shown: "1.1.00",
    loop: null,
  } });
}, 30000);

it("reports missing video and lets the agent add one against its snapshot", async () => {
  await startWithSong();
  const before = await readVideo();
  expect(before).toMatchObject({ source: null, path: null, unsaved: false });
  expect(before.song_base).toBe((await read()).base);
  const source = "documentsize 800x600";
  const reply = await ask({ call: "write_video", base: before.base, source });
  const after = await readVideo();
  expect(reply).toEqual({ ok: { changed: true, base: after.base, notice: "Agent: Updated video source" } });
  expect(after).toMatchObject({ source, path: null, unsaved: true });
  expect(after.base).not.toBe(before.base);
  expect(after.song_base).toBe((await read()).base);
  expect(after.song_base).not.toBe(before.song_base);
  expect((await read()).song).not.toHaveProperty("video");
}, 30000);

it("keeps the video path, refuses stale source, and undoes the agent's whole write", async () => {
  const video = { source: "documentsize 640x480", path: "/pictures/opener.strok" };
  await startWithSong(video);
  const before = await readVideo();
  expect(before).toMatchObject(video);
  const source = "documentsize 1280x720";
  await ask({ call: "write_video", base: before.base, source });
  const after = await readVideo();
  expect(after).toMatchObject({ source, path: video.path, unsaved: true });

  const stale = await ask({ call: "write_video", base: before.base, source: "documentsize 1920x1080" });
  expect(stale).toMatchObject({ stale: true });
  expect(await ask({ call: "write_video", base: after.base, source })).toEqual({ ok: { changed: false, base: after.base } });

  fireEvent.keyDown(document.body, { key: "z", metaKey: true });
  await waitFor(async () => expect(await readVideo()).toEqual(before));
}, 30000);
