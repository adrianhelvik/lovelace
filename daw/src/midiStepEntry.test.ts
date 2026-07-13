import { describe, expect, it } from "vitest";
import {
  createStepEntryState,
  stepBack,
  stepNoteOff,
  stepNoteOn,
  stepRest,
} from "./midiStepEntry";

const GRID = 4; // 1/16 grid → cell = 0.25 beat

describe("stepNoteOn", () => {
  it("writes a one-cell note at the cursor and holds the pitch", () => {
    const s0 = createStepEntryState(0);
    const { state, write } = stepNoteOn(s0, 60, 0.8, GRID);
    expect(write).toEqual({ pitch: 60, startBeats: 0, lengthBeats: 0.25, velocity: 0.8 });
    expect(state.held).toEqual([60]);
    expect(state.cursorBeat).toBe(0);
  });

  it("length tracks the grid denominator", () => {
    const { write } = stepNoteOn(createStepEntryState(0), 60, 0.5, 1);
    expect(write?.lengthBeats).toBe(1); // 1/4 grid → a whole beat
  });

  it("clamps velocity to 0..1", () => {
    expect(stepNoteOn(createStepEntryState(0), 60, 2, GRID).write?.velocity).toBe(1);
    expect(stepNoteOn(createStepEntryState(0), 60, -1, GRID).write?.velocity).toBe(0);
  });

  it("ignores an autorepeat of an already-held pitch (no duplicate)", () => {
    const a = stepNoteOn(createStepEntryState(0), 60, 0.8, GRID);
    const b = stepNoteOn(a.state, 60, 0.8, GRID);
    expect(b.write).toBeNull();
    expect(b.state.held).toEqual([60]);
  });
});

describe("stepNoteOff / advance", () => {
  it("advances one cell when the last held key lifts", () => {
    const a = stepNoteOn(createStepEntryState(0), 60, 0.8, GRID);
    const off = stepNoteOff(a.state, 60, GRID);
    expect(off.advanced).toBe(true);
    expect(off.state.cursorBeat).toBe(0.25);
    expect(off.state.held).toEqual([]);
  });

  it("does not advance until every chord key releases (overlap = one chord)", () => {
    let r = stepNoteOn(createStepEntryState(0), 60, 0.8, GRID); // C
    r = stepNoteOn(r.state, 64, 0.8, GRID); // E, C still down
    r = stepNoteOn(r.state, 67, 0.8, GRID); // G
    expect(r.state.cursorBeat).toBe(0);
    let off = stepNoteOff(r.state, 60, GRID); // release C
    expect(off.advanced).toBe(false);
    off = stepNoteOff(off.state, 64, GRID); // release E
    expect(off.advanced).toBe(false);
    off = stepNoteOff(off.state, 67, GRID); // release G — last key
    expect(off.advanced).toBe(true);
    expect(off.state.cursorBeat).toBe(0.25);
  });

  it("writes every chord note at the same cursor beat", () => {
    const c = stepNoteOn(createStepEntryState(1), 60, 0.8, GRID);
    const e = stepNoteOn(c.state, 64, 0.8, GRID);
    expect(c.write?.startBeats).toBe(1);
    expect(e.write?.startBeats).toBe(1);
  });

  it("is a no-op when releasing a pitch that was never held", () => {
    const off = stepNoteOff(createStepEntryState(0.5), 60, GRID);
    expect(off.advanced).toBe(false);
    expect(off.state.cursorBeat).toBe(0.5);
  });
});

describe("stepRest", () => {
  it("advances one cell without writing", () => {
    const s = stepRest(createStepEntryState(0.5), GRID);
    expect(s.cursorBeat).toBe(0.75);
  });
});

describe("stepBack", () => {
  it("steps back one cell and reports the cell to clear", () => {
    const { state, removeBeat } = stepBack(createStepEntryState(0.5), GRID);
    expect(state.cursorBeat).toBe(0.25);
    expect(removeBeat).toBe(0.25);
    expect(state.held).toEqual([]);
  });

  it("never steps below zero", () => {
    const { state, removeBeat } = stepBack(createStepEntryState(0), GRID);
    expect(state.cursorBeat).toBe(0);
    expect(removeBeat).toBe(0);
  });
});

describe("a 4-step bassline with a chord and a rest", () => {
  it("lands notes at the expected beats", () => {
    const writes: Array<{ pitch: number; startBeats: number }> = [];
    let s = createStepEntryState(0);
    const on = (p: number) => {
      const r = stepNoteOn(s, p, 0.9, GRID);
      if (r.write) writes.push({ pitch: r.write.pitch, startBeats: r.write.startBeats });
      s = r.state;
    };
    const off = (p: number) => {
      s = stepNoteOff(s, p, GRID).state;
    };
    // step 0: single C2
    on(36); off(36);
    // step 1: rest
    s = stepRest(s, GRID);
    // step 2: a two-note chord C2+G2
    on(36); on(43); off(36); off(43);
    // step 3: single C2
    on(36); off(36);
    expect(writes).toEqual([
      { pitch: 36, startBeats: 0 },
      { pitch: 36, startBeats: 0.5 },
      { pitch: 43, startBeats: 0.5 },
      { pitch: 36, startBeats: 0.75 },
    ]);
  });
});
