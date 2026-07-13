import { describe, expect, it } from "vitest";
import {
  clampTypingOctave,
  isOctaveDownKey,
  isOctaveUpKey,
  isTypingNoteKey,
  pitchForTypingKey,
  TYPING_BASE_MIDI,
} from "./midiTyping";

describe("pitchForTypingKey", () => {
  it("maps the A row to the white keys from base C", () => {
    expect(pitchForTypingKey("a", 0)).toBe(TYPING_BASE_MIDI); // C
    expect(pitchForTypingKey("s", 0)).toBe(TYPING_BASE_MIDI + 2); // D
    expect(pitchForTypingKey("d", 0)).toBe(TYPING_BASE_MIDI + 4); // E
    expect(pitchForTypingKey("k", 0)).toBe(TYPING_BASE_MIDI + 12); // C up an octave
  });

  it("maps the W row to the black keys", () => {
    expect(pitchForTypingKey("w", 0)).toBe(TYPING_BASE_MIDI + 1); // C#
    expect(pitchForTypingKey("e", 0)).toBe(TYPING_BASE_MIDI + 3); // D#
    expect(pitchForTypingKey("t", 0)).toBe(TYPING_BASE_MIDI + 6); // F#
  });

  it("shifts by whole octaves", () => {
    expect(pitchForTypingKey("a", 1)).toBe(TYPING_BASE_MIDI + 12);
    expect(pitchForTypingKey("a", -1)).toBe(TYPING_BASE_MIDI - 12);
  });

  it("is case-insensitive (Shift/Caps don't break it)", () => {
    expect(pitchForTypingKey("A", 0)).toBe(pitchForTypingKey("a", 0));
  });

  it("returns null for non-layout keys", () => {
    expect(pitchForTypingKey("q", 0)).toBeNull();
    expect(pitchForTypingKey("1", 0)).toBeNull();
  });

  it("returns null for pitches driven off the MIDI range", () => {
    expect(pitchForTypingKey("a", 99)).toBeNull();
  });
});

describe("octave keys", () => {
  it("recognises Z and X", () => {
    expect(isOctaveDownKey("z")).toBe(true);
    expect(isOctaveDownKey("Z")).toBe(true);
    expect(isOctaveUpKey("x")).toBe(true);
    expect(isOctaveDownKey("x")).toBe(false);
  });

  it("clamps the octave travel", () => {
    expect(clampTypingOctave(99)).toBe(3);
    expect(clampTypingOctave(-99)).toBe(-3);
    expect(clampTypingOctave(1)).toBe(1);
  });
});

describe("isTypingNoteKey", () => {
  it("is true for note keys and false for octave / other keys", () => {
    expect(isTypingNoteKey("a")).toBe(true);
    expect(isTypingNoteKey("w")).toBe(true);
    expect(isTypingNoteKey("z")).toBe(false);
    expect(isTypingNoteKey("q")).toBe(false);
  });
});
