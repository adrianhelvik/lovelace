export interface InstrumentPreset {
  category: string;
  name: string;
  description: string;
  expression: string;
}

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
    description: "Detuned saw with chorus — wide, growling sub",
    expression: "saw(@pitch) -> lpf(600, 0.6) -> chorus(0.4) -> adsr(0.01, 0.2, 0.7, 0.2)",
  },
  {
    category: "Bass",
    name: "Acid Bass",
    description: "Resonant saw with drive — 303-style squelch",
    expression: "saw(@pitch) -> lpf(1200, 0.8) -> drive(0.4) -> adsr(0.005, 0.18, 0.3, 0.12)",
  },
  {
    category: "Bass",
    name: "Driven Square",
    description: "Overdriven square — punchy mid bass",
    expression: "square(@pitch) -> lpf(700, 0.5) -> drive(0.3) -> adsr(0.005, 0.12, 0.5, 0.15)",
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
    name: "Square Pluck",
    description: "Short, plucked square wave",
    expression: "square(@pitch) -> lpf(1500, 0.6) -> adsr(0.001, 0.15, 0.0, 0.1)",
  },
  {
    category: "Lead",
    name: "Triangle Lead",
    description: "Soft triangle for melodic leads",
    expression: "triangle(@pitch) -> lpf(3000, 0.3) -> adsr(0.01, 0.2, 0.5, 0.3)",
  },
  {
    category: "Lead",
    name: "Saw + Reverb",
    description: "Saw with a wet reverb tail",
    expression: "saw(@pitch) -> lpf(2000, 0.4) -> adsr(0.01, 0.2, 0.6, 0.4) -> reverb(0.5, 0.4, 0.3)",
  },
  {
    category: "Lead",
    name: "Supersaw Lead",
    description: "Stacked detuned saws — big trance lead",
    expression:
      "supersaw(@pitch) -> lpf(3500, 0.3) -> adsr(0.01, 0.2, 0.6, 0.3) -> reverb(0.3, 0.3, 0.2)",
  },
  {
    category: "Lead",
    name: "Hard Saw",
    description: "Driven saw — aggressive cutting lead",
    expression: "saw(@pitch) -> drive(0.5) -> lpf(2800, 0.5) -> adsr(0.002, 0.1, 0.5, 0.15)",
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
    name: "Wide Triangle",
    description: "Triangle with reverb wash",
    expression: "triangle(@pitch) -> adsr(0.4, 0.3, 0.6, 1.2) -> reverb(0.8, 0.6, 0.4)",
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
    name: "Warm Saw Pad",
    description: "Mellow chorused saw — analog warmth",
    expression:
      "saw(@pitch) -> lpf(1200, 0.3) -> chorus(0.4) -> adsr(0.5, 0.5, 0.6, 1.2) -> reverb(0.7, 0.4, 0.3)",
  },

  // ─── Keys ──────────────────────────────────────────────────────────
  {
    category: "Keys",
    name: "Soft Bell",
    description: "Sine bell with no sustain",
    expression: "sine(@pitch) -> adsr(0.001, 0.4, 0.0, 0.6)",
  },
  {
    category: "Keys",
    name: "Electric Piano",
    description: "Triangle with mellow filter and tail",
    expression: "triangle(@pitch) -> lpf(2000, 0.4) -> adsr(0.005, 0.5, 0.0, 0.4)",
  },
  {
    category: "Keys",
    name: "Plucked Sine",
    description: "Quick decay sine, harp-like",
    expression: "sine(@pitch) -> adsr(0.001, 0.3, 0.0, 0.2)",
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
    name: "Music Box",
    description: "Bright sine plink with a long verb",
    expression: "sine(@pitch) -> adsr(0.001, 0.5, 0.0, 0.4) -> reverb(0.5, 0.4, 0.3)",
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

  // ─── FX ────────────────────────────────────────────────────────────
  {
    category: "FX",
    name: "Saw Stab",
    description: "Sharp filtered saw with quick decay",
    expression: "saw(@pitch) -> lpf(3000, 0.7) -> adsr(0.001, 0.08, 0.0, 0.05)",
  },
  {
    category: "FX",
    name: "Square Hit",
    description: "Punchy square stab",
    expression: "square(@pitch) -> lpf(2000, 0.5) -> adsr(0.001, 0.05, 0.0, 0.03)",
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
];

export const PRESET_CATEGORIES = Array.from(
  new Set(INSTRUMENT_PRESETS.map((p) => p.category)),
);
