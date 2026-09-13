// @vitest-environment jsdom
import { cleanup, render } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ProjectDocument, Session } from "../types";
import PhraseCanvas from "./PhraseCanvas";

afterEach(cleanup);

function pointer(type: string, x: number, y: number, options: { altKey?: boolean; shiftKey?: boolean } = {}) {
  const event = new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, clientX: x, clientY: y, ...options });
  Object.defineProperty(event, "pointerId", { value: 9 });
  return event;
}

function fixture() {
  const pattern = { id: 7, name: "Idea", notes: [], length_beats: 4, instrument_id: 2 };
  const clip = { id: 8, start_bars: 0, length_bars: 1, notes: [], pattern_id: 7 };
  const song = { id: 1, name: "Song", canvas_position: { x: 300, y: 40 }, bpm: 120, time_signature: [4, 4] as [number, number], tracks: [{ id: 4, name: "Track", instrument: "sine()", clips: [clip] }] };
  const project = { schema_version: 2, patterns: [pattern], instruments: [], imports: [], graph_synths: [], next_song_id: 2, songs: [song], loose_placements: [{ id: 20, clip: { ...clip, id: 21 }, beats_per_bar: 4, canvas_position: { x: 20, y: 30 } }] } as ProjectDocument;
  const session = { bpm: 120, time_signature: [4, 4], tracks: song.tracks, patterns: [pattern], instruments: [{ id: 2, name: "Sound", expression: "sine()", kind: "melodic" }] } as Session;
  const transfer = vi.fn();
  const props = { project, session, onTransferPlacement: transfer, onCreatePhrase: vi.fn(), onMovePhrase: vi.fn(), onEditPhrase: vi.fn(), onAuditionPhrase: vi.fn(), onAssignInstrument: vi.fn(), onPlacePhrase: vi.fn(), onDuplicatePhrase: vi.fn(), onMakeInstrumentPrivate: vi.fn(), onAddInstrument: vi.fn(), onEditInstrument: vi.fn() };
  const rendered = render(() => <PhraseCanvas {...props} />);
  const canvas = rendered.getByLabelText("Open phrase workspace") as HTMLElement;
  vi.spyOn(canvas, "getBoundingClientRect").mockReturnValue({ left: 0, top: 0, right: 1200, bottom: 700, width: 1200, height: 700, x: 0, y: 0, toJSON: () => ({}) });
  return { ...rendered, transfer, canvas };
}

describe("canvas occurrences", () => {
  it("renders persisted loose placements and full song regions, without cards for linked definitions", () => {
    const { container } = fixture();
    expect(container.querySelectorAll("[data-loose-placement]")).toHaveLength(1);
    expect(container.querySelectorAll("[data-song-placement]")).toHaveLength(1);
    expect(container.querySelectorAll(".canvas-song-region")).toHaveLength(1);
    expect(container.querySelectorAll("[data-relationship-phrase]")).toHaveLength(0);
  });

  it("moves a loose occurrence into a region atomically and cancels Escape without mutation", () => {
    const { container, transfer } = fixture();
    const loose = container.querySelector<HTMLElement>("[data-loose-placement]")!;
    const region = container.querySelector<HTMLElement>("[data-song-drop]")!;
    Object.defineProperty(document, "elementFromPoint", { configurable: true, value: () => region });
    loose.dispatchEvent(pointer("pointerdown", 30, 40));
    window.dispatchEvent(pointer("pointermove", 400, 150));
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    window.dispatchEvent(pointer("pointerup", 400, 150));
    expect(transfer).not.toHaveBeenCalled();
    loose.dispatchEvent(pointer("pointerdown", 30, 40, { altKey: true }));
    window.dispatchEvent(pointer("pointermove", 400, 150));
    window.dispatchEvent(pointer("pointerup", 400, 150));
    expect(transfer).toHaveBeenCalledTimes(1);
    expect(transfer.mock.calls[0][0]).toEqual({ kind: "loose", id: 20 });
    expect(transfer.mock.calls[0][1]).toMatchObject({ kind: "song", songId: 1 });
    expect(transfer.mock.calls[0][2]).toBe("copy");
  });
});
