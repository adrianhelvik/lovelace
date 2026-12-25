import { invoke, isTauri } from "@tauri-apps/api/core";
import { createEffect, createMemo, createSignal, onCleanup, untrack, type Accessor } from "solid-js";
import type { Session, VideoDocument } from "../types";

export interface PreviewInfo {
  width: number;
  height: number;
  duration: number;
  fps: number;
  shots: { name: string; path: string; start: number; end: number }[];
  has_audio: boolean;
  /** The film has a room with depth, which takes a while to light. */
  has_world?: boolean;
  /** The picture moves with the sound of the song, and changes when it does. */
  follows_song?: boolean;
  /** Something to know about the picture, such as why the song is not heard. */
  note?: string;
  clock?: { bpm: number; beats_per_bar: number; changes: [number, number][]; sections?: [string, number][] };
}

export interface Drawing extends VideoDocument {
  duration: number;
  bpm: number;
  beatsPerBar: number;
  changes: [number, number][];
}

export interface LayerBounds {
  name: string;
  kind: string;
  bbox: [number, number, number, number] | null;
}

interface Prepared {
  id: number;
  info: PreviewInfo;
}

interface Frame {
  id: number;
  time: number;
  width: number;
  playing: boolean;
  /** Shares of the light to draw with, one after the other. */
  qualities: number[];
  draft?: string;
}

const MOVING = [0.03];
const RESTING = [0.03, 0.2, 1];

/** One render in flight, one replaceable request. Never queue a movie's
 * worth of frames when the renderer is slower than the audio callback. */
export function createVideoPreview(
  drawing: Accessor<Drawing>,
  song: Accessor<Session>,
  time: Accessor<number>,
  playing: Accessor<boolean>,
  width: Accessor<number>,
) {
  const [ready, setReady] = createSignal<Prepared>();
  const [image, setImage] = createSignal<string>();
  const [layers, setLayers] = createSignal<LayerBounds[]>([]);
  const [error, setError] = createSignal<string>();
  const [draft, setDraft] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);
  const [revision, refresh] = createSignal(0);
  let url: string | undefined;
  let pending: Frame | undefined;
  let rendering = false;
  let disposed = false;
  let generation = 0;
  const release = (id: number) => void invoke("video_release", { id }).catch(() => {
    // Closing the application can tear down IPC before the view unmounts.
  });

  // A new note changes nothing for a picture that does not listen.
  const heard = createMemo(() => ready()?.info.follows_song ? song() : undefined);
  let sent: { input: Drawing; again: number; session: Session } | undefined;

  createEffect(() => {
    const input = drawing();
    const again = revision();
    const listened = heard();
    const session = listened ?? untrack(song);
    // This also runs when it turns out that the picture listens, or stops to.
    if (sent?.input === input && sent.again === again && (!listened || listened === sent.session)) return;
    sent = { input, again, session };
    if (!isTauri()) {
      setError("Open the desktop app for live Strøk rendering and movie export.");
      return;
    }
    const edit = ++generation;
    setDraft(undefined);
    setBusy(true);
    setError(undefined);
    setLayers([]);
    pending = undefined;
    const timer = setTimeout(async () => {
      try {
        const next = await invoke<Prepared>("video_prepare", { drawing: input, session });
        if (edit === generation) setReady(next);
        else release(next.id);
      } catch (e) {
        if (edit === generation) setError(String(e));
      } finally {
        if (edit === generation) setBusy(false);
      }
    }, edit === 1 ? 0 : 145);
    onCleanup(() => clearTimeout(timer));
  });

  async function render() {
    rendering = true;
    while (pending && !disposed) {
      const frame = pending;
      const edit = generation;
      pending = undefined;
      for (const [step, quality] of frame.qualities.entries()) {
        // A room gets clearer for as long as nobody asks for another picture.
        if (step > 0 && (pending || edit !== generation || disposed)) break;
        try {
          const [pixels, bounds] = await Promise.all([
            invoke<ArrayBuffer>("video_frame", { id: frame.id, time: frame.time, width: frame.width, quality, draft: frame.draft }),
            step > 0 || frame.playing || frame.draft ? undefined : invoke<LayerBounds[]>("video_layers", { id: frame.id, time: frame.time }),
          ]);
          if (edit !== generation || disposed || (!frame.playing && !frame.draft && pending)) break;
          const previous = url;
          url = URL.createObjectURL(new Blob([pixels], { type: "image/png" }));
          setImage(url);
          if (step === 0 && !frame.draft) setLayers(bounds ?? []);
          setError(undefined);
          if (previous) URL.revokeObjectURL(previous);
        } catch (e) {
          if (edit === generation && !disposed && !frame.draft) setError(String(e));
          break;
        }
      }
    }
    rendering = false;
  }

  const frame = createMemo((): Frame | undefined => {
    const plan = ready();
    if (!plan || busy() || error()) return;
    const { duration, fps, has_world } = plan.info;
    const running = playing();
    const moving = running || !!draft();
    const most = !moving ? 1920 : has_world ? 640 : 864;
    const seconds = Math.min(duration, Math.max(0, time()));
    return {
      id: plan.id, playing: running, draft: draft(), width: Math.min(width(), most),
      qualities: !has_world ? [1] : moving ? MOVING : RESTING,
      time: running ? Math.floor(seconds * fps) / fps : seconds,
    };
  }, undefined, { equals: (a, b) => a?.id === b?.id && a?.time === b?.time && a?.width === b?.width && a?.playing === b?.playing && a?.draft === b?.draft });

  createEffect(() => {
    pending = frame();
    if (pending && !rendering) void render();
  });

  onCleanup(() => {
    disposed = true;
    generation++;
    if (url) URL.revokeObjectURL(url);
    const plan = ready();
    if (plan) release(plan.id);
  });
  return { image, layers, error, busy, ready, setDraft, reload: () => refresh((n) => n + 1) };
}
