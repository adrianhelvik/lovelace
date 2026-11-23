import { describe, expect, it } from "vitest";
import type { Clip, EffectSpec, Note, Session, Track } from "./types";
import {
  applyTrackEffects,
  mapPreserving,
  notesDiffer,
  propagatePatternNotes,
  updateClipInSession,
} from "./sessionEdit";

function note(pitch: number, start: number): Note {
  return { pitch, start_beats: start, length_beats: 1, velocity: 0.8 };
}

function clip(id: number, patternId?: number): Clip {
  return {
    id,
    start_bars: 0,
    length_bars: 4,
    notes: [note(60, 0), note(64, 1)],
    ...(patternId != null ? { pattern_id: patternId } : {}),
  };
}

function track(id: number, clips: Clip[]): Track {
  return { id, name: `t${id}`, instrument: "sine(@pitch)", clips };
}

/** 8 tracks × 8 clips — the shape the DOM-churn measurement used. */
function session(): Session {
  return {
    bpm: 120,
    time_signature: [4, 4],
    tracks: Array.from({ length: 8 }, (_, ti) =>
      track(
        ti,
        Array.from({ length: 8 }, (_, ci) => clip(ti * 8 + ci)),
      ),
    ),
  };
}

describe("mapPreserving", () => {
  it("returns the input array itself when nothing changed", () => {
    const items = [{ v: 1 }, { v: 2 }];
    expect(mapPreserving(items, (x) => x)).toBe(items);
  });

  it("returns a new array but preserves untouched element identity", () => {
    const a = { v: 1 };
    const b = { v: 2 };
    const input = [a, b];
    const out = mapPreserving(input, (x) => (x === a ? { v: 9 } : x));
    expect(out).not.toBe(input);
    expect(out[0]).not.toBe(a);
    expect(out[1]).toBe(b); // untouched — identity preserved
  });
});

// ---------------------------------------------------------------------------
// The frozen known-bad specimen.
//
// Before sprint 594 these transforms spread EVERY track (`tracks.map(t => ({
// ...t }))`), so a one-clip edit produced 8 fresh track objects. SolidJS `<For>`
// reconciles by reference, so all 8 lanes — 6920 DOM elements — were torn down
// and rebuilt on every pointermove frame. These tests fail against that code.
// ---------------------------------------------------------------------------

describe("updateClipInSession preserves identity (regression: 100% DOM churn)", () => {
  it("leaves every track without the edited clip referentially identical", () => {
    const s = session();
    const edited = { ...s.tracks[3]!.clips[2]!, notes: [note(72, 0)] };
    const next = updateClipInSession(s, edited.id, edited);

    expect(next).not.toBe(s);
    expect(next.tracks[3]).not.toBe(s.tracks[3]); // the edited track changed
    for (const ti of [0, 1, 2, 4, 5, 6, 7]) {
      expect(next.tracks[ti]).toBe(s.tracks[ti]);
    }
  });

  it("leaves untouched clips within the edited track identical", () => {
    const s = session();
    const edited = { ...s.tracks[0]!.clips[5]!, notes: [note(72, 0)] };
    const next = updateClipInSession(s, edited.id, edited);

    expect(next.tracks[0]!.clips[5]).toBe(edited);
    for (const ci of [0, 1, 2, 3, 4, 6, 7]) {
      expect(next.tracks[0]!.clips[ci]).toBe(s.tracks[0]!.clips[ci]);
    }
  });

  it("recreates at most 1 of 8 tracks — the DOM-churn budget", () => {
    const s = session();
    const edited = { ...s.tracks[6]!.clips[0]!, notes: [note(72, 0)] };
    const next = updateClipInSession(s, edited.id, edited);

    const recreated = next.tracks.filter((t, i) => t !== s.tracks[i]).length;
    expect(recreated).toBe(1);
    expect(recreated / s.tracks.length).toBeLessThanOrEqual(0.15);
  });

  it("returns the session unchanged when no clip matches", () => {
    const s = session();
    expect(updateClipInSession(s, 9999, clip(9999))).toBe(s);
  });
});

describe("propagatePatternNotes preserves identity", () => {
  it("only rebuilds tracks holding a clip bound to the pattern", () => {
    const s: Session = {
      bpm: 120,
      time_signature: [4, 4],
      patterns: [{ id: 1, source_name: "p", length_beats: 16, notes: [note(60, 0)] }],
      tracks: [
        track(0, [clip(0, 1)]), // bound to pattern 1
        track(1, [clip(1)]), // unbound
        track(2, [clip(2)]), // unbound
      ],
    };
    const next = propagatePatternNotes(s, 1, [note(67, 0)]);

    expect(next.tracks[0]).not.toBe(s.tracks[0]);
    expect(next.tracks[1]).toBe(s.tracks[1]);
    expect(next.tracks[2]).toBe(s.tracks[2]);
    expect(next.patterns![0]?.notes).toEqual([note(67, 0)]);
    // The clip's denormalised cache is re-synced.
    expect(next.tracks[0]?.clips[0]?.notes).toEqual([note(67, 0)]);
  });
});

describe("applyTrackEffects preserves identity", () => {
  it("rebuilds only the target track when it has no shared chain", () => {
    const s = session();
    const next = applyTrackEffects(s, 4, [{ kind: "reverb", params: [0.3] }]);

    expect(next.tracks[4]).not.toBe(s.tracks[4]);
    for (const ti of [0, 1, 2, 3, 5, 6, 7]) {
      expect(next.tracks[ti]).toBe(s.tracks[ti]);
    }
  });

  it("writes an automated effect to the canonical shared chain and every linked cache", () => {
    const original: EffectSpec[] = [{ kind: "vibrato", params: [5, 0.002, 1] }];
    const automated: EffectSpec[] = [{
      kind: "vibrato",
      params: [5, 0.002, 1],
      param_automation: { 1: [{ beat: 0, value: 0 }, { beat: 16, value: 0.004 }] },
    }];
    const s: Session = {
      bpm: 120,
      time_signature: [4, 4],
      effect_chains: [{ id: 9, effects: original }],
      tracks: [
        { ...track(1, []), effect_chain_id: 9, effects: original },
        { ...track(2, []), effect_chain_id: 9, effects: original },
        { ...track(3, []), effects: [{ kind: "reverb", params: [0.4] }] },
      ],
    };

    const next = applyTrackEffects(s, 1, automated);

    expect(next.effect_chains?.[0]?.effects).toEqual(automated);
    expect(next.tracks[0]?.effects).toEqual(automated);
    expect(next.tracks[1]?.effects).toEqual(automated);
    expect(next.tracks[2]).toBe(s.tracks[2]);
  });
});

// ---------------------------------------------------------------------------
// notesDiffer — replaces a double JSON.stringify that cost 1.30 ms at 500 notes.
// ---------------------------------------------------------------------------

describe("notesDiffer", () => {
  it("is false for the identical array", () => {
    const a = [note(60, 0), note(64, 1)];
    expect(notesDiffer(a, a)).toBe(false);
  });

  it("is false for structurally equal but distinct arrays", () => {
    expect(notesDiffer([note(60, 0)], [note(60, 0)])).toBe(false);
  });

  it("detects a change in each musical field", () => {
    const base = note(60, 0);
    expect(notesDiffer([base], [{ ...base, pitch: 61 }])).toBe(true);
    expect(notesDiffer([base], [{ ...base, start_beats: 0.5 }])).toBe(true);
    expect(notesDiffer([base], [{ ...base, length_beats: 2 }])).toBe(true);
    expect(notesDiffer([base], [{ ...base, velocity: 0.4 }])).toBe(true);
    expect(notesDiffer([base], [{ ...base, muted: true }])).toBe(true);
  });

  it("detects length changes", () => {
    expect(notesDiffer([note(60, 0)], [])).toBe(true);
    expect(notesDiffer([note(60, 0)], [note(60, 0), note(64, 1)])).toBe(true);
  });

  it("treats absent muted and muted:false as the same", () => {
    const a = { ...note(60, 0) };
    const b = { ...note(60, 0), muted: false };
    expect(notesDiffer([a], [b])).toBe(false);
  });

  it("compares per-note attributes", () => {
    const a = { ...note(60, 0), attributes: { pan: 0.5 } };
    const b = { ...note(60, 0), attributes: { pan: 0.5 } };
    const c = { ...note(60, 0), attributes: { pan: -0.5 } };
    const d = { ...note(60, 0), attributes: { pan: 0.5, cutoff: 1 } };
    expect(notesDiffer([a], [b])).toBe(false);
    expect(notesDiffer([a], [c])).toBe(true);
    expect(notesDiffer([a], [d])).toBe(true);
  });

  it("detects a typed note-expression edit", () => {
    const a = note(60, 0);
    const b = {
      ...a,
      expression: { bend: { from: 0, to: 7, curve: "ease_in" as const } },
    };
    expect(notesDiffer([a], [b])).toBe(true);
    expect(notesDiffer([b], [{ ...b, expression: { ...b.expression } }])).toBe(false);
  });

  it("treats absent and empty attributes as the same", () => {
    const a = { ...note(60, 0) };
    const b = { ...note(60, 0), attributes: {} };
    expect(notesDiffer([a], [b])).toBe(false);
  });

  it("is insensitive to attribute key order (JSON.stringify was not)", () => {
    const a = { ...note(60, 0), attributes: { pan: 0.5, cutoff: 1 } };
    const b = { ...note(60, 0), attributes: { cutoff: 1, pan: 0.5 } };
    expect(notesDiffer([a], [b])).toBe(false);
  });

  it("stays under budget on a 500-note clip during a drag", () => {
    // The drag case: one note moved, 499 referentially shared. JSON.stringify
    // took ~1.30 ms here, blowing a third of a 16 ms frame on a comparison.
    // The threshold is deliberately loose (130x headroom over the measured
    // ~0.3 us) so this gates the algorithm, not the CI machine's mood. The
    // fastest of several batches after a warm-up is used, so a GC pause or a
    // busy machine during a parallel test run cannot fail it.
    const a: Note[] = Array.from({ length: 500 }, (_, i) => note(60 + (i % 12), i));
    const b = a.slice();
    b[250] = { ...b[250]!, pitch: 72 };

    for (let i = 0; i < 100; i++) notesDiffer(a, b);
    let perCall = Infinity;
    for (let batch = 0; batch < 5; batch++) {
      const t0 = performance.now();
      for (let i = 0; i < 100; i++) notesDiffer(a, b);
      perCall = Math.min(perCall, (performance.now() - t0) / 100);
    }

    expect(notesDiffer(a, b)).toBe(true);
    expect(perCall).toBeLessThan(0.1); // ms — was ~1.30 ms
  });
});
