import { createSignal, onCleanup, onMount } from "solid-js";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import type { PlayState, Session, TransportStateEvent } from "./types";

export function samplesToBeats(
  samples: number,
  channels: number,
  sampleRate: number,
  bpm: number,
): number {
  if (channels === 0 || sampleRate === 0 || bpm === 0) return 0;
  const samplesPerBeat = sampleRate * (60 / bpm);
  return samples / channels / samplesPerBeat;
}

export function formatBBT(beats: number, beatsPerBar: number): string {
  const totalSubBeats = Math.floor(beats * 24);
  const totalBeats = Math.floor(totalSubBeats / 24);
  const tick = totalSubBeats % 24;
  const bar = Math.floor(totalBeats / beatsPerBar) + 1;
  const beat = (totalBeats % beatsPerBar) + 1;
  return `${bar}.${beat}.${String(tick).padStart(2, "0")}`;
}

export interface TransportApi {
  state: () => PlayState;
  positionSamples: () => number;
  totalSamples: () => number;
  sampleRate: () => number;
  channels: () => number;
  positionBeats: (bpm: number) => number;
  totalBeats: (bpm: number) => number;
  error: () => string | null;
  play: (session: Session) => Promise<void>;
  pause: () => Promise<void>;
  stop: () => Promise<void>;
  seek: (beat: number, bpm: number) => Promise<void>;
}

export function createTransport(): TransportApi {
  const [state, setState] = createSignal<PlayState>("stopped");
  const [positionSamples, setPositionSamples] = createSignal(0);
  const [totalSamples, setTotalSamples] = createSignal(0);
  const [sampleRate, setSampleRate] = createSignal(44100);
  const [channels, setChannels] = createSignal(2);
  const [error, setError] = createSignal<string | null>(null);

  let unlisten: Array<() => void> = [];

  onMount(async () => {
    const u1 = await listen<TransportStateEvent>("transport://state", (e) => {
      const p = e.payload;
      setState(p.state);
      setPositionSamples(p.position_samples);
      setTotalSamples(p.total_samples);
      setSampleRate(p.sample_rate);
      setChannels(p.channels);
    });
    const u2 = await listen<number>("transport://position", (e) => {
      setPositionSamples(e.payload);
    });
    const u3 = await listen<string>("transport://error", (e) => {
      setError(e.payload);
    });
    unlisten = [u1, u2, u3];
  });

  onCleanup(() => unlisten.forEach((fn) => fn()));

  return {
    state,
    positionSamples,
    totalSamples,
    sampleRate,
    channels,
    positionBeats: (bpm) =>
      samplesToBeats(positionSamples(), channels(), sampleRate(), bpm),
    totalBeats: (bpm) =>
      samplesToBeats(totalSamples(), channels(), sampleRate(), bpm),
    error,
    play: async (session) => {
      setError(null);
      try {
        await invoke("transport_play", { session });
      } catch (e) {
        setError(String(e));
      }
    },
    pause: async () => {
      try {
        await invoke("transport_pause");
      } catch (e) {
        setError(String(e));
      }
    },
    stop: async () => {
      try {
        await invoke("transport_stop");
      } catch (e) {
        setError(String(e));
      }
    },
    seek: async (beat, bpm) => {
      try {
        await invoke("transport_seek", { beat, bpm });
      } catch (e) {
        setError(String(e));
      }
    },
  };
}
