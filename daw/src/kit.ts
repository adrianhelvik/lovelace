import presetLibrary from "./presets.json";
// A kit: a sound that holds pads. Each pad sits on a pitch and plays a sound
// of its own. The song text writes it as
//
//   kit {
//     C2: pad("Kick", kick(0.72)),
//     D2: pad("Snare", snare(0.58), level: -3db, pan: -0.2),
//   }
//
// This module reads that text into pads, changes pads, and writes it back.

export interface Pad {
  /** The note pitch that plays the pad (MIDI, C2 = 36). */
  pitch: number;
  /** The name of the pad's row, like "Kick". Empty when the pad has none. */
  name: string;
  /** What the pad plays, as song text, like `kick(0.72)`. */
  sound: string;
  /** The pad's level in dB. 0 is unity. */
  levelDb: number;
  /** -1 (left) to 1 (right). */
  pan: number;
  /** The pitch the pad's sound plays at, when it is not the pad's own. */
  note?: number;
}

export interface Kit {
  /** In pitch order. */
  pads: Pad[];
  /** Song text after the kit's closing brace, such as ` -> reverb(0.4)`:
   *  stages that run on the sum of the pads. */
  after?: string;
}

/** The lowest and highest row a pad can sit on: the rows of the note editor. */
export const PAD_PITCH_MIN = 12;
export const PAD_PITCH_MAX = 108;

const PITCH_CLASSES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/** The written name of a MIDI pitch, as the song text writes it: 36 is C2,
 *  42 is F#2. */
export function pitchName(pitch: number): string {
  return `${PITCH_CLASSES[((pitch % 12) + 12) % 12]}${Math.floor(pitch / 12) - 1}`;
}

const NOTE_STEPS: Record<string, number> = { C: 0, D: 2, E: 4, F: 5, G: 7, A: 9, B: 11 };

/** The MIDI pitch of `C2`, `F#2`, `Bb1` or `36`. */
function readPitch(text: string): number | null {
  const t = text.trim();
  if (/^\d+$/.test(t)) {
    const n = Number(t);
    return n >= 0 && n <= 127 ? n : null;
  }
  const m = /^([A-G])(#|b)?(-?\d+)$/.exec(t);
  if (!m) return null;
  const [, letter = "", accidental, octave] = m;
  const step = NOTE_STEPS[letter];
  if (step === undefined) return null;
  const midi = (Number(octave) + 1) * 12 + step + (accidental === "#" ? 1 : accidental === "b" ? -1 : 0);
  return midi >= 0 && midi <= 127 ? midi : null;
}

/** Split `text` at the commas outside brackets and strings. */
function splitTopLevel(text: string): string[] {
  const parts: string[] = [];
  let depth = 0, quote = "", escaped = false, start = 0;
  for (let i = 0; i < text.length; i++) {
    const c = text.charAt(i);
    if (quote) {
      if (escaped) escaped = false;
      else if (c === "\\") escaped = true;
      else if (c === quote) quote = "";
      continue;
    }
    if (c === '"') quote = c;
    else if (c === "(" || c === "[" || c === "{") depth++;
    else if (c === ")" || c === "]" || c === "}") depth--;
    else if (c === "," && depth === 0) {
      parts.push(text.slice(start, i));
      start = i + 1;
    }
  }
  parts.push(text.slice(start));
  return parts.map((p) => p.trim()).filter((p) => p !== "");
}

/** The index of the bracket that closes the one at `open`, or -1. */
function closingBracket(text: string, open: number): number {
  let depth = 0, quote = "", escaped = false;
  for (let i = open; i < text.length; i++) {
    const c = text.charAt(i);
    if (quote) {
      if (escaped) escaped = false;
      else if (c === "\\") escaped = true;
      else if (c === quote) quote = "";
      continue;
    }
    if (c === '"') quote = c;
    else if (c === "(" || c === "[" || c === "{") depth++;
    else if (c === ")" || c === "]" || c === "}") {
      depth--;
      if (depth === 0) return i;
    }
  }
  return -1;
}

function readLevelDb(text: string): number | null {
  const t = text.trim();
  const db = /^(-?\d+(?:\.\d+)?)\s*db$/i.exec(t);
  if (db) return Number(db[1]);
  const linear = Number(t);
  if (!Number.isFinite(linear)) return null;
  return linear > 0 ? 20 * Math.log10(linear) : -Infinity;
}

function readPad(pitch: number, value: string): Pad | null {
  const pad: Pad = { pitch, name: "", sound: value, levelDb: 0, pan: 0 };
  const m = /^pad\s*\(/.exec(value);
  if (!m) return pad;
  const open = m[0].length - 1;
  if (closingBracket(value, open) !== value.length - 1) return pad;
  const args = splitTopLevel(value.slice(open + 1, -1));
  const positional: string[] = [];
  const named = new Map<string, string>();
  for (const arg of args) {
    const n = /^([a-z_]+)\s*:\s*([\s\S]*)$/.exec(arg);
    const [, argName, argText] = n ?? [];
    if (argName !== undefined && argText !== undefined) named.set(argName, argText);
    else positional.push(arg);
  }
  const name = named.get("name") ?? positional[0];
  const sound = named.get("sound") ?? positional[1];
  if (name == null || sound == null) return null;
  try {
    pad.name = JSON.parse(name) as string;
  } catch {
    return null;
  }
  if (typeof pad.name !== "string") return null;
  pad.sound = sound;
  const level = named.get("level") ?? positional[2];
  if (level != null) {
    const db = readLevelDb(level);
    if (db == null) return null;
    pad.levelDb = db;
  }
  const pan = named.get("pan") ?? positional[3];
  if (pan != null) {
    const value = Number(pan);
    if (!Number.isFinite(value)) return null;
    pad.pan = Math.max(-1, Math.min(1, value));
  }
  const note = named.get("note") ?? positional[4];
  if (note != null) {
    const pitch = readPitch(note);
    if (pitch == null) return null;
    pad.note = pitch;
  }
  return pad;
}

/** Whether `expression` is a kit. */
export function isKit(expression: string): boolean {
  return /^\s*kit\s*\{/.test(expression);
}

/** The kit `expression` writes, or null when it is not a kit or a pad cannot
 *  be read. */
export function parseKit(expression: string): Kit | null {
  const text = expression.trim();
  if (!isKit(text)) return null;
  const open = text.indexOf("{");
  const close = closingBracket(text, open);
  if (close < 0) return null;
  const after = text.slice(close + 1);
  if (after.trim() !== "" && !/^\s*->/.test(after)) return null;
  const pads: Pad[] = [];
  for (const entry of splitTopLevel(text.slice(open + 1, close))) {
    // The pitch is a note name or a number, so the first colon ends it.
    const colon = entry.indexOf(":");
    if (colon < 0) return null;
    const pitch = readPitch(entry.slice(0, colon));
    if (pitch == null || pads.some((p) => p.pitch === pitch)) return null;
    const pad = readPad(pitch, entry.slice(colon + 1).trim());
    if (!pad) return null;
    pads.push(pad);
  }
  pads.sort((a, b) => a.pitch - b.pitch);
  return after.trim() === "" ? { pads } : { pads, after };
}

/** A number the song text can hold, with at most `places` decimals. */
function num(value: number, places = 3): string {
  return String(Number(value.toFixed(places)));
}

function printPad(pad: Pad): string {
  const plain = Math.abs(pad.levelDb) <= 1e-9 && Math.abs(pad.pan) <= 1e-9 && (pad.note == null || pad.note === pad.pitch);
  if (pad.name === "" && plain) return pad.sound;
  const args = [JSON.stringify(pad.name), pad.sound];
  if (Math.abs(pad.levelDb) > 1e-9) args.push(`level: ${Number.isFinite(pad.levelDb) ? `${num(pad.levelDb, 2)}db` : "0"}`);
  if (Math.abs(pad.pan) > 1e-9) args.push(`pan: ${num(pad.pan, 2)}`);
  if (pad.note != null && pad.note !== pad.pitch) args.push(`note: ${pitchName(pad.note)}`);
  return `pad(${args.join(", ")})`;
}

/** The song text of `kit`, one pad per line, in pitch order. */
export function printKit(kit: Kit): string {
  const pads = [...kit.pads].sort((a, b) => a.pitch - b.pitch);
  const body = pads.length === 0 ? "kit {}" : `kit {\n${pads.map((pad) => `  ${pitchName(pad.pitch)}: ${printPad(pad)},`).join("\n")}\n}`;
  return body + (kit.after ?? "");
}

/** The row a new pad takes: the first free pitch from C2 up, then down. */
export function nextFreePitch(kit: Kit, from = 36): number | null {
  const used = new Set(kit.pads.map((p) => p.pitch));
  for (let pitch = from; pitch <= PAD_PITCH_MAX; pitch++) if (!used.has(pitch)) return pitch;
  for (let pitch = from - 1; pitch >= PAD_PITCH_MIN; pitch--) if (!used.has(pitch)) return pitch;
  return null;
}

/** `kit` with a pad that plays `sound` on the next free row. Unchanged when
 *  every row has a pad. */
export function addPad(kit: Kit, name: string, sound: string): Kit {
  const pitch = nextFreePitch(kit, kit.pads.length > 0 ? Math.max(...kit.pads.map((p) => p.pitch)) + 1 : 36);
  if (pitch == null) return kit;
  return { ...kit, pads: [...kit.pads, { pitch, name, sound, levelDb: sharedPadLevel(kit), pan: 0 }].sort((a, b) => a.pitch - b.pitch) };
}

/** The level a kit's pads share: the middle one of their levels, 0 dB for an
 *  empty kit. A kit can lift all its pads together, as the starter kit does to
 *  play as loud as a first bassline. A pad added from the library then sits
 *  with the others instead of below them. */
export function sharedPadLevel(kit: Kit): number {
  const levels = kit.pads.map((p) => p.levelDb).filter(Number.isFinite).sort((a, b) => a - b);
  return levels[Math.floor((levels.length - 1) / 2)] ?? 0;
}

/** `kit` with the pad on `pitch` changed by `change`. */
export function updatePad(kit: Kit, pitch: number, change: Partial<Omit<Pad, "pitch">>): Kit {
  return { ...kit, pads: kit.pads.map((pad) => (pad.pitch === pitch ? { ...pad, ...change } : pad)) };
}

/** `kit` without the pad on `pitch`. */
export function removePad(kit: Kit, pitch: number): Kit {
  return { ...kit, pads: kit.pads.filter((pad) => pad.pitch !== pitch) };
}

/** The label of a pad's row: its name, or its pitch when it has none. */
export function padLabel(pad: Pad): string {
  return pad.name.trim() || pitchName(pad.pitch);
}

/** A kit that plays only `pad`, on middle C, as loud and as placed as in its
 *  kit. A sound preview plays middle C, so this plays the pad's hit. */
export function padAudition(pad: Pad): string {
  return printKit({ pads: [{ ...pad, pitch: 60, note: pad.note ?? pad.pitch }] });
}

/** The pads of the language's built-in `drum_kit()`: each drum on its General
 *  MIDI row, as song text. A test in daw/src-tauri/src/presets.rs renders
 *  both and checks they sound the same. */
export const GM_KIT: Kit = {
  pads: presetLibrary.gmKit.map(({ pitch, name, sound }) => ({ pitch, name, sound, levelDb: 0, pan: 0 })),
};

/** Whether `expression` plays the built-in `drum_kit()`, whose pads cannot be
 *  edited. */
export function isBuiltInDrumKit(expression: string): boolean {
  return /^\s*drum_kit\s*\(/.test(expression);
}

/** The kit of pads that sounds like the built-in `drum_kit()` in
 *  `expression`, with the stages after it kept. Null for any other sound. */
export function drumKitAsPads(expression: string): string | null {
  const match = /^\s*drum_kit\s*\(\s*\)([\s\S]*)$/.exec(expression);
  if (!match) return null;
  const after = (match[1] ?? "").trim();
  if (after !== "" && !after.startsWith("->")) return null;
  return printKit(after === "" ? GM_KIT : { ...GM_KIT, after: ` ${after}` });
}

/** The pitch a sample plays at its recorded pitch (SPEC 4.11). A pad with this
 *  note plays its file as it was recorded. */
const SAMPLE_PITCH = 60;

/** The pad sound that plays the audio file at `path`. A bare file on a pad
 *  plays the whole file on each hit. */
function fileSound(path: string): string {
  return `file(${JSON.stringify(path)})`;
}

function fileBaseName(path: string): string {
  const slash = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return path.slice(slash + 1).replace(/\.[^.]+$/, "");
}

/** `kit` with the pad on `pitch` playing the audio file at `path`, once and at
 *  its own pitch. The pad keeps its name, level and pan. A pad without a name
 *  takes the file's. */
export function fileOnPad(kit: Kit, pitch: number, path: string): Kit {
  const pad = kit.pads.find((p) => p.pitch === pitch);
  return updatePad(kit, pitch, { sound: fileSound(path), note: SAMPLE_PITCH, name: pad?.name || fileBaseName(path) });
}

/** The song text of the kit `expression` with the audio file at `path` on the
 *  pad on `pitch`. Null when the expression is not a kit or has no pad there. */
export function kitWithFileOnPad(expression: string, pitch: number, path: string): string | null {
  const kit = parseKit(expression);
  if (!kit || !kit.pads.some((pad) => pad.pitch === pitch)) return null;
  return printKit(fileOnPad(kit, pitch, path));
}

/** `kit` with a new pad, named after the file, that plays the audio file at
 *  `path` on the next free row. */
export function addFilePad(kit: Kit, path: string): Kit {
  const next = addPad(kit, fileBaseName(path), fileSound(path));
  const added = next.pads.find((pad) => !kit.pads.some((old) => old.pitch === pad.pitch));
  return added ? updatePad(next, added.pitch, { note: SAMPLE_PITCH }) : next;
}

/** The name of the audio file a pad's sound plays, like "Deep.wav", or null
 *  when the sound is not a bare file. */
export function padFileName(sound: string): string | null {
  const match = /^\s*file\s*\(\s*("(?:[^"\\]|\\.)*")\s*\)\s*$/.exec(sound);
  if (!match) return null;
  try {
    const path = JSON.parse(match[1] ?? "") as string;
    return path.slice(Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1);
  } catch {
    return null;
  }
}
