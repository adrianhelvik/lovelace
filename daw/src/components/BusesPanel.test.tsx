// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Session } from "../types";
import BusesPanel from "./BusesPanel";

const session: Session = {
  bpm: 120, time_signature: [4, 4],
  tracks: [{ id: 1, name: "Lead", instrument: "saw()", clips: [], sends: [{ bus: "verb" }] }],
  buses: [{ id: 1, name: "verb", inputs: [] }, { id: 2, name: "drums", inputs: [] }],
  ducks: [{ trigger: "t_1", target: "verb", amount_db: -4 }],
};

afterEach(cleanup);

function renderPanel() {
  const onRenameBus = vi.fn();
  const onChangeBuses = vi.fn();
  const onChangeMasterMix = vi.fn();
  render(() => (
    <BusesPanel session={session} onRenameBus={onRenameBus} onRemoveBus={vi.fn()} onChangeBuses={onChangeBuses} onChangeMasterMix={onChangeMasterMix}
      onEditBusFx={() => {}} onChangeTrackSends={() => {}} onChangeDucks={() => {}} onClose={() => {}} />
  ));
  const field = screen.getAllByDisplayValue("verb").find((el) => el.tagName === "INPUT" && (el as HTMLInputElement).type !== "hidden") as HTMLInputElement;
  return { onRenameBus, onChangeBuses, onChangeMasterMix, field };
}

describe("renaming a bus in the buses panel", () => {
  it("renames the bus in one edit that the sends and ducks follow", () => {
    const { onRenameBus, onChangeBuses, onChangeMasterMix, field } = renderPanel();
    fireEvent.change(field, { target: { value: " hall " } });
    expect(onRenameBus).toHaveBeenCalledWith(1, "hall");
    expect(onChangeBuses).not.toHaveBeenCalled();
    expect(onChangeMasterMix).not.toHaveBeenCalled();
  });

  it("keeps the old name when another bus has the new one", () => {
    const { onRenameBus, field } = renderPanel();
    fireEvent.change(field, { target: { value: "drums" } });
    expect(onRenameBus).not.toHaveBeenCalled();
    expect(field.value).toBe("verb");
  });
});

describe("closing the buses panel", () => {
  it("calls the close handler it has now, not the one it was mounted with", () => {
    const first = vi.fn();
    const second = vi.fn();
    const [onClose, setOnClose] = createSignal<() => void>(first);
    render(() => (
      <BusesPanel session={session} onRenameBus={vi.fn()} onRemoveBus={vi.fn()} onChangeBuses={vi.fn()} onChangeMasterMix={vi.fn()}
        onEditBusFx={() => {}} onChangeTrackSends={() => {}} onChangeDucks={() => {}} onClose={onClose()} />
    ));
    setOnClose(() => second);
    fireEvent.click(screen.getByTitle("close (Esc)"));
    expect(second).toHaveBeenCalledTimes(1);
    expect(first).not.toHaveBeenCalled();
  });
});
