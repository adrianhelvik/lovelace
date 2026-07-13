// Pure step-entry state machine for the piano roll (sprint 589, "play it in").
//
// Step entry writes played notes/chords at a moving *step cursor* and advances
// the cursor one grid cell each time a chord finishes — the classic fast-scoring
// workflow (Logic/Cubase step input, FL's step sequencer). This module holds the
// timing-free logic so it's unit-tested in isolation; the roll wires the same
// three edges (note-on, note-off, rest/back) whether they arrive from a MIDI
// controller or from computer-keyboard musical typing.
//
// Two rules, chosen and documented per the sprint:
//   - **Chord grouping** is by physical overlap: every note whose key goes down
//     while another is still held joins one chord written at the same cursor
//     beat. The cursor advances only when the *last* key of the chord lifts.
//     This is the "notes overlapping in time = a chord" rule, and it needs no
//     clock — the held set is the whole story, which keeps it deterministic and
//     testable.
//   - **Length** of a stepped note is exactly one grid cell (1/gridDenom beats),
//     edge-to-edge with the next step. A step *is* a cell; this matches "each
//     step advancing by grid" and FL's step behaviour, rather than sprint-587
//     draw inheritance (which stays owned by the mouse-draw path).

/** A stepped note ready to append to the clip. Velocity is the model's 0..1
 *  unit (already converted from raw MIDI by the caller). */
export interface StepNoteWrite {
  pitch: number;
  startBeats: number;
  lengthBeats: number;
  velocity: number;
}

/** Step-entry state: where the next note lands, and which pitches of the
 *  in-progress chord are still physically held. Immutable — every transition
 *  returns a fresh state so the roll can drop it straight into a signal. */
export interface StepEntryState {
  /** Grid-aligned beat where the next played note is written. */
  readonly cursorBeat: number;
  /** Pitches whose key is currently down and belong to the current chord.
   *  When this empties, the cursor advances. */
  readonly held: readonly number[];
}

/** Fresh state with the cursor at `cursorBeat` (default 0) and no held keys. */
export function createStepEntryState(cursorBeat = 0): StepEntryState {
  return { cursorBeat: Math.max(0, cursorBeat), held: [] };
}

/** One grid cell in beats. */
function cellBeats(gridDenom: number): number {
  return 1 / Math.max(1, gridDenom);
}

/** Result of a note-on: the new state and the note to write (`null` when the
 *  pitch was already held — an autorepeat, which must not stack a duplicate). */
export interface StepOnResult {
  state: StepEntryState;
  write: StepNoteWrite | null;
}

/** Play a note in step mode: write it at the cursor (one cell long) and add its
 *  pitch to the current chord. A pitch already held re-strikes nothing (guards
 *  key-autorepeat). */
export function stepNoteOn(
  state: StepEntryState,
  pitch: number,
  velocity: number,
  gridDenom: number,
): StepOnResult {
  if (state.held.includes(pitch)) return { state, write: null };
  const write: StepNoteWrite = {
    pitch,
    startBeats: state.cursorBeat,
    lengthBeats: cellBeats(gridDenom),
    velocity: Math.max(0, Math.min(1, velocity)),
  };
  return { state: { ...state, held: [...state.held, pitch] }, write };
}

/** Result of a note-off: the new state and whether the cursor advanced (the
 *  last key of the chord lifted). */
export interface StepOffResult {
  state: StepEntryState;
  advanced: boolean;
}

/** Release a note in step mode. When it's the last held key of the chord, the
 *  cursor advances one grid cell. Releasing a pitch that isn't held (e.g. a key
 *  that was down before step mode engaged) is a no-op. */
export function stepNoteOff(
  state: StepEntryState,
  pitch: number,
  gridDenom: number,
): StepOffResult {
  if (!state.held.includes(pitch)) return { state, advanced: false };
  const held = state.held.filter((p) => p !== pitch);
  if (held.length > 0) return { state: { ...state, held }, advanced: false };
  return {
    state: { cursorBeat: state.cursorBeat + cellBeats(gridDenom), held },
    advanced: true,
  };
}

/** Insert a rest: advance the cursor one grid cell without writing a note. Any
 *  in-progress chord is left held (a rest between chords is the common case; the
 *  chord still closes on its own key-ups). */
export function stepRest(state: StepEntryState, gridDenom: number): StepEntryState {
  return { ...state, cursorBeat: state.cursorBeat + cellBeats(gridDenom) };
}

/** Result of a back-step: the new state and the beat of the cell we stepped
 *  back onto — the caller removes notes starting there (the just-entered step). */
export interface StepBackResult {
  state: StepEntryState;
  removeBeat: number;
}

/** Step the cursor back one grid cell (never below 0) and report the cell it
 *  landed on so the caller can delete the note(s) written there. Clears any
 *  in-progress chord so the next key-up doesn't advance across the gap. */
export function stepBack(state: StepEntryState, gridDenom: number): StepBackResult {
  const cursorBeat = Math.max(0, state.cursorBeat - cellBeats(gridDenom));
  return { state: { cursorBeat, held: [] }, removeBeat: cursorBeat };
}
