/** A downsampled waveform peak envelope for an audio source, split by channel.
 *  `left` is always present (for a mono source it is the single channel). `right`
 *  is set only for a stereo source, letting the arrangement draw two mirrored
 *  lanes (L on top, R on bottom); a mono source leaves it `null` and draws one
 *  combined lane. Mirrors the Rust `AudioPeaks { left, right }`. */
export interface AudioPeaks {
  left: number[];
  right: number[] | null;
}

export type NoteExpressionCurve = "linear" | "ease_in" | "ease_out" | "ease_in_out";

export type NoteExpressionRate =
  | { kind: "beats"; value: number }
  | { kind: "hz"; value: number };

export interface NoteExpressionRange {
  from: number;
  to: number;
  curve: NoteExpressionCurve;
  /** Note-relative time; two or more points override the legacy endpoints. */
  points?: Array<{ position: number; value: number }>;
}

export interface PeriodicNoteExpression {
  rate: NoteExpressionRate;
  depth: NoteExpressionRange;
}

/** Typed, runtime-honoured gestures local to one note. This is deliberately
 * separate from the open attribute map: expression must be discoverable in
 * the GUI and must never collide with an authored custom attribute. */
export interface NoteExpression {
  bend?: NoteExpressionRange;
  vibrato?: PeriodicNoteExpression;
  tremolo?: PeriodicNoteExpression;
}

export interface Note {
  pitch: number;
  start_beats: number;
  length_beats: number;
  velocity: number;
  /** When true, the note is skipped at emit/export time (still kept in the
   *  clip so it can be un-muted). Default false. */
  muted?: boolean;
  /** Per-note attributes beyond `velocity` (Tier 1.2). A `.lace` note may carry
   *  arbitrary `(name: value, …)` numeric attributes; the runtime honours
   *  `velocity` (its own field) and `pan`, ignoring the rest as forward-compat
   *  authored intent. This map holds the *non-velocity* numeric attributes so
   *  they round-trip. Mirrors the Rust `BTreeMap<String, f64>`. */
  attributes?: Record<string, number>;
  /** Pitch and amplitude gestures that play over this note's own lifetime. */
  expression?: NoteExpression;
}

export interface Clip {
  id: number;
  /** Vertical position inside a song canvas, independent of audio routing. */
  canvas_y?: number;
  start_bars: number;
  length_bars: number;
  notes: Note[];
  /** When set, this clip is an *instance* of a shared {@link Pattern}
   *  (`Session.patterns`) — its musical content is defined by that pattern,
   *  not by its own `notes` (Tier 1.1). `notes` is kept as a denormalised cache
   *  (so MIDI export / the legacy emit path keep working) but the pattern is the
   *  source of truth: editing the pattern updates every clip that references it.
   *  A destructive per-instance edit detaches the clip ("make unique") by
   *  clearing this. `undefined` → a standalone clip whose `notes` are
   *  authoritative. */
  pattern_id?: number;
  /** Authoritative repeat period for a linked phrase, including trailing silence.
   * Absent on legacy standalone clips, which infer a whole-bar unit from notes. */
  loop_unit_beats?: number;
  /** Optional display name shown on the clip. */
  name?: string;
  /** When true, the clip's notes are skipped on playback (its span is a rest). */
  muted?: boolean;
  /** Non-destructive pitch offset (semitones) baked into the clip's notes at
   *  emit/export time. Composes with the track's `transpose`. Default 0. */
  transpose?: number;
  /** When true, the clip's note content (rounded up to a whole bar) tiles to
   *  fill `length_bars` instead of leaving a silent tail. Default false. */
  loop?: boolean;
  /** Per-clip gain (0..1) — multiplies note velocities at emit. Default 1.0. */
  gain?: number;
  /** Fade-in length (beats) — note velocities ramp 0→1 over this span from the
   *  clip's start, per onset. 0 / absent disables. */
  fade_in_beats?: number;
  /** Fade-out length (beats) — note velocities ramp 1→0 over this span up to
   *  the clip's end, per onset. 0 / absent disables. */
  fade_out_beats?: number;
  /** Optional clip colour (CSS hex) overriding the track colour. Cosmetic. */
  color?: string;
  /** Free-form clip comment — production annotations ("this is the
   *  breakdown", "try -2 semis"). Distinct from `notes`, which is the MIDI
   *  payload. Cosmetic; ignored by emit and MIDI export. */
  comment?: string;
  /** When true, the clip can't be moved / resized from the arrangement —
   *  context-menu actions still work, so the user can always unlock. Pairs
   *  with the track-level lock; either being set freezes the clip. Cosmetic
   *  flag; playback is unaffected. */
  locked?: boolean;
  /** When set, this is a TRUE audio clip: a sample-valued expression — a
   *  `file("…")` optionally wrapped in the edit chain (trim/fade/normalize/
   *  gain/reverse/stretch/pitch, see {@link file ./warp.ts}) — that plays once,
   *  linearly, at its recorded pitch, starting at the clip's position. Emitted
   *  as `sample <id> = <audio>` + `<id> at beat(start)`, NOT as a note pattern,
   *  so `notes` is ignored for an audio clip. `undefined` → a note/MIDI clip. */
  audio?: string;
}

export interface EffectSpec {
  /** A Lovelace effect name, e.g. "lpf", "reverb". */
  kind: string;
  /** Positional arguments for the effect call. */
  params: number[];
  /** When false, the effect is bypassed — kept in the rack, skipped in the
   *  emitted chain. Absent is treated as true. */
  enabled?: boolean;
  /** Per-parameter automation curves, keyed by the param's positional index.
   *  A curve with ≥2 points overrides the static `params[i]` at emit time
   *  (emitted as `kind(…, line { … }, …)`). */
  param_automation?: Record<number, AutoPoint[]>;
  /** Moving sources on the effect's values, such as an LFO on a cutoff.
   *  Absent or empty means none. See `modulators.ts`. */
  modulators?: Modulator[];
}

/** How fast a modulator runs: in Hz, or one cycle per `beats` beats. */
export type ModRate = { hz: number } | { beats: number };

/** The waves an LFO plays. */
export type LfoShape = "sine" | "triangle" | "square" | "saw up" | "saw down";

/** A moving source. An LFO, Random and Steps move from -1 to 1. A follower
 *  moves from 0 to 1 with the level of a track (`track`, its id) or a bus
 *  (`bus`, its name). */
export type ModSource =
  | { kind: "lfo"; rate: ModRate; shape: LfoShape; phase: number; free: boolean }
  | { kind: "random"; rate: ModRate; smooth_ms: number; seed: number }
  | { kind: "steps"; rate: ModRate; values: number[] }
  | { kind: "follow"; track?: number; bus?: string; attack_ms: number; release_ms: number };

/** One value a modulator moves: the effect's value `param`, by `amount` in
 *  the value's terms (octaves, dB or percent of its range). */
export interface ModTarget { param: number; amount: number }

/** A moving source on one or more values of one effect. */
export interface Modulator { source: ModSource; targets: ModTarget[] }

/** A synth "sculpt" parameter a {@link MacroMapping} can drive. Each resolves,
 *  at knob-turn time, into an edit of the track's instrument expression string
 *  (filter cutoff/resonance, ADSR stage, wavetable morph) — see `macros.ts`. */
export type SynthMacroParam =
  | "cutoff"
  | "resonance"
  | "attack"
  | "decay"
  | "sustain"
  | "release"
  | "morph";

/** One target of a {@link Macro}: a single parameter the knob sweeps across
 *  [`min`, `max`]. `kind: "effect"` points at `Track.effects[effect].params[param]`;
 *  `kind: "synth"` points at a `synthParam` written into `Track.instrument`.
 *  `kind: "sound"` points at value `param` of effect `effect` inside the
 *  sound, written into `Track.instrument`. */
export interface MacroMapping {
  kind: "effect" | "synth" | "sound";
  /** For `kind: "effect"` — index into `Track.effects`. For `kind: "sound"`,
   *  the index among the effects inside the sound. */
  effect?: number;
  /** For `kind: "effect"` and `"sound"` — positional param index within that effect. */
  param?: number;
  /** For `kind: "synth"` — which sculpt param to drive. */
  synthParam?: SynthMacroParam;
  /** Param value at knob position 0. */
  min: number;
  /** Param value at knob position 1. `min > max` inverts the mapping. */
  max: number;
}

/** A macro knob (sprint 571): one 0..1 position that sweeps a set of underlying
 *  params at once. A pure DAW-layer construct — turning the knob resolves each
 *  mapping to a concrete value and writes it into the track's effect params /
 *  instrument string, so the emitted Lovelace carries only the resolved numbers
 *  (the language is unchanged). The mappings + `value` persist in the session so
 *  the abstraction survives save/load. */
export interface Macro {
  /** Display name ("Brightness", "Movement", …). */
  name: string;
  /** Current knob position, 0..1. */
  value: number;
  /** The params this knob drives, each with its own range. */
  mappings: MacroMapping[];
  /** MIDI CC "learn" binding (sprint 579): the controller number (0..127) whose
   *  value turns this knob live (value/127 → position). `undefined` = unbound.
   *  Persists with the macro so the hardware mapping survives save/load. Only
   *  the armed track's bound macros respond to incoming CC. */
  cc?: number;
}

export interface Track {
  id: number;
  name: string;
  instrument: string;
  /** The original `synth` identifier this track's instrument came from when the
   *  track maps 1:1 to a named synth in the imported `.lace` (Phase 0.2). The
   *  emitter names the per-track synth after it instead of regenerating
   *  `s_<id>`. For a graph synth it points at a {@link GraphSynth} by name.
   *  `undefined` for UI-authored tracks / inline instruments. */
  source_synth?: string;
  clips: Clip[];
  muted?: boolean;
  solo?: boolean;
  /** Linear gain factor. 1.0 = unity. */
  volume?: number;
  /** Stereo pan. -1 = full left, 0 = centre, +1 = full right. */
  pan?: number;
  /** Transpose all the track's notes by this many semitones. */
  transpose?: number;
  /** Post-instrument effect chain, applied in order. When `effect_chain_id` is
   *  set, this is ignored in favour of the shared chain. */
  effects?: EffectSpec[];
  /** When set, the track uses a shared {@link EffectChain} (`Session.effect_chains`)
   *  by reference instead of its own positional `effects` copy (Tier 1.3) —
   *  edit-once-update-all. Detaching copies the chain back into `effects` and
   *  clears this. `undefined` → the track owns its own `effects`. */
  effect_chain_id?: number;
  /** Per-track swing override (Tier 1.4). `undefined` → inherit the session-global
   *  {@link Session.swing}; a number (0 straight … 1 max) overrides it for this
   *  track. Emitted as `|> swing(n)` on the track's section line. */
  swing?: number;
  /** Aux sends routing a copy of this track's signal into buses (Tier 3.2). */
  sends?: Send[];
  /** Optional colour (CSS hex) overriding the positional auto-colour in the
   *  arrangement / mixer / piano roll. Cosmetic — not used by the emitter. */
  color?: string;
  /** When true, the track renders as a slim "mini-view" in the arrangement
   *  (just name + mute/solo). Cosmetic — playback is unaffected. */
  collapsed?: boolean;
  /** Per-track row height in px when expanded (drag the header's bottom edge
   *  to set). When unset, falls back to the default; `collapsed` overrides
   *  this entirely. Cosmetic — playback is unaffected. */
  height?: number;
  /** When true, the track's clips can't be moved / resized / created from the
   *  arrangement lane; context-menu actions (mute, delete, unlock) still work,
   *  so you can always recover. Playback is unaffected. */
  locked?: boolean;
  /** When true, this is a *group* (folder) track — a container with no
   *  instrument or clips of its own. Its mute / solo / volume fold into its
   *  member tracks at emit time. For a group track, `collapsed` means "member
   *  tracks hidden" rather than the mini-view. */
  is_group?: boolean;
  /** The id of the group (folder) track this track belongs to, if any. Group
   *  tracks themselves are never nested (`group_id` is unset for a group). */
  group_id?: number;
  /** Parameter automation curves, keyed by parameter name (`"volume"`,
   *  `"pan"`). When a curve has ≥2 points it overrides the static value at emit
   *  time (emitted as `|> volume(line { … })`). */
  automation?: Record<string, AutoPoint[]>;
  /** Which automation curve (param name) is shown overlaid on this track's
   *  lane in the arrangement, if any. Cosmetic UI state. */
  automation_view?: string;
  /** Per-track timing offset (beats; negative = earlier, positive = later).
   *  Applied at emit time as a shift on every clip's note start, with the
   *  resulting absolute start clamped at 0. Default 0. */
  delay_beats?: number;
  /** When true, the track is exempt from solo — it stays audible even when
   *  other tracks are soloed (the "click-track" override). Mute still works. */
  solo_defeat?: boolean;
  /** When true, the whole FX chain is bypassed at emit time (kept in the rack
   *  so it can be flipped back on). Useful for A/B-ing dry vs processed. */
  fx_bypass?: boolean;
  /** Free-form notes for the track (a few sentences max, in practice).
   *  Cosmetic — the emitter and MIDI export ignore it. */
  notes?: string;
  /** Short display icon — an emoji or 1-2 characters shown next to the
   *  track name in the arrangement / mixer. Cosmetic; emit / MIDI export
   *  ignore it. */
  icon?: string;
  /** When true, this track's clips open in the piano roll's *drum view* by
   *  default: rows are labeled with GM drum-kit names, the kit rows are
   *  visually centred, and step mode auto-enables. Cosmetic — playback /
   *  emit / MIDI export unaffected. */
  drum_view?: boolean;
  /** Macro knobs (sprint 571) — up to 4 per track, each sweeping a set of
   *  effect / synth params from one 0..1 position. A pure DAW-layer construct:
   *  the emitter ignores these (their resolved values already live in `effects`
   *  / `instrument`); persisted so the mappings survive save/load. */
  macros?: Macro[];
}

/** Interpolation shape of an automation segment (Tier 2.4). Mirrors exactly the
 *  envelope easings the Lovelace runtime honours for `curve(easing) { … }`:
 *  `linear` (the `line { … }` form, default), `exponential`, `logarithmic`, and
 *  `step` (sample-and-hold). The runtime supports no other shape, so this is the
 *  complete set the emitter can render without silent flattening. (Bezier is a
 *  deferred separable item per the design doc.) Serialized snake_case to match
 *  the Rust `CurveKind`. */
export type CurveKind = "linear" | "exponential" | "logarithmic" | "step";

/** One breakpoint of a parameter-automation curve. `beat` is the absolute
 *  timeline position (in beats, 0-based); `value` is the parameter value there.
 *  `curve` is the interpolation shape *from this point to the next* (Tier 2.4);
 *  absent ⇒ `"linear"`. */
export interface AutoPoint {
  beat: number;
  value: number;
  curve?: CurveKind;
}

/** A named position on the arrangement timeline (a "locator"). Cosmetic /
 *  navigational — not used by the emitter. `bar` is 0-based. */
export interface Marker {
  id: number;
  bar: number;
  name: string;
  /** Optional flag colour (CSS hex) overriding the shared default. Cosmetic. */
  color?: string;
}

/** A named, reusable pattern (Tier 1.1): a self-contained musical cell shared by
 *  one or more {@link Clip}s. The unit of structural reuse — editing a pattern
 *  updates every clip that references it (edit-once-update-all). */
export interface Pattern {
  /** Stable id referenced by `Clip.pattern_id`. */
  id: number;
  /** The original `.lace` `pattern <name>` identifier, carried for the round
   *  trip. `undefined` for UI-authored patterns (emitter falls back to
   *  `pat_<id>`). */
  source_name?: string;
  /** Shared note content, positioned relative to the pattern's own start (in
   *  beats). Natively polyphonic. */
  notes: Note[];
  /** Musical length in beats (drives the trailing rest in the emitted body and
   *  the default span of a referencing clip). */
  length_beats: number;
  /** Phrase-first display name. `source_name` remains the imported Lace name. */
  name?: string;
  /** Shared sound used by this phrase, overriding the placement track's legacy sound. */
  instrument_id?: number;
  /** Position in the phrase canvas; independent of arrangement placements. */
  canvas_position?: { x: number; y: number };
  /** Sample expression for an audio phrase. Audio phrases do not accept note instruments. */
  audio?: string;
}

/** A sound. The phrases of one track play it, or one phrase on the canvas
 *  (see `ownership.ts`). */
export interface InstrumentDefinition {
  id: number;
  name: string;
  expression: string;
  kind: "melodic" | "drums";
  /** A sound kept on the canvas shelf to start new sounds from. It plays
   *  nothing itself: a phrase that uses it gets a copy. */
  library?: boolean;
}

/** One mid-song tempo (and optionally time-signature) change (Tier 2.1). From
 *  `bar` until the next change (or the song end) the song plays at `bpm`. */
export interface TempoChange {
  /** 0-based bar this change takes effect on. A change at bar 0 is redundant
   *  with the static `bpm`/`time_signature` and is not produced. */
  bar: number;
  /** Beats-per-minute from `bar` onward. */
  bpm: number;
  /** New time signature from `bar` onward, when this change also switches the
   *  meter. `undefined` ⇒ the current meter continues. */
  time_signature?: [number, number];
}

/** A named, reusable effect chain (Tier 1.3): an ordered list of effects that
 *  one or more tracks share by reference (`Track.effect_chain_id`). Editing the
 *  chain updates every referencing track. Emitted inline per track (Lovelace has
 *  no shared-chain syntax) — the sharing lives in the model, not the `.lace`. */
export interface EffectChain {
  /** Stable id referenced by `Track.effect_chain_id`. */
  id: number;
  /** Optional human label (e.g. "Vocal Bus"). Cosmetic. */
  source_name?: string;
  /** The shared effect chain, emitted inline on every referencing track. */
  effects: EffectSpec[];
}

/** Per-section overrides of a track's mix transforms (Tier 2.2). Each field is
 *  optional: absent ⇒ fall back to the `Track`-level default within this
 *  section's bar range; present ⇒ use it. */
export interface SectionTransforms {
  /** Stereo pan override (-1 left … 1 right). */
  pan?: number;
  /** Linear gain override (1.0 = unity). */
  volume?: number;
  /** Transpose override (semitones). */
  transpose?: number;
  /** Swing override (0 straight … 1 max). */
  swing?: number;
}

/** A named region of the arrangement (Tier 2.2) — pure metadata over the flat
 *  clip timeline. It does NOT own clips; it records a bar range plus per-track
 *  transform overrides that apply within that range, so per-section mixing
 *  intent (verse vs chorus pan/level) survives. */
export interface Section {
  /** The `.lace` `section <name>` identifier, carried through the round trip. */
  name: string;
  /** 0-based bar this section starts on. */
  start_bar: number;
  /** Length of the section in bars. */
  length_bars: number;
  /** Per-track transform overrides, keyed by stringified `Track.id` (JSON object
   *  keys are strings — mirrors the Rust `HashMap<u32, SectionTransforms>`). A
   *  track absent here (or all-`undefined`) uses its track-level defaults. */
  track_overrides?: Record<string, SectionTransforms>;
}

/** A bus (Tier 3.1): a named summing node over input tracks that owns an FX
 *  chain. While unmodified it re-emits verbatim from `source` (byte-identical);
 *  once a UI edits it (`modified = true`, or a UI-authored bus with no `source`)
 *  it synthesizes from the fields. */
export interface Bus {
  id: number;
  /** The `.lace` `bus <name>` identifier — the key master-mix / duck reference. */
  name: string;
  /** `Track.id` of each input track summed into this bus, in source order. Empty
   *  for a send-only bus fed by `send()`. */
  inputs?: number[];
  /** The bus FX chain, in order. */
  effects?: EffectSpec[];
  /** Verbatim `.lace` source of the original `bus { … }` block. EMIT AUTHORITY
   *  while `modified` is false. `undefined` for a UI-authored bus. */
  source?: string;
  /** Set true once a UI edits the bus, flipping emit from verbatim `source` to
   *  synthesized-from-fields. */
  modified?: boolean;
}

/** One row of the master mix-matrix (Tier 3.1): a bus summed into the master at
 *  a given gain. */
export interface MasterMixEntry {
  /** The referenced bus name (matches a `Bus.name`). */
  bus: string;
  /** Per-bus gain in decibels (e.g. -1db → -1.0). */
  gain_db: number;
}

/** An aux send (Tier 3.2): routes a copy of the owning track's signal into a
 *  bus. Lives on the source track (`Track.sends`). Verbatim while unmodified. */
export interface Send {
  /** Destination bus NAME (matches a `Bus.name`). */
  bus: string;
  /** Optional send gain in dB. `undefined` ⇒ no gain syntax (omitted on emit). */
  gain_db?: number;
  /** Verbatim `.lace` `send(...)` source. EMIT AUTHORITY while `modified` false. */
  source?: string;
  /** Set true once a UI edits the send. */
  modified?: boolean;
}

/** A sidechain duck rule (Tier 3.3): `trigger`'s signal drives a gain reduction
 *  (`amount_db`) on `target`, shaped by attack/release. References buses/tracks
 *  by name. Verbatim while unmodified. */
export interface Duck {
  /** Bus/track NAME whose signal drives the ducking. */
  trigger: string;
  /** The pitch of the one kit pad of `trigger` the duck listens to, like 36
   *  for the pad on C2. Absent: the duck listens to all of `trigger`. */
  trigger_pad?: number;
  /** Bus/track NAME whose level is reduced when `trigger` is loud. */
  target: string;
  /** Gain reduction in dB (e.g. -4db → -4.0). */
  amount_db: number;
  /** Envelope attack in ms. `undefined` when omitted in source. */
  attack_ms?: number;
  /** Envelope release in ms. `undefined` when omitted in source. */
  release_ms?: number;
  /** Verbatim `.lace` `duck { … }` source. EMIT AUTHORITY while `modified` false. */
  source?: string;
  /** Set true once a UI edits the duck. */
  modified?: boolean;
}

/** One `node <name> = <value>` declaration inside a {@link GraphSynth}. `value`
 *  is the node's expression as source text (Tier 4.1 decision). */
export interface GraphNode {
  name: string;
  value: string;
}

/** One `mod <name> = <value>` declaration inside a {@link GraphSynth}. Same shape
 *  as {@link GraphNode}; distinct so the `mod` keyword survives synthesized emit. */
export interface GraphMod {
  name: string;
  value: string;
}

/** A graph-form synth body (Tier 4.1): `synth NAME { node…; mod…; out = … }`,
 *  modelled as an editable node graph (names + per-node source-text expressions
 *  + the `out` expression). The referencing track points at it via
 *  `Track.source_synth`. Verbatim while unmodified; synthesizes from fields once
 *  edited. */
export interface GraphSynth {
  /** The `synth <name>` identifier; matches a `Track.source_synth`. */
  name: string;
  /** `node <name> = <value>` declarations, in source order. */
  nodes?: GraphNode[];
  /** `mod <name> = <value>` declarations, in source order. */
  mods?: GraphMod[];
  /** The `out = <expr>` expression as source text. */
  out?: string;
  /** Verbatim `.lace` source of the `synth NAME { … }` decl. EMIT AUTHORITY
   *  while `modified` false. `undefined` for a UI-authored graph synth. */
  source?: string;
  /** Set true once a UI edits the graph synth. */
  modified?: boolean;
}

/** The category of a {@link PreservedRegion}. Used for display + ordering; the
 *  `source` string is what round-trips. Serialized as the Rust enum variant
 *  names (PascalCase, no `rename_all`). */
export type PreservedKind =
  | "Bus"
  | "Master"
  | "Duck"
  | "Send"
  | "GraphSynth"
  | "RandomConst"
  | "MidSongCtx"
  | "Other";

/** One verbatim-preserved top-level `.lace` item (Phase 0). */
export interface PreservedRegion {
  kind: PreservedKind;
  /** Exact source text of the item, re-emitted byte-for-byte. */
  source: string;
  /** The construct's name where it has one (bus / graph synth name, etc.). */
  label?: string;
}

/** Lossless round-trip sidecar (Phase 0): verbatim source for `.lace` constructs
 *  the editable model doesn't yet represent, plus the original `song` name. */
export interface PreservedLace {
  regions?: PreservedRegion[];
  /** The original `song <name> { … }` identifier (else `daw_session`). */
  song_name?: string;
}

/** A plugin-package import emitted as a `from "<path>" import { <names> }` line. */
export interface LaceImport {
  path: string;
  names: string[];
}

export interface Session {
  bpm: number;
  time_signature: [number, number];
  tracks: Track[];
  /** Master output gain applied on top of each track's volume. 1.0 = unity. */
  master_volume?: number;
  /** Master stereo balance applied on top of each track's pan.
   *  -1 = full L, 0 = centre, +1 = full R. Folded additively into every
   *  track's `|> pan(…)` transform; the runtime clamps the sum to [-1, 1]. */
  master_pan?: number;
  /** Global swing/shuffle (0 = straight … 1 = max) — delays off-beat 8ths. */
  swing?: number;
  /** Named timeline positions (locators). */
  markers?: Marker[];
  /** Free-form project title. Falls back to the file name in the header. */
  title?: string;
  /** Author / artist (free-form). */
  author?: string;
  /** Free-form session notes (multi-line). */
  notes?: string;
  /** Linear gain for the metronome track during playback (0..1.5; default
   *  0.5). Persisted so projects with delicate mixes can mute / loud the click. */
  metronome_volume?: number;
  /** Master FX rack — applied to the final summed mix, post per-track FX
   *  and pan/volume. Emitted as `master { mix -> fx1 -> fx2 -> ... }`. The
   *  audio engine (Lovelace β.0 / PL-000009) runs the chain post-mix on
   *  both stereo channels, so a limiter / EQ here actually shapes the
   *  bounce. */
  master_effects?: EffectSpec[];
  /** Persisted playback loop region. Sprint 15 kept this as transport-only
   *  state; sprint 319 saves it into the project file so a re-opened
   *  project restores its loop. Absent means no loop on load. The emitter
   *  ignores it — it's a playback / UX cue, not part of the song. */
  loop_region?: LoopRegion;
  /** Which master FX param curve is shown in the master-automation panel.
   *  Format mirrors `Track.automation_view`: `"fx:<i>:<j>"` keys into
   *  `master_effects[i].param_automation[j]`. The data itself already lives
   *  on the EffectSpec — this is just the UI cue. Absent = panel closed. */
  master_automation_view?: string;
  /** When true, the master FX chain is bypassed at emit time (kept in the
   *  rack so it can be flipped back on). Mirrors `Track.fx_bypass`; useful
   *  for A/B-ing the bus with and without the master limiter / EQ. */
  master_fx_bypass?: boolean;
  /** When true, the master output is muted — emit folds 0 into every
   *  track's volume scale so the bounce is silent. The static
   *  `master_volume` is preserved (toggle is non-destructive). Mirrors
   *  `Track.muted` at the output stage. */
  master_muted?: boolean;
  /** Master-level parameter automation curves, keyed by param name (today
   *  only `"volume"`). When a curve has ≥2 points it overrides the static
   *  `master_volume`; the emitter appends an extra `|> volume(line {…})`
   *  to every track's transforms. */
  master_automation?: Record<string, AutoPoint[]>;
  /** Plugin packages this session pulls in (emitted as `from "…" import {…}`). */
  imports?: LaceImport[];
  /** Lossless round-trip sidecar (Phase 0) — verbatim source for `.lace`
   *  constructs not yet first-classed, plus the original song name. */
  preserved?: PreservedLace;
  /** Named, reusable patterns (Tier 1.1). Clips reference them by
   *  `Clip.pattern_id` for edit-once-update-all. */
  patterns?: Pattern[];
  /** Session-global sounds. Phrases select these by `Pattern.instrument_id`. */
  instruments?: InstrumentDefinition[];
  /** Mid-song tempo / time-signature changes (Tier 2.1). The static
   *  `bpm`/`time_signature` are the values at bar 0; this holds every
   *  subsequent change. */
  tempo_changes?: TempoChange[];
  /** Named, reusable effect chains (Tier 1.3), referenced by
   *  `Track.effect_chain_id`. */
  effect_chains?: EffectChain[];
  /** Authored sections (Tier 2.2) — named bar ranges with per-track transform
   *  overrides, a metadata layer over the flat clip timeline. */
  sections?: Section[];
  /** Buses (Tier 3.1) — named summing nodes over input tracks, each owning an
   *  FX chain. */
  buses?: Bus[];
  /** The master mix-matrix (Tier 3.1): per-bus gains summed into the master. */
  master_mix?: MasterMixEntry[];
  /** Sidechain duck rules (Tier 3.3). */
  ducks?: Duck[];
  /** Graph-form synth bodies (Tier 4.1) — editable node graphs. */
  graph_synths?: GraphSynth[];
}

export interface VideoDocument {
  source: string;
  path?: string;
}

/** One song's local timeline, timing, and mixer state inside a project. */
export interface SongDocument {
  id: number;
  name: string;
  canvas_position: { x: number; y: number };
  bpm: number;
  time_signature: [number, number];
  tracks: Track[];
  video?: VideoDocument;
  master_volume?: number;
  master_pan?: number;
  swing?: number;
  markers?: Marker[];
  metronome_volume?: number;
  master_effects?: EffectSpec[];
  loop_region?: LoopRegion;
  master_automation_view?: string;
  master_fx_bypass?: boolean;
  master_muted?: boolean;
  master_automation?: Record<string, AutoPoint[]>;
  preserved?: PreservedLace;
  tempo_changes?: TempoChange[];
  effect_chains?: EffectChain[];
  sections?: Section[];
  buses?: Bus[];
  master_mix?: MasterMixEntry[];
  ducks?: Duck[];
}

/** Canonical multi-song file. Session is only a projection of one selected song. */
export interface ProjectDocument {
  schema_version: 2;
  title?: string;
  author?: string;
  notes?: string;
  patterns: Pattern[];
  instruments: InstrumentDefinition[];
  imports: LaceImport[];
  graph_synths: GraphSynth[];
  songs: SongDocument[];
  next_song_id: number;
  /** Free occurrences. Missing means a legacy project awaiting one-time migration. */
  loose_placements?: LoosePlacement[];
}

export interface LoosePlacement {
  id: number;
  canvas_position: { x: number; y: number };
  clip: Clip;
  /** Meter of the source occurrence, preserving its musical duration on transfer. */
  beats_per_bar: number;
  source_song_id?: number;
  source_track_id?: number;
}

export interface LoopRegion {
  start_beats: number;
  end_beats: number;
  enabled: boolean;
}

export type PlayState = "stopped" | "paused" | "playing";

export interface TransportStateEvent {
  state: PlayState;
  position_samples: number;
  total_samples: number;
  sample_rate: number;
  channels: number;
  /** True while a streaming render is still filling the playback buffer ahead
   *  of the playhead (sprint 582). Optional for backward compatibility. */
  rendering?: boolean;
  /** The newest command number the engine has run. */
  serial: number;
  /** True when the song stopped at its end by itself, until the next Stop or start. */
  ended: boolean;
}

/** The notes a clip effectively contributes, positioned **relative to the
 *  clip's start** (in beats), with per-clip `transpose` baked into pitch,
 *  `gain` into velocity, looping expanded, and notes clamped to the clip's
 *  span. Mirrors the Rust `clip_note_events` so the UI and the emitter agree.
 *  (`muted` is the caller's concern — it's not applied here.) */
export function effectiveClipNotes(clip: Clip, beatsPerBar: number): Note[] {
  const EPS = 1e-9;
  const spanBeats = clip.length_bars * beatsPerBar;
  const xpose = clip.transpose ?? 0;
  const gain = clip.gain ?? 1;
  const fadeIn = Math.max(0, clip.fade_in_beats ?? 0);
  const fadeOut = Math.max(0, clip.fade_out_beats ?? 0);
  // Velocity multiplier for a note onset at `start` beats (within the whole
  // slot — fades span looped tiles). Mirrors the Rust `clip_note_events`.
  const fadeAt = (start: number): number => {
    let f = 1;
    if (fadeIn > EPS && start < fadeIn) f *= Math.max(0, Math.min(1, start / fadeIn));
    if (fadeOut > EPS) {
      const toEnd = spanBeats - start;
      if (toEnd < fadeOut) f *= Math.max(0, Math.min(1, toEnd / fadeOut));
    }
    return f;
  };
  const bake = (n: Note, offset: number): Note | null => {
    if (n.muted) return null;
    const start = offset + Math.max(0, n.start_beats);
    if (start >= spanBeats - EPS) return null;
    const end = Math.min(start + n.length_beats, spanBeats);
    if (end <= start + EPS) return null;
    return {
      ...n,
      pitch: Math.max(0, Math.min(127, n.pitch + xpose)),
      start_beats: start,
      length_beats: end - start,
      velocity: Math.max(0, Math.min(1, n.velocity * gain * fadeAt(start))),
    };
  };
  if (!clip.loop) {
    return clip.notes.map((n) => bake(n, 0)).filter((n): n is Note => n !== null);
  }
  const contentEnd = clip.notes.reduce(
    (m, n) => (n.muted ? m : Math.max(m, Math.max(0, n.start_beats) + Math.max(0, n.length_beats))),
    0,
  );
  if (contentEnd <= EPS) return [];
  const unit = clip.loop_unit_beats != null && clip.loop_unit_beats > EPS
    ? clip.loop_unit_beats
    : Math.max(beatsPerBar, Math.ceil(contentEnd / beatsPerBar) * beatsPerBar);
  const out: Note[] = [];
  for (let off = 0; off < spanBeats - EPS; off += unit) {
    for (const n of clip.notes) {
      const b = bake(n, off);
      if (b) out.push(b);
    }
  }
  return out;
}

export function sessionLengthBeats(session: Session): number {
  const beatsPerBar = session.time_signature[0];
  const bars = session.tracks
    .flatMap((t) => t.clips)
    .reduce((m, c) => Math.max(m, Math.ceil(c.start_bars + c.length_bars)), 0);
  return Math.max(bars, 1) * beatsPerBar;
}
