// What the window shows at a given width. The transport bar drops its less
// important items first, and the right dock sits beside the song while the
// window is wide enough, under it when it is not.

import { createSignal, onCleanup, type Accessor } from "solid-js";

/** The smallest window the desktop app allows. Keep it equal to `minWidth`
 *  and `minHeight` in `src-tauri/tauri.conf.json`. */
export const MIN_WINDOW_WIDTH = 960;
export const MIN_WINDOW_HEIGHT = 600;

/** Which transport bar items fit in a window `width` pixels wide. */
export interface TransportItems {
  /** The song length after the position: "/ 16 bars". */
  songLength: boolean;
  /** One dot per beat, lit on the playing beat. */
  beatDots: boolean;
  /** The master level meter. */
  meter: boolean;
  /** The loudness number beside the meter. */
  loudness: boolean;
  /** The "Check" button that opens the Mix check. */
  mixCheck: boolean;
}

export function transportItems(width: number): TransportItems {
  return {
    songLength: width >= 760,
    beatDots: width >= 1000,
    meter: width >= 800,
    loudness: width >= 940,
    mixCheck: width >= 820,
  };
}

/** Where the right dock sits and how wide it is beside the song. */
export type RightDockLayout = { side: true; width: number } | { side: false };

/** The dock takes about a third of the window beside the song, between 280
 *  and 380 pixels. In a window narrower than the desktop minimum it moves
 *  under the song, so the song keeps the full width. */
export function rightDockLayout(width: number): RightDockLayout {
  if (width < MIN_WINDOW_WIDTH) return { side: false };
  return { side: true, width: Math.round(Math.min(380, Math.max(280, width * 0.3))) };
}

/** The window width in CSS pixels. It follows a resize. */
export function createWindowWidth(): Accessor<number> {
  const [width, setWidth] = createSignal(window.innerWidth);
  const onResize = () => setWidth(window.innerWidth);
  window.addEventListener("resize", onResize);
  onCleanup(() => window.removeEventListener("resize", onResize));
  return width;
}
