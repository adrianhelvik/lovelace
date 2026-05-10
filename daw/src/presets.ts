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
];

export const PRESET_CATEGORIES = Array.from(
  new Set(INSTRUMENT_PRESETS.map((p) => p.category)),
);
