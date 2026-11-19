import { describe, expect, it } from "vitest";

import type { RecordResult } from "./project";
import {
  attachRecoveredRecording,
  baseName,
  escapeAudioPath,
  recordedAudioExpr,
  recordedClip,
} from "./recordingClip";
import type { Session } from "./types";

function result(over: Partial<RecordResult> = {}): RecordResult {
  return {
    path: "/takes/recording-42.wav",
    sample_rate: 48000,
    channels: 1,
    duration_secs: 4,
    start_beat: 0,
    latency_hint_ms: 0,
    ...over,
  };
}

describe("escapeAudioPath", () => {
  it("escapes backslashes then quotes", () => {
    expect(escapeAudioPath(`C:\\a\\"b".wav`)).toBe(`C:\\\\a\\\\\\"b\\".wav`);
  });
  it("wraps into a file() expression", () => {
    expect(recordedAudioExpr("/x/y.wav")).toBe(`file("/x/y.wav")`);
  });
});

describe("baseName", () => {
  it("strips directory and extension", () => {
    expect(baseName("/takes/recording-42.wav")).toBe("recording-42");
    expect(baseName("C:\\takes\\vox.wav")).toBe("vox");
    expect(baseName("bare.wav")).toBe("bare");
  });
});

const steady = { bpm: 120, time_signature: [4, 4] as [number, number] };

describe("recordedClip placement", () => {
  it("places the clip at the recorded start beat, converted to bars", () => {
    // start_beat 8 at 4/4 → bar 2 (start_bars 2).
    const c = recordedClip(7, result({ start_beat: 8 }), steady);
    expect(c.start_bars).toBe(2);
    expect(c.id).toBe(7);
    expect(c.audio).toBe(`file("/takes/recording-42.wav")`);
  });

  it("sizes the clip to the recorded duration", () => {
    // 4s at 120 BPM (0.5 s/beat) = 8 beats = 2 bars in 4/4.
    const c = recordedClip(1, result({ duration_secs: 4 }), steady);
    expect(c.length_bars).toBeCloseTo(2, 6);
  });

  it("never produces a sub-quarter-bar clip for a tiny take", () => {
    const c = recordedClip(1, result({ duration_secs: 0.01 }), steady);
    expect(c.length_bars).toBe(0.25);
  });

  it("subtracts latency_hint_ms from the start when set (future hook)", () => {
    // 250 ms at 0.5 s/beat = 0.5 beat earlier. start_beat 8 → 7.5 beats →
    // 1.875 bars in 4/4.
    const c = recordedClip(1, result({ start_beat: 8, latency_hint_ms: 250 }), steady);
    expect(c.start_bars).toBeCloseTo(7.5 / 4, 6);
  });

  it("ends the clip where the take ends after a tempo change", () => {
    // 120 BPM until bar 2 (beat 8, 4 s in), then 60 BPM. A take from beat 4
    // (2 s) that lasts 4 s ends 6 s in, at beat 10.
    const slows = { ...steady, tempo_changes: [{ bar: 2, bpm: 60 }] };
    const c = recordedClip(1, result({ start_beat: 4, duration_secs: 4 }), slows);
    expect(c.start_bars).toBeCloseTo(1, 9);
    expect(c.length_bars).toBeCloseTo(6 / 4, 9);
  });

  it("clamps the start at bar 0 even if latency would push it negative", () => {
    const c = recordedClip(1, result({ start_beat: 0, latency_hint_ms: 500 }), steady);
    expect(c.start_bars).toBe(0);
  });
});

describe("recovered recording attachment", () => {
  const session: Session = {
    bpm: 120,
    time_signature: [4, 4],
    tracks: [
      { id: 3, name: "Vocal", instrument: "", clips: [] },
      { id: 4, name: "Keys", instrument: "sine(@pitch)", clips: [] },
    ],
  };

  it("places the take only on its journaled armed track", () => {
    const attached = attachRecoveredRecording(
      session,
      3,
      result({ path: "/takes/recovered.wav", start_beat: 4 }),
    );
    expect(attached?.clip.id).toBe(1);
    expect(attached?.session.tracks[0]?.clips[0]?.audio).toBe(
      `file("/takes/recovered.wav")`,
    );
    expect(attached?.session.tracks[1]?.clips).toEqual([]);
  });

  it("refuses to guess a destination when the target is missing", () => {
    expect(attachRecoveredRecording(session, 99, result())).toBeNull();
  });
});
