import { describe, expect, it } from "vitest";
import { MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH, rightDockLayout, transportItems } from "./windowLayout";
import tauriConfig from "../src-tauri/tauri.conf.json";

describe("window layout", () => {
  it("keeps the desktop minimum window size the same as the app config", () => {
    const window = tauriConfig.app.windows[0]!;
    expect(window.minWidth).toBe(MIN_WINDOW_WIDTH);
    expect(window.minHeight).toBe(MIN_WINDOW_HEIGHT);
  });

  it("shows every transport item at the minimum window width but the beat dots", () => {
    expect(transportItems(MIN_WINDOW_WIDTH)).toEqual({ songLength: true, beatDots: false, meter: true, loudness: true, mixCheck: true });
    expect(transportItems(1100).beatDots).toBe(true);
  });

  it("drops the loudness number first, then the Check button and the meter, and the song length last", () => {
    expect(transportItems(860)).toEqual({ songLength: true, beatDots: false, meter: true, loudness: false, mixCheck: true });
    expect(transportItems(810)).toMatchObject({ meter: true, mixCheck: false });
    expect(transportItems(780)).toMatchObject({ songLength: true, meter: false });
    expect(transportItems(700).songLength).toBe(false);
  });

  it("puts the right dock beside the song at a third of the window, between 280 and 380 pixels", () => {
    expect(rightDockLayout(960)).toEqual({ side: true, width: 288 });
    expect(rightDockLayout(1100)).toEqual({ side: true, width: 330 });
    expect(rightDockLayout(1600)).toEqual({ side: true, width: 380 });
  });

  it("leaves the song at least two thirds of the window at the minimum width", () => {
    const dock = rightDockLayout(MIN_WINDOW_WIDTH);
    expect(dock.side && MIN_WINDOW_WIDTH - dock.width).toBeGreaterThanOrEqual(640);
  });

  it("puts the right dock under the song in a window narrower than the minimum", () => {
    expect(rightDockLayout(860)).toEqual({ side: false });
  });
});
