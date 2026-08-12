import type { Note } from "./types";
import type { VoiceParams } from "./preview";

const MAX_PHRASE_NOTES = 64;
const MIN_NOTE_MS = 40;

interface TimedVoiceEvent {
  atMs: number;
  kind: "on" | "off";
  pitch: number;
  velocity: number;
  pan: number;
}

export interface PhraseAuditionScheduler {
  /** Play one bounded phrase and return its duration in milliseconds. */
  play(
    notes: readonly Note[],
    bpm: number,
    maxBeats: number,
    fallbackPitch?: number,
  ): number;
  stop(): void;
}

/** Drive the native live-note client as a short polyphonic phrase. Scheduling
 * starts only after the caller has awaited graph readiness; this layer owns
 * musical event ordering and cancellation, not audio compilation. */
export function createPhraseAuditionScheduler(
  setSounding: (voices: ReadonlyMap<number, VoiceParams>) => void,
): PhraseAuditionScheduler {
  let timers: Array<ReturnType<typeof setTimeout>> = [];
  const active = new Map<
    number,
    { count: number; velocity: number; pan: number }
  >();

  function publish() {
    setSounding(
      new Map(
        [...active].map(([pitch, voice]) => [
          pitch,
          { velocity: voice.velocity, pan: voice.pan },
        ]),
      ),
    );
  }

  function stop() {
    timers.forEach(clearTimeout);
    timers = [];
    if (active.size > 0) {
      active.clear();
      publish();
    }
  }

  function play(
    input: readonly Note[],
    bpm: number,
    maxBeats: number,
    fallbackPitch = 60,
  ): number {
    stop();
    const tempo = Number.isFinite(bpm) && bpm > 0 ? bpm : 120;
    const windowBeats =
      Number.isFinite(maxBeats) && maxBeats > 0 ? maxBeats : 4;
    const valid = input
      .filter(
        (note) =>
          !note.muted &&
          Number.isFinite(note.pitch) &&
          Number.isInteger(note.pitch) &&
          note.pitch >= 0 &&
          note.pitch <= 127 &&
          Number.isFinite(note.start_beats) &&
          Number.isFinite(note.length_beats) &&
          note.length_beats > 0,
      )
      .sort((left, right) => left.start_beats - right.start_beats)
      .slice(0, MAX_PHRASE_NOTES);
    const origin = valid[0]?.start_beats ?? 0;
    const notes = valid.filter(
      (note) => note.start_beats - origin < windowBeats,
    );
    if (notes.length === 0) {
      notes.push({
        pitch: fallbackPitch,
        start_beats: 0,
        length_beats: Math.min(2, windowBeats),
        velocity: 0.82,
      });
    }

    const millisPerBeat = 60_000 / tempo;
    const events: TimedVoiceEvent[] = [];
    for (const note of notes) {
      const startBeat = Math.max(0, note.start_beats - origin);
      const endBeat = Math.min(
        windowBeats,
        startBeat + note.length_beats,
      );
      const startMs = Math.round(startBeat * millisPerBeat);
      const endMs = Math.max(
        startMs + MIN_NOTE_MS,
        Math.round(endBeat * millisPerBeat),
      );
      const velocity = Number.isFinite(note.velocity)
        ? Math.max(0, Math.min(1, note.velocity))
        : 0.8;
      const notePan = note.attributes?.pan;
      const pan = Number.isFinite(notePan)
        ? Math.max(-1, Math.min(1, notePan!))
        : 0;
      events.push({
        atMs: startMs,
        kind: "on",
        pitch: note.pitch,
        velocity,
        pan,
      });
      events.push({
        atMs: endMs,
        kind: "off",
        pitch: note.pitch,
        velocity,
        pan,
      });
    }

    const grouped = new Map<number, TimedVoiceEvent[]>();
    for (const event of events) {
      const group = grouped.get(event.atMs) ?? [];
      group.push(event);
      grouped.set(event.atMs, group);
    }
    for (const [atMs, group] of [...grouped].sort(([a], [b]) => a - b)) {
      // Note-offs before note-ons at the same instant make repeated pitches
      // retrigger instead of remaining one continuous held voice.
      group.sort((left, right) =>
        left.kind === right.kind ? 0 : left.kind === "off" ? -1 : 1,
      );
      timers.push(
        setTimeout(() => {
          const apply = (kind: TimedVoiceEvent["kind"]) => {
            for (const event of group.filter(
              (candidate) => candidate.kind === kind,
            )) {
              const current = active.get(event.pitch);
              if (event.kind === "on") {
                active.set(event.pitch, {
                  count: (current?.count ?? 0) + 1,
                  velocity: event.velocity,
                  pan: event.pan,
                });
              } else if ((current?.count ?? 0) <= 1) {
                active.delete(event.pitch);
              } else {
                active.set(event.pitch, {
                  ...current!,
                  count: current!.count - 1,
                });
              }
            }
          };
          if (group.some((event) => event.kind === "off")) {
            apply("off");
            publish();
          }
          if (group.some((event) => event.kind === "on")) {
            apply("on");
            publish();
          }
        }, atMs),
      );
    }
    return Math.max(...events.map((event) => event.atMs));
  }

  return { play, stop };
}
