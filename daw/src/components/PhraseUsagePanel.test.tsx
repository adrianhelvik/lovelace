// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ProjectDocument } from "../types";
import PhraseUsagePanel from "./PhraseUsagePanel";

afterEach(cleanup);

const project: ProjectDocument = {
  schema_version: 2,
  patterns: [
    { id: 41, name: "Glass Steps", notes: [], length_beats: 4, instrument_id: 5 },
    { id: 42, name: "Glass Echo", notes: [], length_beats: 4, instrument_id: 5 },
  ],
  instruments: [{ id: 5, name: "Glass", expression: "sine(@pitch)", kind: "melodic" }], imports: [], graph_synths: [], next_song_id: 12,
  songs: [
    {
      id: 3, name: "Dawn", canvas_position: { x: 0, y: 0 }, bpm: 120,
      time_signature: [4, 4],
      tracks: [{ id: 8, name: "Lead", instrument: "sine(@pitch)", clips: [
        { id: 21, pattern_id: 41, start_bars: 0, length_bars: 1, notes: [] },
        { id: 22, pattern_id: 99, start_bars: 2, length_bars: 1, notes: [] },
      ] }],
    },
    {
      id: 9, name: "Night", canvas_position: { x: 100, y: 0 }, bpm: 98,
      time_signature: [4, 4],
      tracks: [{ id: 15, name: "Counterline", instrument: "saw(@pitch)", clips: [
        { id: 34, pattern_id: 41, start_bars: 3.5, length_bars: 1, notes: [] },
      ] }],
    },
  ],
};

function renderPanel(value = project) {
  const close = vi.fn();
  const open = vi.fn();
  const variation = vi.fn();
  const privateSound = vi.fn();
  const view = render(() => <PhraseUsagePanel
    project={value} phraseId={41} onClose={close}
    onOpenPlacement={open} onCreateVariation={variation} onMakeSoundPrivate={privateSound}
  />);
  return { ...view, close, open, variation, privateSound };
}

describe("PhraseUsagePanel", () => {
  it("lists linked placements across songs and opens their exact identities", async () => {
    const view = renderPanel();
    expect(screen.getByText("Used in 2 clips")).toBeTruthy();
    expect(screen.getByText("Every clip shares the notes. The sound is set separately.")).toBeTruthy();

    await fireEvent.click(screen.getByRole("button", { name: "Open Dawn, Lead, bar 1" }));
    expect(view.open).toHaveBeenCalledWith(3, 8, 21);
    await fireEvent.click(screen.getByRole("button", { name: "Open Night, Counterline, bar 4.5" }));
    expect(view.open).toHaveBeenCalledWith(9, 15, 34);
  });

  it("shows an honest empty state and creates a note-only variation explicitly", async () => {
    const empty = { ...project, songs: project.songs.map((song) => ({ ...song, tracks: [] })) };
    const view = renderPanel(empty);
    expect(screen.getByText("Used in 0 clips")).toBeTruthy();
    expect(screen.getByText("Not arranged yet")).toBeTruthy();
    const variation = screen.getByRole("button", { name: "Make variation" });
    expect(variation.title).toBe("Copy the notes into a new phrase. The sound stays shared.");
    await fireEvent.click(variation);
    expect(view.variation).toHaveBeenCalledWith(41);
    expect(view.open).not.toHaveBeenCalled();
    const sound = screen.getByRole("button", { name: "Make a private copy of the sound" });
    expect(sound.title).toBe("Copy the sound for this phrase. Every clip of the phrase keeps sharing it.");
    await fireEvent.click(sound);
    expect(view.privateSound).toHaveBeenCalledWith(41);
  });

  it("consumes outside pointer and matching click while only dismissing", () => {
    const outside = document.createElement("button");
    document.body.append(outside);
    const pointerAction = vi.fn();
    const clickAction = vi.fn();
    outside.addEventListener("pointerdown", pointerAction);
    outside.addEventListener("click", clickAction);
    const view = renderPanel();

    const pointer = new MouseEvent("pointerdown", { bubbles: true, cancelable: true });
    outside.dispatchEvent(pointer);
    outside.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
    expect(pointer.defaultPrevented).toBe(true);
    expect(pointerAction).not.toHaveBeenCalled();
    expect(clickAction).not.toHaveBeenCalled();
    expect(view.close).toHaveBeenCalledOnce();
    expect(view.open).not.toHaveBeenCalled();
    expect(view.variation).not.toHaveBeenCalled();
    outside.remove();
  });

  it("does not offer a redundant sound copy when this melody already owns it", () => {
    renderPanel({ ...project, patterns: [project.patterns[0]!] });
    expect(screen.queryByRole("button", { name: "Make a private copy of the sound" })).toBeNull();
  });

  it("consumes Escape without triggering a hidden action", () => {
    const downstream = vi.fn();
    window.addEventListener("keydown", downstream);
    const view = renderPanel();
    const escape = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
    window.dispatchEvent(escape);
    expect(escape.defaultPrevented).toBe(true);
    expect(downstream).not.toHaveBeenCalled();
    expect(view.close).toHaveBeenCalledOnce();
    expect(view.open).not.toHaveBeenCalled();
    expect(view.variation).not.toHaveBeenCalled();
    window.removeEventListener("keydown", downstream);
  });
});
