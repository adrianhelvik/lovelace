// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { createSignal } from "solid-js";
import App from "./App";
import type { Session } from "./types";
import { moveLayer } from "./video/Stage";
import VideoWorkspace from "./video/VideoWorkspace";
import { parseVideoSource } from "./video/model";
import type { SongTiming } from "./tempoMap";

const tauri = await vi.hoisted(async () => (await import("./testing/fakeTauri")).createFakeTauri());
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke, isTauri: () => true }));
vi.mock("@tauri-apps/api/event", () => ({ listen: tauri.listen }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => tauri.appWindow }));
vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn(() => Promise.resolve("/film/title.strok")), save: vi.fn(() => Promise.resolve("/film/frame.png")),
  ask: vi.fn(), confirm: vi.fn(), message: vi.fn(),
}));

const title = "documentsize 1280x720\nshape disc template=ellipse\nplace disc shape=disc at=30,80 size=96x96\n";
const source = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Strøk source" });
const button = (name: string) => within(screen.getByRole("region", { name: "Video workspace" })).getByRole("button", { name });

beforeEach(() => {
  tauri.reset();
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} unobserve() {} });
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => setTimeout(() => callback(performance.now()), 16));
  vi.stubGlobal("cancelAnimationFrame", clearTimeout);
  let revision = 0;
  vi.spyOn(URL, "createObjectURL").mockImplementation(() => `blob:frame-${revision}`);
  vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
  tauri.respond("video_read", title);
  tauri.respond("video_prepare", ({ drawing }: { drawing: { source: string } }) => {
    if (drawing.source === "bad input") throw new Error("Expected a drawing");
    return { id: ++revision, info: { width: 1280, height: 720, duration: 12, fps: 30, shots: [], has_audio: false } };
  });
  tauri.respond("video_frame", new ArrayBuffer(1));
  tauri.respond("video_layers", [{ name: "disc", kind: "ellipse", bbox: [30, 80, 96, 96] }]);
  tauri.respond("video_still", undefined);
  tauri.respond("video_release", undefined);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function openWorkspace() {
  render(() => <App />);
  await screen.findByText("Start with a sound");
  fireEvent.click(screen.getByRole("button", { name: "Video" }));
  await screen.findByAltText("Strøk preview");
}

it("opens without dirtying the song, then edits source and the inspector in a single undo history", async () => {
  await openWorkspace();
  expect(screen.queryByLabelText("Unsaved changes")).toBeNull();
  fireEvent.click(button("Blank"));
  fireEvent.click(button("Add ellipse"));
  const x = screen.getByRole("spinbutton", { name: "X" });
  fireEvent.change(x, { target: { value: "105" } });
  fireEvent.click(button("Source"));
  expect(source().value).toContain("at=105,");
  fireEvent.keyDown(source(), { key: "z", metaKey: true });
  await waitFor(() => expect(source().value).not.toContain("at=105,"));
  expect(source().value).toContain("template=ellipse");
  fireEvent.click(button("Music"));
  expect(screen.queryByLabelText("Video workspace")).toBeNull();
  expect(tauri.calls("video_release")).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: "Video" }));
  fireEvent.click(button("Source"));
  expect(source().value).toContain("template=ellipse");
});

it("imports relative to the original drawing, steps the song clock and keeps a valid frame during failed edits", async () => {
  await openWorkspace();
  fireEvent.click(button("Open…"));
  await screen.findByText("title.strok");
  const disc = await screen.findByRole("button", { name: "Select disc on stage" });
  const prepare = tauri.calls("video_prepare").slice(-1)[0];
  expect(prepare?.[1]).toMatchObject({ drawing: { path: "/film/title.strok", source: title } });
  fireEvent.pointerDown(disc, { pointerId: 2, clientX: 25, clientY: 45, button: 0 });
  fireEvent.pointerUp(disc, { pointerId: 2, clientX: 40, clientY: 70, button: 0 });
  fireEvent.click(button("Source"));
  expect(source().value).toContain("at=60,130");
  fireEvent.click(button("Next frame"));
  await waitFor(() => expect(tauri.calls("transport_seek").slice(-1)[0]?.[1]).toMatchObject({ beat: 2 / 30 }));
  await waitFor(() => expect(button("PNG").hasAttribute("disabled")).toBe(false));
  fireEvent.click(button("PNG"));
  await waitFor(() => expect(tauri.calls("video_still")).toHaveLength(1));
  expect(tauri.calls("video_still")[0]?.[1]).toMatchObject({ path: "/film/frame.png", time: 1 / 30 });
  fireEvent.input(source(), { target: { value: "bad input" } });
  await screen.findByText(/Expected a drawing/);
  expect(screen.getByAltText("Strøk preview").getAttribute("src")).toMatch(/^blob:frame-/);
  expect(button("Export MP4").hasAttribute("disabled")).toBe(true);
  fireEvent.input(source(), { target: { value: title } });
  await waitFor(() => expect(button("Export MP4").hasAttribute("disabled")).toBe(false));
});

it("prepares a picture again when the song it follows changes, and leaves the others alone", async () => {
  const prepared = () => tauri.calls("video_prepare").map(([, args]) => args as { drawing: { source: string }; session: Session });
  const settled = () => new Promise((resolve) => setTimeout(resolve, 200));
  tauri.respond("video_prepare", ({ drawing }: { drawing: { source: string } }) => ({
    id: prepared().length,
    info: { width: 1280, height: 720, duration: 12, fps: 30, shots: [], has_audio: false, follows_song: drawing.source.includes("$audio_rms") },
  }));
  const timing: SongTiming = { bpm: 120, time_signature: [4, 4], tempo_changes: [] };
  const song = (title: string) => ({ ...timing, tracks: [], title }) as unknown as Session;
  const [session, change] = createSignal(song("One"));
  const [video, draw] = createSignal({ source: title });
  render(() => (
    <VideoWorkspace video={video()} session={session()} timing={timing} beat={0} playing={false} projectPath={null}
      seek={() => {}} stop={() => {}} change={() => {}} notify={() => {}} close={() => {}} />
  ));
  await screen.findByAltText("Strøk preview");
  expect(prepared().map((p) => p.session.title)).toEqual(["One"]);
  change(song("Two"));
  await settled();
  expect(prepared()).toHaveLength(1);

  draw({ source: title.replace("96x96", "(96*$audio_rms)x96") });
  await waitFor(() => expect(prepared().map((p) => p.session.title)).toEqual(["One", "Two"]));
  await settled();
  expect(prepared()).toHaveLength(2);
  change(song("Three"));
  await waitFor(() => expect(prepared().map((p) => p.session.title)).toEqual(["One", "Two", "Three"]));

  draw({ source: title });
  await waitFor(() => expect(prepared()).toHaveLength(4));
  await settled();
  change(song("Four"));
  await settled();
  expect(prepared()).toHaveLength(4);
});

it("says why a picture does not hear its song, and still shows it", async () => {
  const note = "The picture is shown as if the song was silent: could not listen to the song: bass: expected a value";
  tauri.respond("video_prepare", { id: 1, info: { width: 1280, height: 720, duration: 12, fps: 30, shots: [], has_audio: false, follows_song: true, note } });
  await openWorkspace();
  expect((await screen.findByRole("alert")).textContent).toContain("bass: expected a value");
  expect(screen.getByAltText("Strøk preview").getAttribute("src")).toMatch(/^blob:frame-/);
});

it("moves an animated object and its entire path together without changing timing or easing", () => {
  const text = title + "timeline duration=4s fps=30\n  0s..3s disc at 30,80 -> 52,60 ease=in\n";
  const model = parseVideoSource(text);
  const moved = moveLayer(text, model, model.layers[0]!, 10, -12);
  expect(moved).toContain("at=40,68 size=96x96");
  expect(moved).toContain("0s..3s disc at 40,68 -> 62,48 ease=in");
});

it("draws a room roughly while it plays, and clearer and clearer when it rests", async () => {
  tauri.respond("video_prepare", { id: 1, info: { width: 1280, height: 720, duration: 12, fps: 30, shots: [], has_audio: false, has_world: true } });
  await openWorkspace();
  const frames = () => tauri.calls("video_frame").map(([, args]) => args as { time: number; width: number; quality: number });
  await waitFor(() => expect(frames().map((f) => f.quality)).toEqual([0.03, 0.2, 1]));
  // The layers do not depend on the light.
  expect(tauri.calls("video_layers")).toHaveLength(1);
  fireEvent.click(button("Next frame"));
  await waitFor(() => expect(frames().slice(3).map((f) => f.quality)).toEqual([0.03, 0.2, 1]));
  expect(new Set(frames().slice(3).map((f) => f.time))).toEqual(new Set([1 / 30]));
});
