/** Drag data that carries a preset's name next to its expression
 *  (`application/x-lovelace-instrument`), so a dropped preset keeps its name. */
export const PRESET_NAME_MIME = "application/x-lovelace-instrument-name";

export interface InstrumentPreset {
  category: string;
  name: string;
  description: string;
  expression: string;
}

/** A synthesis-engine family, derived from an instrument expression's leading
 *  call. Surfaces *what kind of synth you're playing* — subtractive, FM,
 *  wavetable, physical model… — which the expression alone doesn't telegraph
 *  to non-readers of `.lace`. */
export interface SynthesisType {
  id: "subtractive" | "fm" | "wavetable" | "physical" | "vocal" | "noise" | "supersaw" | "sample" | "custom";
  /** Short badge text ("Subtractive", "FM", …). */
  label: string;
  /** One-line tooltip explaining the family. */
  blurb: string;
}

const SYNTHESIS_TYPES: Record<SynthesisType["id"], SynthesisType> = {
  subtractive: {
    id: "subtractive",
    label: "Subtractive",
    blurb: "Oscillator shaped by a filter and envelope — the classic analog recipe.",
  },
  fm: {
    id: "fm",
    label: "FM",
    blurb: "Frequency modulation — a modulator warps the carrier's pitch for bells, tines, and growls.",
  },
  wavetable: {
    id: "wavetable",
    label: "Wavetable",
    blurb: "Morphs through a bank of waveforms (sine → triangle → saw → square).",
  },
  physical: {
    id: "physical",
    label: "Physical",
    blurb: "Karplus-Strong plucked-string model — an excited, decaying delay line.",
  },
  vocal: {
    id: "vocal",
    label: "Vocal",
    blurb: "Glottal-pulse source through formant filters — a model of the human voice.",
  },
  noise: {
    id: "noise",
    label: "Noise",
    blurb: "Filtered noise — unpitched, so every key sounds the same. Great for percussion and air.",
  },
  supersaw: {
    id: "supersaw",
    label: "Supersaw",
    blurb: "A stack of detuned saws — the wide trance/EDM lead engine.",
  },
  sample: {
    id: "sample",
    label: "Sample",
    blurb: "Plays an audio file.",
  },
  custom: {
    id: "custom",
    label: "Custom",
    blurb: "A hand-written Lovelace chain.",
  },
};

/** Classify an instrument expression by its leading call. */
export function synthesisType(expression: string): SynthesisType {
  const m = /^\s*([a-z_][a-z0-9_]*)\s*\(/.exec(expression.trim());
  switch (m?.[1]) {
    case "fm":
      return SYNTHESIS_TYPES.fm;
    case "wavetable":
    case "wavetable_mod":
    case "wavetable_file":
    case "morph_env":
    case "morph_vel":
      return SYNTHESIS_TYPES.wavetable;
    case "pluck":
      return SYNTHESIS_TYPES.physical;
    case "glottal":
      return SYNTHESIS_TYPES.vocal;
    case "noise":
      return SYNTHESIS_TYPES.noise;
    case "supersaw":
      return SYNTHESIS_TYPES.supersaw;
    case "file":
      return SYNTHESIS_TYPES.sample;
    case "sine":
    case "saw":
    case "square":
    case "triangle":
    case "tri":
      return SYNTHESIS_TYPES.subtractive;
    default:
      return SYNTHESIS_TYPES.custom;
  }
}

// Curated to be *distinct*: one preset per sound, honest names (an "FM Bass"
// contains fm()), and the engine's full breadth on display — subtractive,
// FM, wavetable, physical-model, vocal, and noise synthesis all surface here.
export const INSTRUMENT_PRESETS: InstrumentPreset[] = [
  // ─── Bass ──────────────────────────────────────────────────────────
  {
    category: "Bass",
    name: "Sub Sine",
    description: "Pure sine wave — the cleanest sub bass",
    expression: "sine(@pitch) -> adsr(0.01, 0.05, 1.0, 0.15)",
  },
  {
    category: "Bass",
    name: "Saw Bass",
    description: "Filtered saw, classic synth bass",
    expression: "saw(@pitch) -> lpf(800, 0.5) -> adsr(0.005, 0.2, 0.7, 0.2)",
  },
  {
    category: "Bass",
    name: "Square Bass",
    description: "Square wave for chunky bass tone",
    expression: "square(@pitch) -> lpf(1000, 0.4) -> adsr(0.005, 0.15, 0.6, 0.15)",
  },
  {
    category: "Bass",
    name: "Reese Bass",
    description: "Chorused saw — the wide, growling DnB sub",
    expression: "saw(@pitch) -> lpf(600, 0.6) -> chorus(0.4) -> adsr(0.01, 0.2, 0.7, 0.2)",
  },
  {
    category: "Bass",
    name: "Acid Bass",
    description: "Resonant filter swept by the envelope — 303 squelch",
    expression: "saw(@pitch) -> lpf_env(300, 2400, 0.8) -> drive(0.4) -> adsr(0.005, 0.18, 0.3, 0.12)",
  },
  {
    category: "Bass",
    name: "FM Bass",
    description: "1:1 frequency modulation — punchy, woody low end",
    expression: "fm(sine(@pitch), sine(@pitch), 350) -> lpf(1400, 0.3) -> adsr(0.005, 0.15, 0.7, 0.18)",
  },
  {
    category: "Bass",
    name: "Wobble Bass",
    description: "Saw through a driven ladder filter — dubstep wub",
    expression: "saw(@pitch) -> ladder(500, 0.7) -> drive(0.3) -> adsr(0.01, 0.2, 0.7, 0.2)",
  },

  // ─── Lead ──────────────────────────────────────────────────────────
  {
    category: "Lead",
    name: "Bright Saw",
    description: "Open filter, sustained — modern lead",
    expression: "saw(@pitch) -> lpf(2500, 0.3) -> adsr(0.005, 0.1, 0.6, 0.2)",
  },
  {
    category: "Lead",
    name: "Supersaw Lead",
    description: "Seven detuned saws — big trance lead",
    expression:
      "supersaw(@pitch, 7, 25, 0.7) -> lpf(3500, 0.3) -> adsr(0.01, 0.2, 0.6, 0.3) -> reverb(0.3, 0.3, 0.2)",
  },
  {
    category: "Lead",
    name: "Velvet Lead",
    description: "Triangle whose filter opens with velocity — play it harder, it sings",
    expression: "triangle(@pitch) -> lpf_vel(1200, 2600, 0.3) -> adsr(0.01, 0.2, 0.6, 0.3)",
  },
  {
    category: "Lead",
    name: "Hard Saw",
    description: "Driven saw — aggressive cutting lead",
    expression: "saw(@pitch) -> drive(0.5) -> lpf(2800, 0.5) -> adsr(0.002, 0.1, 0.5, 0.15)",
  },
  {
    category: "Lead",
    name: "Phaser Lead",
    description: "Saw through a phaser — swirling, expressive lead",
    expression: "saw(@pitch) -> lpf(3000, 0.4) -> phaser(0.4, 0.7) -> adsr(0.01, 0.15, 0.7, 0.25)",
  },
  {
    category: "Lead",
    name: "Flutter Lead",
    description: "Square with vibrato and a touch of delay",
    expression: "square(@pitch) -> lpf(2500, 0.4) -> vibrato(5.5, 0.004) -> delay(0.18, 0.25, 0.2) -> adsr(0.02, 0.2, 0.7, 0.2)",
  },

  // ─── Pad ───────────────────────────────────────────────────────────
  {
    category: "Pad",
    name: "Soft Pad",
    description: "Slow attack sine with reverb",
    expression: "sine(@pitch) -> adsr(0.5, 0.5, 0.7, 1.0) -> reverb(0.7, 0.5, 0.3)",
  },
  {
    category: "Pad",
    name: "String Pad",
    description: "Filtered saw with long release",
    expression: "saw(@pitch) -> lpf(800, 0.3) -> adsr(0.3, 0.4, 0.5, 0.8) -> reverb(0.6, 0.3, 0.25)",
  },
  {
    category: "Pad",
    name: "Glass Pad",
    description: "Chorused triangle, shimmering and slow",
    expression:
      "triangle(@pitch) -> lpf(2500, 0.3) -> chorus(0.5) -> adsr(0.6, 0.4, 0.6, 1.5) -> reverb(0.8, 0.5, 0.4)",
  },
  {
    category: "Pad",
    name: "Tilt Pad",
    description: "Soft saw with a tilt EQ and reverb — airy bed",
    expression: "saw(@pitch) -> lpf(2000, 0.3) -> tilt(6.0, 1200) -> reverb(0.7, 0.5, 0.4) -> adsr(0.6, 0.4, 0.7, 1.2)",
  },
  {
    category: "Pad",
    name: "Flanged Choir",
    description: "Triangle pad through a slow flanger — moving texture",
    expression: "triangle(@pitch) -> flanger(0.15, 0.6, 0.4) -> reverb(0.6, 0.5, 0.35) -> adsr(0.5, 0.5, 0.7, 1.4)",
  },

  // ─── Keys ──────────────────────────────────────────────────────────
  {
    category: "Keys",
    name: "Electric Piano",
    description: "Triangle with mellow filter and tail",
    expression: "triangle(@pitch) -> lpf(2000, 0.4) -> adsr(0.005, 0.5, 0.0, 0.4)",
  },
  {
    category: "Keys",
    name: "Dreamy Rhodes",
    description: "Chorused triangle EP with a soft reverb",
    expression:
      "triangle(@pitch) -> lpf(1800, 0.4) -> chorus(0.3) -> adsr(0.005, 0.6, 0.0, 0.5) -> reverb(0.4, 0.3, 0.2)",
  },
  {
    category: "Keys",
    name: "Touch Keys",
    description: "Velocity opens the filter — quiet is felt, loud is bright",
    expression: "triangle(@pitch) -> lpf_vel(900, 2800, 0.4) -> adsr(0.003, 0.4, 0.2, 0.3)",
  },
  {
    category: "Keys",
    name: "Soft Bell",
    description: "Sine bell with no sustain",
    expression: "sine(@pitch) -> adsr(0.001, 0.4, 0.0, 0.6)",
  },

  // ─── FM ────────────────────────────────────────────────────────────
  // Real frequency modulation: fm(carrier, modulator, depth_hz). The
  // modulator tracks the note via @pitch ratios, so the timbre is stable
  // across the keyboard — integer ratios are harmonic, odd ones clangorous.
  {
    category: "FM",
    name: "FM E-Piano",
    description: "High-ratio tine ping over a soft body — the DX sound",
    expression: "fm(sine(@pitch), sine(@pitch * 14), 120) -> adsr(0.002, 0.6, 0.15, 0.4)",
  },
  {
    category: "FM",
    name: "FM Bell",
    description: "3.5:1 inharmonic ratio — clangorous, churchy bell",
    expression: "fm(sine(@pitch), sine(@pitch * 3.5), 400) -> adsr(0.002, 1.2, 0.0, 1.0)",
  },
  {
    category: "FM",
    name: "FM Brass",
    description: "1:1 modulation with a slow bite — classic FM horn section",
    expression: "fm(sine(@pitch), sine(@pitch), 600) -> adsr(0.06, 0.15, 0.8, 0.2)",
  },
  {
    category: "FM",
    name: "FM Growl",
    description: "Sub-octave modulator chewing on a saw — snarling texture",
    expression: "fm(saw(@pitch), sine(@pitch * 0.5), 800) -> lpf(1800, 0.5) -> adsr(0.01, 0.2, 0.7, 0.2)",
  },

  // ─── Pluck ─────────────────────────────────────────────────────────
  {
    category: "Pluck",
    name: "Karplus Pluck",
    description: "Physically-modelled string pluck",
    expression: "pluck(@pitch) -> adsr(0.001, 0.4, 0.0, 0.3)",
  },
  {
    category: "Pluck",
    name: "Synth Pluck",
    description: "Filtered saw stab with a short echo",
    expression: "saw(@pitch) -> lpf(2000, 0.6) -> adsr(0.001, 0.2, 0.0, 0.15) -> delay(0.25, 0.25)",
  },
  {
    category: "Pluck",
    name: "Crystal Pluck",
    description: "Bright triangle pluck in a wide hall",
    expression:
      "triangle(@pitch) -> lpf(4000, 0.4) -> adsr(0.001, 0.25, 0.0, 0.2) -> reverb(0.5, 0.4, 0.35)",
  },

  // ─── Vocal ─────────────────────────────────────────────────────────
  // A glottal-pulse source (a model of the vocal folds) through formant
  // filters (the vowel-shaping resonances of the mouth).
  {
    category: "Vocal",
    name: "Choir Ahh",
    description: "Breathy glottal pulse shaped into an open vowel",
    expression:
      "glottal(@pitch, 0.2, 0.6) -> formant(0.3, 0.0) -> adsr(0.3, 0.3, 0.8, 0.6) -> reverb(0.6, 0.4, 0.3)",
  },
  {
    category: "Vocal",
    name: "Vowel Drift",
    description: "An LFO slowly re-shapes the mouth while the note holds",
    expression:
      "glottal(@pitch, 0.15, 0.7) -> formant_mod(lfo(0.25hz), 0.35, 0.5) -> adsr(0.2, 0.3, 0.8, 0.5) -> reverb(0.5, 0.4, 0.25)",
  },

  // ─── Organ ─────────────────────────────────────────────────────────
  {
    category: "Organ",
    name: "Sine Organ",
    description: "Drawbar-style sine — instant on/off",
    expression: "sine(@pitch) -> adsr(0.01, 0.0, 1.0, 0.05)",
  },
  {
    category: "Organ",
    name: "Reedy Organ",
    description: "Filtered square — fuller, reedy tone",
    expression: "square(@pitch) -> lpf(2500, 0.3) -> adsr(0.02, 0.0, 1.0, 0.08)",
  },
  {
    category: "Organ",
    name: "Vibrato Organ",
    description: "Triangle organ with a gentle vibrato",
    expression: "triangle(@pitch) -> vibrato(5) -> lpf(3000, 0.3) -> adsr(0.02, 0.0, 1.0, 0.1)",
  },

  // ─── Brass ─────────────────────────────────────────────────────────
  {
    category: "Brass",
    name: "Synth Brass",
    description: "Driven saw with a brassy attack",
    expression: "saw(@pitch) -> lpf(2000, 0.4) -> drive(0.3) -> adsr(0.05, 0.15, 0.8, 0.2)",
  },
  {
    category: "Brass",
    name: "Soft Horn",
    description: "Mellow triangle horn with reverb",
    expression: "triangle(@pitch) -> lpf(1500, 0.3) -> adsr(0.08, 0.2, 0.7, 0.3) -> reverb(0.4, 0.3, 0.2)",
  },

  // ─── Bells ─────────────────────────────────────────────────────────
  {
    category: "Bells",
    name: "Glass Bell",
    description: "Pure sine with a long shimmering tail",
    expression: "sine(@pitch) -> adsr(0.002, 1.2, 0.0, 1.5)",
  },
  {
    category: "Bells",
    name: "Tubular",
    description: "Triangle bell with a metallic edge",
    expression: "triangle(@pitch) -> bpf(2500, 0.5) -> adsr(0.002, 1.5, 0.0, 1.2)",
  },
  {
    category: "Bells",
    name: "Chime Pad",
    description: "Sustained sine bell with chorus shimmer",
    expression: "sine(@pitch) -> chorus(1.2, 6, 0.4) -> adsr(0.05, 0.8, 0.6, 1.0)",
  },

  // ─── Synth Drums ───────────────────────────────────────────────────
  {
    category: "Synth Drums",
    name: "Synth Kick",
    description: "Pitched sine with a fast pitch/amp drop",
    expression: "sine(@pitch) -> adsr(0.001, 0.12, 0.0, 0.02)",
  },
  {
    category: "Synth Drums",
    name: "Noise Snare",
    description: "Band-passed noise burst with a snappy tail",
    expression: "noise() -> bpf(1800, 0.5) -> drive(0.3) -> adsr(0.001, 0.14, 0.0, 0.03)",
  },
  {
    category: "Synth Drums",
    name: "Noise Hat",
    description: "High-passed noise tick — a crisp closed hat",
    expression: "noise() -> hpf(8000, 0.4) -> adsr(0.0005, 0.04, 0.0, 0.01)",
  },
  {
    category: "Synth Drums",
    name: "Click Hat",
    description: "Bitcrushed square — a chiptune-flavoured hat",
    expression: "square(@pitch) -> bitcrush(4) -> hpf(6000, 0.3) -> adsr(0.0005, 0.03, 0.0, 0.01)",
  },
  {
    category: "Synth Drums",
    name: "Zap Tom",
    description: "Sine tom with a touch of fold for body",
    expression: "sine(@pitch) -> wavefold(2.5) -> adsr(0.001, 0.18, 0.0, 0.05)",
  },

  // ─── FX ────────────────────────────────────────────────────────────
  {
    category: "FX",
    name: "Saw Stab",
    description: "Sharp filtered saw with quick decay",
    expression: "saw(@pitch) -> lpf(3000, 0.7) -> adsr(0.001, 0.08, 0.0, 0.05)",
  },
  {
    category: "FX",
    name: "Bitcrush Stab",
    description: "Crushed square stab — lo-fi grit",
    expression: "square(@pitch) -> bitcrush(6) -> lpf(3000, 0.4) -> adsr(0.001, 0.1, 0.0, 0.05)",
  },
  {
    category: "FX",
    name: "Echo Blip",
    description: "Tiny sine blip dissolving into echoes",
    expression: "sine(@pitch) -> adsr(0.001, 0.05, 0.0, 0.02) -> delay(0.2, 0.4)",
  },
  {
    category: "FX",
    name: "Wavefolder Zap",
    description: "Folded square — harsh, metallic laser zap",
    expression: "square(@pitch) -> wavefold(3.0) -> lpf(4000, 0.4) -> adsr(0.001, 0.08, 0.0, 0.04)",
  },
  {
    category: "FX",
    name: "Riser",
    description: "Bright saw with a long swell — build-up sweep",
    expression: "saw(@pitch) -> hpf(200, 0.3) -> adsr(2.0, 0.1, 0.9, 0.4)",
  },
  {
    category: "FX",
    name: "Air Wash",
    description: "Filtered noise swell — unpitched, every key the same",
    expression: "noise() -> lpf(900, 0.2) -> adsr(0.8, 0.5, 0.6, 1.5) -> reverb(0.8, 0.5, 0.4)",
  },

  // ─── Wavetable ─────────────────────────────────────────────────────
  // A morph bank scanning sine → triangle → saw → square. Drag the morph
  // display in the instrument panel to scan the timbre; `wavetable_mod`
  // sweeps it with an LFO/envelope for the signature evolving sound.
  {
    category: "Wavetable",
    name: "Morph Lead",
    description: "Wavetable parked between saw and square — bright, full lead",
    expression: "wavetable(@pitch, 0.75) -> lpf(2800, 0.4) -> adsr(0.005, 0.15, 0.6, 0.25)",
  },
  {
    category: "Wavetable",
    name: "Hollow Morph",
    description: "Sitting near triangle — soft, hollow tone for melodies",
    expression: "wavetable(@pitch, 0.35) -> lpf(2200, 0.3) -> adsr(0.01, 0.2, 0.7, 0.3)",
  },
  {
    category: "Wavetable",
    name: "LFO Sweep Pad",
    description: "Morph swept by a slow LFO — endlessly evolving pad",
    expression:
      "wavetable_mod(@pitch, lfo(0.2hz), 0.5) -> lpf(2400, 0.3) -> adsr(0.6, 0.4, 0.7, 1.4) -> reverb(0.7, 0.5, 0.4)",
  },
  {
    category: "Wavetable",
    name: "Morph Sweep Pluck",
    description: "Morph ramps from bright to pure over the note — plucky and alive",
    expression:
      "wavetable_mod(@pitch, ramp(1, 0, 0.4s), 0.6, 0.2) -> lpf(3000, 0.4) -> adsr(0.001, 0.4, 0.0, 0.3)",
  },
  {
    category: "Wavetable",
    name: "Envelope Morph Lead",
    description: "Amp envelope drags the morph sine→square as the note swells — no LFO wiring",
    expression:
      "morph_env(@pitch, 0.9, 0.0) -> lpf(3000, 0.35) -> adsr(0.01, 0.25, 0.6, 0.3)",
  },
  {
    category: "Wavetable",
    name: "Velocity Morph",
    description: "Harder keys land brighter in the morph bank — velocity → timbre",
    expression:
      "morph_vel(@pitch, 0.8, 0.1) -> lpf(2600, 0.35) -> adsr(0.005, 0.2, 0.7, 0.25)",
  },
];

export const PRESET_CATEGORIES = Array.from(
  new Set(INSTRUMENT_PRESETS.map((p) => p.category)),
);

// User-defined presets — saved from the track header context menu's
// "Save instrument as preset…" action. Persisted to localStorage so they
// survive reloads. The "User" category sorts above the built-ins in the
// browser sidebar.
const USER_PRESETS_KEY = "lovelace-daw:user-presets:v1";
export const USER_CATEGORY = "User";

export function loadUserPresets(): InstrumentPreset[] {
  try {
    const raw = window.localStorage?.getItem(USER_PRESETS_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw) as unknown;
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(
      (p): p is InstrumentPreset =>
        !!p &&
        typeof (p as InstrumentPreset).name === "string" &&
        typeof (p as InstrumentPreset).expression === "string" &&
        typeof (p as InstrumentPreset).category === "string" &&
        typeof (p as InstrumentPreset).description === "string",
    );
  } catch {
    return [];
  }
}

export function saveUserPresets(presets: InstrumentPreset[]): void {
  try {
    window.localStorage?.setItem(USER_PRESETS_KEY, JSON.stringify(presets));
  } catch {
    // Quota / unavailable — drop silently.
  }
}

/** Add a preset under the "User" category (or replace one with the same
 *  name). Returns the updated list so callers can refresh their state. */
export function addUserPreset(name: string, expression: string, description: string): InstrumentPreset[] {
  const trimmed = name.trim() || "Untitled";
  const existing = loadUserPresets();
  const next = existing.filter((p) => p.name !== trimmed);
  next.unshift({
    category: USER_CATEGORY,
    name: trimmed,
    description: description.trim() || expression,
    expression,
  });
  saveUserPresets(next);
  return next;
}

export function removeUserPreset(name: string): InstrumentPreset[] {
  const next = loadUserPresets().filter((p) => p.name !== name);
  saveUserPresets(next);
  return next;
}

// Favourite-preset names (by preset.name). Surfaced in a pinned "Favorites"
// category at the very top of the browser, before User.
export const FAV_CATEGORY = "Favorites";
const FAVORITES_KEY = "lovelace-daw:preset-favorites:v1";

export function loadFavorites(): ReadonlySet<string> {
  try {
    const raw = window.localStorage?.getItem(FAVORITES_KEY);
    if (!raw) return new Set();
    const parsed = JSON.parse(raw) as unknown;
    if (!Array.isArray(parsed)) return new Set();
    return new Set(parsed.filter((s): s is string => typeof s === "string"));
  } catch {
    return new Set();
  }
}

export function saveFavorites(favs: ReadonlySet<string>): void {
  try {
    window.localStorage?.setItem(FAVORITES_KEY, JSON.stringify([...favs]));
  } catch {
    // Quota / unavailable — silent.
  }
}

export function toggleFavorite(current: ReadonlySet<string>, name: string): Set<string> {
  const next = new Set(current);
  if (next.has(name)) next.delete(name);
  else next.add(name);
  saveFavorites(next);
  return next;
}
