import { failureReason } from "./failureReason";
import { invoke as tauriInvoke } from "@tauri-apps/api/core";

import type { Session } from "./types";
import { showToast } from "./toasts";

/** A voice's sounding parameters. A bare number is shorthand for a centred
 * voice at that velocity; the object form also carries per-note pan. */
export type VoiceParams = number | { velocity: number; pan?: number };
export type PreviewContent = "notes" | "audio" | "phrase";

type Invoke = <T>(command: string, args?: Record<string, unknown>) => Promise<T>;

export interface TrackPreview {
  /** Compile and publish the selected track's exact native synth, inserts,
   * sends, buses, and master path. Calls are generation-safe: a late compile
   * can never replace a newer selection. Resolves `true` only when this exact
   * request owns the ready graph; superseded/failed requests resolve `false`. */
  setTrack(
    session: Session,
    trackId: number,
    content?: PreviewContent,
    startBeat?: number,
  ): Promise<boolean>;
  /** Reconcile the complete pitch → voice-parameter set at the next native
   * audio block boundary. */
  setSounding(active: ReadonlyMap<number, VoiceParams>): void;
  /** Apply a signed semitone bend to this preview client's live voices. */
  setBend(semitones: number): void;
  /** Release every sounding voice while preserving the prepared graph. */
  stopAll(): void;
  /** Release every sounding voice and drop a preparation still in flight, so
   * a late graph never starts to sound. The next `setTrack` prepares again. */
  cancel(): void;
  /** Release voices and retire this client's native graph. */
  dispose(): void;
}

/** Turn a native preview failure into a sentence a musician can act on.
 * Callers log the raw error, so the backend detail is not lost. */
export function previewErrorMessage(error: unknown, trackName: string | undefined): string {
  const raw = error instanceof Error ? error.message : String(error);
  if (raw.startsWith("preview compile:")) {
    return trackName
      ? `Couldn't build the sound for ${trackName}. Check its source.`
      : "Couldn't build this sound. Check its source.";
  }
  const subject = trackName ?? "This sound";
  if (raw.includes("no playable notes or audio")) return `${subject} has nothing to play.`;
  if (raw.includes("no playable region") || raw.includes("no audible audio region")) {
    return `${subject} has no audio to play.`;
  }
  if (raw.startsWith("preview command queue:")) return "The audio engine is busy. Try again.";
  return `Couldn't play ${trackName ?? "this sound"}.${failureReason(error)}`;
}

let nextClientId = 1;
const REPREPARE_DEBOUNCE_MS = 50;

function asNativeNotes(active: ReadonlyMap<number, VoiceParams>) {
  return [...active].map(([pitch, params]) => ({
    pitch,
    velocity: typeof params === "number" ? params : params.velocity,
    pan: typeof params === "number" ? 0 : (params.pan ?? 0),
  }));
}

/** Mirror the backend preview isolation closely enough to ignore arrangement
 * note edits while still invalidating every sound/routing field. Clip payloads
 * only matter for the MIDI-vs-audio-track eligibility check. */
function preparationKey(
  session: Session,
  trackId: number,
  content: PreviewContent,
): string {
  if (content !== "notes") {
    // Audio regions autoplay when their graph is published. They must prepare
    // again even for the same candidate after Cancel or natural completion.
    return `${content}:${trackId}:${JSON.stringify(session)}`;
  }
  const soundSession = {
    ...session,
    tracks: session.tracks.map((track) => ({
      ...track,
      clips: track.clips.map((clip) => ({ audio: clip.audio != null })),
    })),
    patterns: [],
    sections: [],
    tempo_changes: [],
    markers: [],
    loop_region: null,
  };
  return `notes:${trackId}:${JSON.stringify(soundSession)}`;
}

/**
 * Control-only frontend for the native track-preview engine.
 *
 * There is intentionally no Web Audio fallback here. A fallback oscillator is
 * precisely what made piano-roll audition disagree with playback. If native
 * preparation fails, the preview is silent and the error is reported rather
 * than substituting a different instrument or dropping effects.
 *
 * `invokeImpl` is injectable so the ordering and stale-generation contract can
 * be tested without a Tauri runtime.
 */
export function createTrackPreview(invokeImpl: Invoke = tauriInvoke): TrackPreview {
  const clientId = nextClientId++;
  let generation = 0;
  let readyGeneration = 0;
  let disposed = false;
  let currentKey = "";
  let sounding = new Map<number, VoiceParams>();
  let bend = 0;
  let prepareTimer: ReturnType<typeof setTimeout> | undefined;
  let currentReady = Promise.resolve(false);
  let resolveCurrentReady: ((ready: boolean) => void) | undefined;

  function report(command: string, error: unknown, trackName?: string) {
    console.error(`native track preview ${command} failed`, error);
    if (command === "preview_prepare") {
      showToast(previewErrorMessage(error, trackName), "error");
    }
  }

  function send(command: string, args: Record<string, unknown>) {
    void invokeImpl<void>(command, args).catch((error) => report(command, error));
  }

  function sendState(targetGeneration: number) {
    if (disposed || readyGeneration !== targetGeneration) return;
    send("preview_set_bend", {
      clientId,
      generation: targetGeneration,
      semitones: bend,
    });
    send("preview_set_sounding", {
      clientId,
      generation: targetGeneration,
      notes: asNativeNotes(sounding),
    });
  }

  function prepare(
    session: Session,
    trackId: number,
    content: PreviewContent,
    requestedGeneration: number,
    startBeat: number,
    resolveReady: (ready: boolean) => void,
  ) {
    prepareTimer = undefined;
    void invokeImpl<void>("preview_prepare", {
      session,
      trackId,
      content,
      startBeat,
      clientId,
      generation: requestedGeneration,
    })
      .then(() => {
        if (disposed || generation !== requestedGeneration) {
          resolveReady(false);
          return;
        }
        readyGeneration = requestedGeneration;
        sendState(requestedGeneration);
        resolveReady(true);
        if (resolveCurrentReady === resolveReady) resolveCurrentReady = undefined;
      })
      .catch((error) => {
        report("preview_prepare", error, session.tracks.find(({ id }) => id === trackId)?.name);
        if (!disposed && generation === requestedGeneration) currentKey = "";
        resolveReady(false);
        if (resolveCurrentReady === resolveReady) resolveCurrentReady = undefined;
      });
  }

  return {
    setTrack(session, trackId, content = "notes", startBeat = 0) {
      if (disposed) return Promise.resolve(false);
      // Session JSON is the authoritative preparation input. Avoid recompiling
      // when reactive effects run with identical data, while still rebuilding
      // for any routing/plugin/effect edit that can change audible output.
      const key = preparationKey(session, trackId, content);
      if (content === "notes" && key === currentKey) return currentReady;
      currentKey = key;
      resolveCurrentReady?.(false);
      const previousGeneration = generation;
      const requestedGeneration = ++generation;
      // Invalidate an in-flight native graph immediately. Compilation may stay
      // debounced, but an autoplaying audio region must never publish during
      // that debounce after the user has already selected another candidate.
      send("preview_prepare_requested", {
        clientId,
        generation: requestedGeneration,
      });
      let resolveReady!: (ready: boolean) => void;
      currentReady = new Promise<boolean>((resolve) => {
        resolveReady = resolve;
        resolveCurrentReady = resolve;
      });
      if (previousGeneration > 0 && readyGeneration === previousGeneration) {
        send("preview_stop_all", { clientId, generation: previousGeneration });
      }
      readyGeneration = 0;
      if (prepareTimer !== undefined) clearTimeout(prepareTimer);
      if (previousGeneration === 0) {
        prepare(session, trackId, content, requestedGeneration, startBeat, resolveReady);
      } else {
        prepareTimer = setTimeout(
          () =>
            prepare(
              session,
              trackId,
              content,
              requestedGeneration,
              startBeat,
              resolveReady,
            ),
          REPREPARE_DEBOUNCE_MS,
        );
      }
      return currentReady;
    },

    setSounding(active) {
      if (disposed) return;
      sounding = new Map(active);
      if (readyGeneration === generation) {
        send("preview_set_sounding", {
          clientId,
          generation,
          notes: asNativeNotes(sounding),
        });
      }
    },

    setBend(semitones) {
      if (disposed || !Number.isFinite(semitones)) return;
      bend = semitones;
      if (readyGeneration === generation) {
        send("preview_set_bend", { clientId, generation, semitones });
      }
    },

    stopAll() {
      sounding.clear();
      if (!disposed && readyGeneration === generation) {
        send("preview_stop_all", { clientId, generation });
      }
    },

    cancel() {
      if (disposed) return;
      sounding.clear();
      if (readyGeneration === generation) {
        if (generation > 0) send("preview_stop_all", { clientId, generation });
        return;
      }
      // The engine retires a prepared graph whose generation is older than
      // the newest one requested for this client.
      if (prepareTimer !== undefined) clearTimeout(prepareTimer);
      prepareTimer = undefined;
      const cancelled = ++generation;
      currentKey = "";
      resolveCurrentReady?.(false);
      resolveCurrentReady = undefined;
      currentReady = Promise.resolve(false);
      send("preview_prepare_requested", { clientId, generation: cancelled });
    },

    dispose() {
      if (disposed) return;
      disposed = true;
      if (prepareTimer !== undefined) clearTimeout(prepareTimer);
      resolveCurrentReady?.(false);
      resolveCurrentReady = undefined;
      sounding.clear();
      send("preview_dispose", { clientId, generation });
    },
  };
}
