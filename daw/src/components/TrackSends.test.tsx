// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import { closeContextMenu, contextMenu } from "../contextMenu";
import { SendBusActions } from "../sendBus";
import type { Bus, Track } from "../types";
import TrackSends from "./TrackSends";

afterEach(() => { closeContextMenu(); cleanup(); });

const verb: Bus = { id: 1, name: "verb", inputs: [], effects: [] };
const items = () => contextMenu()!.items.flatMap((item) => (item.type === "item" ? [item] : []));

function mount(track: Track, actions?: { sendToNewBus: (trackId: number, kind: "reverb" | "delay" | "empty") => void; beginGesture: () => void; endGesture: () => void }) {
  const onChangeSends = vi.fn(), onSendToNewBus = vi.fn();
  const panel = () => <TrackSends track={track} buses={[verb]} onChangeSends={onChangeSends} onSendToNewBus={onSendToNewBus} />;
  render(() => (actions ? <SendBusActions.Provider value={actions}>{panel()}</SendBusActions.Provider> : panel()));
  return { onChangeSends, onSendToNewBus };
}

describe("a track's sends", () => {
  it("shows each send's level as a slider with its value in dB", () => {
    mount({ id: 7, name: "Bass", instrument: "sine", clips: [], sends: [{ bus: "verb", gain_db: -12 }] });
    const slider = screen.getByRole("slider", { name: "Send level from Bass to verb" }) as HTMLInputElement;
    expect(Number(slider.value)).toBe(-12);
    expect(screen.getByRole("button", { name: "Send level from Bass to verb, in dB" }).textContent).toBe("−12.0");
  });

  it("sets the level with the slider, and sets −12 dB on a double-click", async () => {
    const { onChangeSends } = mount({ id: 7, name: "Bass", instrument: "sine", clips: [], sends: [{ bus: "verb", gain_db: 0 }] });
    const slider = screen.getByRole("slider", { name: "Send level from Bass to verb" });
    await fireEvent.input(slider, { target: { value: "-6" } });
    expect(onChangeSends).toHaveBeenLastCalledWith([{ bus: "verb", gain_db: -6, modified: true }]);
    await fireEvent.dblClick(slider);
    expect(onChangeSends).toHaveBeenLastCalledWith([{ bus: "verb", gain_db: -12, modified: true }]);
  });

  it("takes a typed level", async () => {
    const { onChangeSends } = mount({ id: 7, name: "Bass", instrument: "sine", clips: [], sends: [{ bus: "verb", gain_db: 0 }] });
    await fireEvent.click(screen.getByRole("button", { name: "Send level from Bass to verb, in dB" }));
    await Promise.resolve();
    const field = screen.getByRole("spinbutton", { name: "Send level from Bass to verb, in dB" });
    await fireEvent.input(field, { target: { value: "-9" } });
    await fireEvent.keyDown(field, { key: "Enter" });
    expect(onChangeSends).toHaveBeenLastCalledWith([{ bus: "verb", gain_db: -9, modified: true }]);
  });

  it("starts a send to an existing bus at −12 dB", async () => {
    const { onChangeSends } = mount({ id: 7, name: "Bass", instrument: "sine", clips: [] });
    await fireEvent.click(screen.getByRole("button", { name: "Add a send from Bass" }));
    items().find((item) => item.label === "verb")!.onSelect();
    expect(onChangeSends).toHaveBeenCalledWith([{ bus: "verb", gain_db: -12, modified: true }]);
  });

  it("offers a new reverb send, a new delay send and a new empty bus", async () => {
    const sendToNewBus = vi.fn();
    mount({ id: 7, name: "Bass", instrument: "sine", clips: [] }, { sendToNewBus, beginGesture: () => {}, endGesture: () => {} });
    await fireEvent.click(screen.getByRole("button", { name: "Add a send from Bass" }));
    expect(items().map((item) => item.label)).toEqual(["verb", "New reverb send", "New delay send", "New empty bus"]);
    items().find((item) => item.label === "New reverb send")!.onSelect();
    expect(sendToNewBus).toHaveBeenCalledWith(7, "reverb");
  });
});
