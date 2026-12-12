import { invoke } from "@tauri-apps/api/core";
import { createEffect, createSignal, on, onCleanup } from "solid-js";
import { clampTime } from "./timelineHelpers";

interface Clock {
  duration: () => number;
  songTime: () => number;
  songPlaying: () => boolean;
  seekSong: (time: number) => void;
  stopSong: () => void;
  soundtrack: () => number | undefined;
  warn: (message: string) => void;
}

/** The song always takes precedence. Local playback can continue beyond
 * the last note, or follow a sequence's own rendered score. */
export function createPictureClock(props: Clock) {
  const [time, setTime] = createSignal(0);
  const [playing, setPlaying] = createSignal(false);
  let audio: HTMLAudioElement | undefined;
  let frame = 0;
  let generation = 0;

  function pause() {
    generation++;
    audio?.pause();
    cancelAnimationFrame(frame);
    setPlaying(false);
  }

  function releaseAudio() {
    pause();
    if (audio) URL.revokeObjectURL(audio.src);
    audio = undefined;
  }

  function seek(seconds: number) {
    pause();
    const next = clampTime(seconds, props.duration());
    setTime(next);
    props.seekSong(next);
  }

  createEffect(on(() => props.soundtrack(), releaseAudio, { defer: true }));
  createEffect(on([() => props.songTime(), () => props.songPlaying()], ([seconds, active]) => {
    if (active) pause();
    if (!playing()) setTime(clampTime(seconds, props.duration()));
  }));
  createEffect(on(() => props.duration(), (duration) => setTime((t) => clampTime(t, duration))));
  onCleanup(releaseAudio);

  async function togglePlayback() {
    if (props.songPlaying()) { props.stopSong(); return; }
    if (playing()) { pause(); return; }
    const start = time() >= props.duration() ? 0 : time();
    const id = props.soundtrack();
    const request = ++generation;
    setPlaying(true);
    setTime(start);
    try {
      if (id !== undefined) {
        if (!audio) {
          const data = await invoke<ArrayBuffer>("video_audio", { id });
          if (request !== generation) return;
          audio = new Audio(URL.createObjectURL(new Blob([data], { type: "audio/wav" })));
        }
        audio.currentTime = start;
        await audio.play();
        if (request !== generation) return;
      }
      let anchor = performance.now() - start * 1000;
      const tick = (now: number) => {
        if (request !== generation) return;
        if (audio && !audio.ended) anchor = now - audio.currentTime * 1000;
        const seconds = (now - anchor) / 1000;
        setTime(clampTime(seconds, props.duration()));
        if (seconds >= props.duration()) pause();
        else frame = requestAnimationFrame(tick);
      };
      frame = requestAnimationFrame(tick);
    } catch (e) {
      if (request === generation) {
        releaseAudio();
        props.warn(String(e));
      }
    }
  }

  return { time, seek, pause, togglePlayback, playing: () => props.songPlaying() || playing() };
}
