// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import type { SongDocument, Track } from "../types";
import SongRegion from "./SongRegion";
import { closeContextMenu, contextMenu } from "../contextMenu";
import { SONG_REGION_HEADER_HEIGHT, SONG_REGION_RULER_HEIGHT, songRegionClipY, songCardSnapBars, songRegionDropAtPoint, songRegionSize } from "./songRegionGeometry";

afterEach(cleanup);

function song(trackCount = 1, clipsPerTrack = 1): SongDocument {
  const tracks: Track[] = Array.from({ length: trackCount }, (_, trackIndex) => ({
    id: trackIndex + 1, name: `Track ${trackIndex + 1}`, instrument: "sine", clips: Array.from({ length: clipsPerTrack }, (_, clipIndex) => ({ id: trackIndex * 100 + clipIndex + 1, start_bars: clipIndex * 2, length_bars: 2, notes: [{ pitch: 60, start_beats: 0, length_beats: 1, velocity: 1 }] })),
  }));
  return { id: 1, name: "Song", canvas_position: { x: 20, y: 30 }, bpm: 120, time_signature: [4, 4], tracks };
}

describe("song region geometry", () => {
  it("fits every placement and the complete timeline", () => {
    const document = song(6, 9);
    const last = document.tracks[5]!.clips[8] as typeof document.tracks[5]["clips"][number] & { canvas_y?: number };
    last.canvas_y = 520;
    const size = songRegionSize(document);
    expect(size.width).toBeGreaterThanOrEqual(18 * 48 + 36);
    expect(size.height).toBeGreaterThanOrEqual(520 + 42 + SONG_REGION_HEADER_HEIGHT + SONG_REGION_RULER_HEIGHT);
    expect(songRegionClipY(last, 5)).toBe(520);
    last.canvas_y = -12;
    expect(songRegionClipY(last, 5)).toBe(0);
  });

  it("maps content coordinates to the nearest bar and a free vertical position", () => {
    const document = song();
    const rect = { left: 100, top: 200, width: 800, height: 240 };
    expect(songRegionDropAtPoint(rect, document, 100 + 18 + 48 * 2.3, 237)).toEqual({ startBars: 2, y: 37 });
    expect(songRegionDropAtPoint({ ...rect, width: 400, height: 120 }, document, 100 + (18 + 48 * 2.3) / 2, 218.5)).toEqual({ startBars: 2, y: 37 });
    expect(songRegionDropAtPoint(rect, document, 99, 237)).toBeUndefined();
    expect(songRegionDropAtPoint(rect, document, 150, 441)).toBeUndefined();
  });

  it("lands a drop one beat past a bar on that bar, and lets Shift place it freely", () => {
    const document = song();
    const rect = { left: 100, top: 200, width: 800, height: 240 };
    const oneBeatLate = 100 + 18 + 48 * 1.25;
    expect(songRegionDropAtPoint(rect, document, oneBeatLate, 237, songCardSnapBars(false))?.startBars).toBe(1);
    expect(songRegionDropAtPoint(rect, document, oneBeatLate, 237, songCardSnapBars(true))?.startBars).toBeCloseTo(1.25, 1);
  });
});

describe("SongRegion", () => {
  it("offers a sound picker when the first song has no instruments", () => {
    const onChooseSound = vi.fn();
    render(() => <SongRegion song={song(0, 0)} instruments={[]} onChooseSound={onChooseSound} />);

    fireEvent.click(screen.getByRole("button", { name: "Choose a sound" }));
    expect(onChooseSound).toHaveBeenCalledOnce();
  });

  it("offers to place the first sound when the song has no melodies", () => {
    const onPlaceSound = vi.fn();
    render(() => <SongRegion song={song(0, 0)} patterns={[]} instruments={[{ id: 7, name: "Electric Piano", expression: "sine()", kind: "melodic" }]} onPlaceSound={onPlaceSound} />);

    fireEvent.click(screen.getByRole("button", { name: "Start a phrase with Electric Piano" }));
    expect(onPlaceSound).toHaveBeenCalledWith(7);
    expect(screen.queryByRole("button", { name: "Choose a sound" })).toBeNull();
  });

  it("shows every track and placement, and exposes actions", () => {
    const document = song(6, 9);
    const onOpen = vi.fn();
    const onSelect = vi.fn();
    const onRepeatPlacement = vi.fn();
    const onPlacementPointerDown = vi.fn();
    const { container } = render(() => <SongRegion song={document} onOpen={onOpen} onSelect={onSelect} onRepeatPlacement={onRepeatPlacement} onPlacementPointerDown={onPlacementPointerDown} />);
    expect(container.querySelectorAll("[data-song-placement]")).toHaveLength(54);
    expect(container.querySelector('[data-song-miniature="1"]')).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Open advanced editor for Song" }));
    expect(onOpen).toHaveBeenCalledWith(1);
    fireEvent.click(container.querySelector("[data-song-title]")!);
    expect(onSelect).toHaveBeenCalledWith(1);
    fireEvent.click(screen.getAllByRole("button", { name: "Repeat Track 6" })[0]!);
    expect(onRepeatPlacement).toHaveBeenCalledWith({ songId: 1, trackId: 6, clipId: 501 });
  });

  it("draws every pass of a looping clip, with the repeats marked", () => {
    const document = song(1, 1);
    const clip = document.tracks[0]!.clips[0]!;
    Object.assign(clip, { length_bars: 4, loop: true, loop_unit_beats: 4 });
    const { container } = render(() => <SongRegion song={document} />);
    const placement = container.querySelector("[data-song-placement]")!;
    // One note per bar over four bars: the first pass and three repeats.
    expect(placement.querySelectorAll("span.rounded-sm")).toHaveLength(4);
    expect(placement.querySelectorAll("[data-repeat]")).toHaveLength(3);
    expect(placement.querySelectorAll("[data-loop-boundary]")).toHaveLength(3);
  });

  it("draws the notes of a clip that does not loop once", () => {
    const document = song(1, 1);
    Object.assign(document.tracks[0]!.clips[0]!, { length_bars: 4, loop: false });
    const { container } = render(() => <SongRegion song={document} />);
    const placement = container.querySelector("[data-song-placement]")!;
    expect(placement.querySelectorAll("span.rounded-sm")).toHaveLength(1);
    expect(placement.querySelectorAll("[data-loop-boundary]")).toHaveLength(0);
  });

  it("renames from the keyboard without opening the advanced editor", async () => {
    const onRename = vi.fn();
    const onOpen = vi.fn();
    render(() => <SongRegion song={song()} onRename={onRename} onOpen={onOpen} />);
    fireEvent.click(screen.getByRole("button", { name: "Rename song Song" }));
    const input = screen.getByRole<HTMLInputElement>("textbox", { name: "Rename song Song" });
    await Promise.resolve();
    expect(document.activeElement).toBe(input);
    fireEvent.input(input, { target: { value: "New song" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(onRename).toHaveBeenCalledWith(1, "New song");
    expect(onOpen).not.toHaveBeenCalled();
  });

  it("keeps the name of a one-bar clip in view, because its buttons float over it", () => {
    const document = song();
    document.tracks[0]!.clips[0]!.length_bars = 1;
    const { container } = render(() => <SongRegion song={document} onAuditionPlacement={() => {}} onRepeatPlacement={() => {}} />);
    const placement = container.querySelector<HTMLElement>("[data-song-placement]")!;
    const actions = placement.querySelector<HTMLElement>("[data-placement-actions]")!;
    expect(actions.classList.contains("absolute")).toBe(true);
    expect(actions.querySelectorAll("button")).toHaveLength(2);
    expect(placement.textContent).toContain("Track 1");
  });

  it("hides the sound name on a clip too narrow for both names", () => {
    const document = song();
    document.tracks[0]!.clips[0]!.length_bars = 1;
    document.tracks[0]!.clips[0]!.pattern_id = 1;
    const { container } = render(() => <SongRegion song={document} patterns={[{ id: 1, name: "Riff", notes: [], length_beats: 4, instrument_id: 3 }]}
      instruments={[{ id: 3, name: "Electric Piano", expression: "sine()", kind: "melodic" }]} />);
    const placement = container.querySelector<HTMLElement>("[data-song-placement]")!;
    expect(placement.textContent).toContain("Riff");
    expect(placement.textContent).not.toContain("Electric Piano");
  });
});

describe("SongRegion clip menu", () => {
  afterEach(() => closeContextMenu());
  const labels = () => contextMenu()!.items.flatMap((item) => item.type === "item" ? [item.label] : []);
  const entry = (label: string) => {
    const item = contextMenu()!.items.find((candidate) => candidate.type === "item" && candidate.label === label);
    if (item?.type !== "item") throw new Error(`${label} is missing`);
    return item;
  };

  it("gives a right-click on a clip a clip menu, not the song menu", () => {
    const handlers = { onEditPlacement: vi.fn(), onRepeatPlacement: vi.fn(), onDuplicatePlacement: vi.fn(), onMutePlacement: vi.fn(), onDeletePlacement: vi.fn() };
    const { container } = render(() => <SongRegion song={song(1, 1)} onOpen={vi.fn()} onDelete={vi.fn()} {...handlers} />);
    fireEvent.contextMenu(container.querySelector("[data-song-placement]")!);
    expect(labels()).toEqual(["Open", "Repeat", "Duplicate", "Mute", "Delete"]);
    const source = { songId: 1, trackId: 1, clipId: 1 };
    entry("Mute").onSelect();
    expect(handlers.onMutePlacement).toHaveBeenCalledWith(source, true);
    entry("Delete").onSelect();
    expect(handlers.onDeletePlacement).toHaveBeenCalledWith(source);
  });

  it("duplicates a focused clip with Cmd+D and deletes it with Delete", () => {
    const onDuplicatePlacement = vi.fn(), onDeletePlacement = vi.fn();
    const { container } = render(() => <SongRegion song={song(1, 1)} onDuplicatePlacement={onDuplicatePlacement} onDeletePlacement={onDeletePlacement} />);
    const clip = container.querySelector<HTMLElement>("[data-song-placement]")!;
    fireEvent.keyDown(clip, { key: "d", metaKey: true });
    expect(onDuplicatePlacement).toHaveBeenCalledWith({ songId: 1, trackId: 1, clipId: 1 });
    fireEvent.keyDown(clip, { key: "Delete" });
    expect(onDeletePlacement).toHaveBeenCalledWith({ songId: 1, trackId: 1, clipId: 1 });
  });
});

describe("the song card's ruler", () => {
  /** The ruler at its natural size: bar 0 starts 18 px in, 48 px per bar. */
  function ruler(props: { onSeek?: (songId: number, bars: number) => void; onSetLoop?: (songId: number, startBar: number, endBar: number) => void }) {
    const document = song(1, 1);
    render(() => <SongRegion song={document} {...props} />);
    const element = screen.getByRole("button", { name: "Seek in Song" });
    const width = songRegionSize(document).width;
    element.getBoundingClientRect = () => DOMRect.fromRect({ x: 0, y: 0, width, height: 20 });
    return element;
  }
  const xOfBar = (bar: number) => 18 + bar * 48;

  it("seeks on a click", () => {
    const onSeek = vi.fn();
    const onSetLoop = vi.fn();
    const element = ruler({ onSeek, onSetLoop });
    fireEvent.pointerDown(element, { button: 0, pointerId: 1, clientX: xOfBar(6) });
    fireEvent.pointerUp(window, { button: 0, pointerId: 1, clientX: xOfBar(6) });
    expect(onSeek).toHaveBeenCalledWith(1, 6);
    expect(onSetLoop).not.toHaveBeenCalled();
  });

  it("sets the loop on a drag, like the arrangement's ruler", () => {
    const onSeek = vi.fn();
    const onSetLoop = vi.fn();
    const element = ruler({ onSeek, onSetLoop });
    fireEvent.pointerDown(element, { button: 0, pointerId: 1, clientX: xOfBar(4.1) });
    fireEvent.pointerMove(window, { pointerId: 1, clientX: xOfBar(6) });
    fireEvent.pointerUp(window, { button: 0, pointerId: 1, clientX: xOfBar(7.9) });
    expect(onSetLoop).toHaveBeenCalledWith(1, 4, 8);
    expect(onSeek).not.toHaveBeenCalled();
  });

  it("shows the loop of the song", () => {
    const document = song(1, 1);
    const { container } = render(() => <SongRegion song={document} loop={{ startBar: 4, endBar: 8, enabled: true }} />);
    const band = container.querySelector<HTMLElement>("[data-song-loop]")!;
    expect(band.style.left).toBe(`${xOfBar(4)}px`);
    expect(band.style.width).toBe(`${4 * 48}px`);
  });
});
