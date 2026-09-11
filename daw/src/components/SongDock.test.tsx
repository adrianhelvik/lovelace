// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Session } from "../types";
import { INSTRUMENT_ID_MIME, PHRASE_MIME } from "./PhraseCanvas";
import SongDock from "./SongDock";

afterEach(cleanup);

const session: Session = {
  bpm: 120,
  time_signature: [4, 4],
  title: "Night Drive",
  tracks: [{
    id: 1, name: "Lead", instrument: "sine(@pitch)",
    clips: [
      { id: 1, start_bars: 0, length_bars: 2, notes: [] },
      { id: 2, start_bars: 6, length_bars: 2, notes: [] },
    ],
  }],
};

function transfer(values: Record<string, string>): DataTransfer {
  return {
    types: Object.keys(values),
    getData: (type: string) => values[type] ?? "",
    dropEffect: "none",
  } as unknown as DataTransfer;
}

describe("SongDock", () => {
  it("summarizes and opens the existing song", () => {
    const open = vi.fn();
    const { container } = render(() => <SongDock session={session} onOpen={open} onPlacePhrase={vi.fn()} />);
    expect(screen.getByText("Song · Night Drive")).toBeTruthy();
    expect(screen.getByText("2 clips · 8 bars")).toBeTruthy();
    expect(container.querySelector("[data-song-drop]")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Open song Night Drive" }));
    expect(open).toHaveBeenCalledOnce();
  });

  it("places a dropped phrase", () => {
    const place = vi.fn();
    render(() => <SongDock session={session} onOpen={vi.fn()} onPlacePhrase={place} />);
    const button = screen.getByRole("button");
    fireEvent.drop(button, { dataTransfer: transfer({ [PHRASE_MIME]: "17" }) });
    expect(place).toHaveBeenCalledWith(17);
  });

  it("reports a dropped shared instrument without inventing placement behavior", () => {
    const dropInstrument = vi.fn();
    render(() => <SongDock session={{ ...session, title: undefined, tracks: [] }} onOpen={vi.fn()} onPlacePhrase={vi.fn()} onDropInstrument={dropInstrument} />);
    expect(screen.getByText("Song")).toBeTruthy();
    fireEvent.drop(screen.getByRole("button"), {
      dataTransfer: transfer({ [INSTRUMENT_ID_MIME]: "4", "application/x-lovelace-instrument": "saw(@pitch)" }),
    });
    expect(dropInstrument).toHaveBeenCalledWith({ id: 4, expression: "saw(@pitch)" });
  });
});
