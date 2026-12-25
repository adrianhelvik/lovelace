use serde::{Deserialize, Serialize};

use crate::song_text::Idents;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub bpm: f64,
    pub time_signature: (u8, u8),
    pub tracks: Vec<Track>,
    /// The master fader: linear gain after the master effects, emitted as
    /// `-> fader(x)` at the end of the master chain. 1.0 = unity. Default 1.0
    /// (also fills in for older project files).
    #[serde(default = "default_volume")]
    pub master_volume: f64,
    /// Master stereo balance applied on top of each track's own pan.
    /// -1.0 = full left, 0.0 = centre, 1.0 = full right. Default 0
    /// (centre). Folded into every track's emitted `|> pan(…)`
    /// transform — Lovelace's `|> pan(N)` composes additively, so the
    /// master pan shifts every track's L/R balance by the same
    /// amount (clamped to [-1, 1] at the runtime side).
    #[serde(default)]
    pub master_pan: f64,
    /// Global swing/shuffle amount (0 = straight, 1 = max). Applied at emit
    /// time as a `|> swing(amount)` transform on every (non-metronome) track,
    /// which delays off-beat eighth-note starts. Default 0.
    #[serde(default)]
    pub swing: f64,
    /// Named timeline positions ("locators"). Purely navigational — the
    /// emitter ignores them. (`#[serde(default)]` fills in an empty list for
    /// older project files.)
    #[serde(default)]
    pub markers: Vec<Marker>,
    /// Project title (free-form). Shown in the header and used as a fallback
    /// when the project hasn't been saved yet. Cosmetic — the emitter ignores it.
    #[serde(default)]
    pub title: Option<String>,
    /// Author / artist name (free-form). Cosmetic — the emitter ignores it.
    #[serde(default)]
    pub author: Option<String>,
    /// Free-form session notes (multi-line). Cosmetic — the emitter ignores it.
    #[serde(default)]
    pub notes: Option<String>,
    /// Linear gain for the metronome track when active (default 0.5). 0.0
    /// renders the click silent; 1.0 = the same level as a track at unity.
    #[serde(default = "default_metronome_volume")]
    pub metronome_volume: f64,
    /// Master FX chain — applied to the final summed mix, post per-track
    /// FX and pan/volume. Emitted as `master { mix -> fx1 -> fx2 -> ... }`
    /// at the end of the lace program when non-empty. Lovelace β.0
    /// (PL-000009) wired this through to the audible output, so a
    /// limiter / compressor / EQ here actually shapes the bounce.
    #[serde(default)]
    pub master_effects: Vec<EffectSpec>,
    /// Persisted loop region — sprint 15 introduced a transport-only loop
    /// bracket on the ruler; sprint 319 wired it into the project file so a
    /// saved project re-opens at the same loop. `None` (or absent in older
    /// project files) means no loop on load. Emitter ignores it — it's a
    /// playback / UX cue, not part of the audible song.
    #[serde(default)]
    pub loop_region: Option<LoopRegion>,
    /// Which master FX param curve is shown in the master-automation panel —
    /// mirrors `Track.automation_view`. Format: `"fx:<i>:<j>"` indexing into
    /// `master_effects[i].param_automation[j]`. The curve data itself lives
    /// on the EffectSpec; this field is a UI cue and is persisted so the
    /// panel stays open across reloads. Absent = panel closed. Emitter
    /// ignores it.
    #[serde(default)]
    pub master_automation_view: Option<String>,
    /// When true, the master FX chain is bypassed at emit time (kept in the
    /// rack so it can be flipped back on). Mirrors per-track `fx_bypass` —
    /// the master counterpart, useful for A/B-ing the mix with and without
    /// the limiter / glue-compressor / EQ riding the bus.
    #[serde(default)]
    pub master_fx_bypass: bool,
    /// Master-level parameter automation curves, keyed by parameter name
    /// (`"volume"`, `"pan"`). A volume curve with ≥2 points replaces the
    /// static `master_volume` as the master fader: `-> fader(line { … })` at
    /// the end of the master chain. A pan curve is added to every track's pan.
    /// `#[serde(default)]` keeps older project files round-tripping.
    #[serde(default)]
    pub master_automation: std::collections::HashMap<String, Vec<AutoPoint>>,
    /// When true, the master output is muted: the master fader is emitted as
    /// `fader(0)`, so the bounce is silent. The static `master_volume` keeps
    /// its value, so unmuting restores the previous level. Mirrors per-track
    /// `Track.muted` at the master stage.
    #[serde(default)]
    pub master_muted: bool,
    /// Plugin packages this session pulls in. Each becomes a
    /// `from "<path>" import { <names> }` line at the top of the emitted lace
    /// program, resolved at render time against the plugins directory. The
    /// frontend adds an entry when a track adopts a plugin instrument/effect.
    /// `#[serde(default)]` keeps older project files loading.
    #[serde(default)]
    pub imports: Vec<LaceImport>,
    /// Lossless round-trip sidecar (Phase 0 of the lossless-shared-model arc).
    /// Carries verbatim source for `.lace` constructs the editable model does
    /// not yet represent (`bus`/`master`/`duck`/`send`/graph synths/mid-song
    /// tempo/`random(…)` consts) plus the original `song` identifier, so an
    /// import → save round trip re-emits those regions character-for-character
    /// instead of dropping or corrupting them. Empty for sessions authored
    /// entirely in the UI; `#[serde(default)]` keeps older project files
    /// loading unchanged.
    #[serde(default)]
    pub preserved: PreservedLace,
    /// Named, reusable patterns (Tier 1.1 of the lossless-shared-model arc).
    /// A `.lace` `pattern <name> = { … }` decl reused across N sections becomes
    /// ONE `Pattern` here plus N [`Clip`]s that reference it by id
    /// (`Clip.pattern_id`) — instead of N independent copies of the notes. This
    /// is the structural reuse the language exists to express, made first-class
    /// so the frontend can implement edit-once-update-all. Empty for sessions
    /// with no shared patterns (every clip standalone); `#[serde(default)]`
    /// keeps older project files loading unchanged. See
    /// `planning/design-docs/tier1.1-named-patterns.md`.
    #[serde(default)]
    pub patterns: Vec<Pattern>,
    /// Shared sound definitions referenced by phrase instrument ids.
    #[serde(default)]
    pub instruments: Vec<InstrumentDefinition>,
    /// Mid-song tempo / time-signature changes (Tier 2.1 of the
    /// lossless-shared-model arc). The static `bpm` / `time_signature` are the
    /// values in force at bar 0; this timeline holds every *subsequent* change,
    /// each pinned to the 0-based `bar` it takes effect on. Empty for a
    /// constant-tempo song. The importer captures every mid-song `ctx tempo` /
    /// `ctx time` inside the `song { … }` block (which Phase 0's top-level
    /// passthrough couldn't reach); the emitter writes each change as one
    /// `tempo 98 at bar(8)` or `time 3/4 at bar(16)` line, and the engine
    /// plays every track across it. `#[serde(default)]` keeps older project
    /// files loading unchanged.
    #[serde(default)]
    pub tempo_changes: Vec<TempoChange>,
    /// Named, reusable effect chains (Tier 1.3 of the lossless-shared-model
    /// arc). A chain is a `Vec<EffectSpec>` that one or more tracks can
    /// REFERENCE by id (`Track.effect_chain_id`) instead of each carrying its
    /// own positional `Track.effects` copy — giving the same edit-once-update-all
    /// reuse Tier 1.1 gives patterns. Lovelace has no shared-effect-chain syntax
    /// (effects are an inline `-> fx -> fx` tail per track), so the emitter
    /// still emits the chain *inline* on every referencing track — that inline
    /// form is the lossless emission. Empty for sessions with no shared chains;
    /// `#[serde(default)]` keeps older project files loading unchanged. See
    /// `planning/design-docs/tier1.3-effect-chains.md`.
    #[serde(default)]
    pub effect_chains: Vec<EffectChain>,
    /// Authored sections (Tier 2.2 of the lossless-shared-model arc). A
    /// `Section` is a *metadata layer over the flat clip timeline*: a named bar
    /// range plus per-track transform overrides. The clips stay flat on the
    /// timeline exactly as before — a section just records "in bars
    /// `[start_bar, start_bar+length_bars)`, track `T` is panned/levelled/etc.
    /// like *this*". `Track.pan`/`volume`/`transpose`/`swing` remain the
    /// track-level defaults; a section override layers on top within its range.
    ///
    /// This is what makes per-section mixing intent survive: a track panned one
    /// way in the verse and another in the chorus (e.g. `05_switchback.lace`'s
    /// `stack_track |> pan(-0.08)` / `hats_d_track |> pan(0.20)` in the DnB
    /// sections only) records each section's own value instead of the old
    /// "first-win" collapse that bled one section's pan onto the whole track.
    ///
    /// Composes with Tier 2.1 tempo changes at emit time: the emitter splits the
    /// timeline at the *union* of section boundaries and tempo-change bars, so a
    /// tempo segment and a section are reconciled (never duplicated in storage —
    /// `tempo_changes` stays a flat sidecar). Empty for sessions with no authored
    /// per-section transforms; `#[serde(default)]` keeps older project files
    /// loading unchanged. See
    /// `planning/design-docs/tier2.2-section-transforms.md`.
    #[serde(default)]
    pub sections: Vec<Section>,
    /// Buses (Tier 3.1 of the lossless-shared-model arc). A `.lace`
    /// `bus NAME { inputs: [...] -> fx -> fx }` block becomes one [`Bus`]: a
    /// named summing node over a set of input tracks (by [`Track::id`]) that
    /// owns its own FX chain. This is the first-class, *introspectable* form of
    /// what Phase 0 could only keep as an opaque preserved region.
    ///
    /// EMIT AUTHORITY: while a bus is unmodified (`Bus::modified == false` and
    /// `Bus::source` is `Some`), it re-emits **verbatim from its source span** —
    /// byte-identical, exactly as Phase 0 did. The model fields are populated in
    /// parallel for introspection / future editing. A bus with no source span
    /// (UI-authored) or flagged `modified` synthesizes its `.lace` from the
    /// fields. Because there is no bus-editing UI yet, every imported bus stays
    /// unmodified ⇒ the byte-identical round trip is preserved.
    ///
    /// Empty for sessions with no buses; `#[serde(default)]` keeps older project
    /// files loading unchanged. See `planning/design-docs/tier3.1-buses.md`.
    #[serde(default)]
    pub buses: Vec<Bus>,
    /// The master mix-matrix (Tier 3.1). A `.lace`
    /// `master { mix [bus_a: -1db, …] -> fx }` block's `mix [...]` becomes this
    /// list of (bus-name, gain-dB) pairs — the master sums the named buses at the
    /// given per-bus gains, then applies [`Session::master_effects`]. Distinct
    /// from the DAW's simpler implicit "sum everything" master: an explicit
    /// per-bus matrix. Empty when the imported `master` had no `mix [...]` matrix
    /// (or the session is UI-authored with the implicit master). While the
    /// original `master` block is preserved + unmodified it re-emits verbatim;
    /// `master_mix` drives the synthesized path. `#[serde(default)]` keeps older
    /// project files loading unchanged.
    #[serde(default)]
    pub master_mix: Vec<MasterMixEntry>,
    /// Sidechain duck rules (Tier 3.3). A `.lace` `duck { trigger: … target: …
    /// amount: …db attack: …ms release: …ms }` block becomes one [`Duck`]: a
    /// first-class, introspectable sidechain rule referencing buses/tracks BY
    /// NAME (anchored by the Tier 3.1 `buses` model). While unmodified each duck
    /// re-emits its verbatim `source` byte-identically; a UI-authored / edited
    /// duck synthesizes the block from the fields. Empty for sessions with no
    /// ducking; `#[serde(default)]` keeps older project files loading unchanged.
    /// See `planning/design-docs/tier3.2-3.3-sends-duck.md`.
    #[serde(default)]
    pub ducks: Vec<Duck>,
    /// Graph-form synth bodies (Tier 4.1). A `.lace`
    /// `synth NAME { node…; mod…; out = … }` graph synth becomes one
    /// [`GraphSynth`]: a first-class, introspectable, editable node graph
    /// (node/mod names + each value's source-text expression + the `out`
    /// expression). The referencing track keeps pointing at it by name via
    /// [`Track::source_synth`]. While unmodified each graph synth re-emits its
    /// verbatim `source` byte-identically (exactly as the Phase-0 preserved
    /// region did); a UI-authored / edited graph synth synthesizes the
    /// `synth NAME { … }` block from the model fields. Empty for sessions with
    /// no graph synths; `#[serde(default)]` keeps older project files loading
    /// unchanged. See `planning/design-docs/tier4.1-graph-synths.md`.
    #[serde(default)]
    pub graph_synths: Vec<GraphSynth>,
}

/// A graph-form synth body (Tier 4.1): a structured, editable node graph parsed
/// from a `.lace` `synth NAME { node…; mod…; out = … }` declaration. Each node /
/// mod value and the `out` are kept as **source-text expressions** (the language
/// allows arbitrary exprs; a full structured expr AST model is deferred — see the
/// design doc) — enough for an editable node graph AND a lossless emit. See
/// [`Session::graph_synths`] for the verbatim-vs-model emit rule. (No `PartialEq`:
/// kept symmetric with `Bus`, and graph-synth equality isn't needed.)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GraphSynth {
    /// The `.lace` `synth <name>` identifier. Also the key the referencing
    /// track's [`Track::source_synth`] points at, and the preserved-region label
    /// the emit path matches against.
    pub name: String,
    /// `node <name> = <value>` declarations, in source order.
    #[serde(default)]
    pub nodes: Vec<GraphNode>,
    /// `mod <name> = <value>` declarations, in source order. Kept distinct from
    /// nodes so the `node` vs `mod` keyword survives the synthesized emit.
    #[serde(default)]
    pub mods: Vec<GraphMod>,
    /// The `out = <expr>` expression as source text.
    #[serde(default)]
    pub out: String,
    /// Verbatim `.lace` source of the original `synth NAME { … }` decl, captured
    /// on import. While `modified` is false this is the EMIT AUTHORITY —
    /// re-emitted byte-for-byte (the Phase-0 byte-identical round trip). `None`
    /// for a UI-authored graph synth (always synthesized from the fields).
    #[serde(default)]
    pub source: Option<String>,
    /// Set true when the graph synth has been edited away from its imported
    /// source, so emit switches from verbatim `source` to synthesized-from-
    /// fields. Older `.lvld` files and UI-authored graph synths default false.
    #[serde(default)]
    pub modified: bool,
}

/// One `node <name> = <value>` declaration inside a [`GraphSynth`]. `value` is
/// the node's expression as source text (see the Tier 4.1 design-doc decision).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct GraphNode {
    pub name: String,
    pub value: String,
}

/// One `mod <name> = <value>` declaration inside a [`GraphSynth`]. Same shape as
/// [`GraphNode`]; a distinct type so the `mod` keyword survives synthesized emit.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct GraphMod {
    pub name: String,
    pub value: String,
}

/// A bus (Tier 3.1): a named summing node over input tracks that owns an FX
/// chain. See [`Session::buses`] for the verbatim-vs-model emit rule. (No
/// `PartialEq`: `EffectSpec` carries `f64` automation curves and doesn't derive
/// it; bus equality isn't needed.)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Bus {
    pub id: u32,
    /// The `.lace` `bus <name>` identifier. Also the key the master mix-matrix
    /// (and future `duck`) reference this bus by.
    pub name: String,
    /// [`Track::id`] of each input track summed into this bus, in source order.
    /// Empty for a send-only bus (`inputs: []`), fed later by `send()` (3.2).
    #[serde(default)]
    pub inputs: Vec<u32>,
    /// The bus FX chain, in order. Emitted as `-> kind(p1, p2, …)` per effect on
    /// the synthesized path; the verbatim path emits the original `source`
    /// instead. Populated for introspection even while emit is verbatim.
    #[serde(default)]
    pub effects: Vec<EffectSpec>,
    /// Verbatim `.lace` source of the original `bus { … }` block, captured on
    /// import (keyword through closing brace). While `modified` is false this is
    /// the EMIT AUTHORITY — re-emitted byte-for-byte. `None` for a UI-authored
    /// bus (always synthesized from the fields).
    #[serde(default)]
    pub source: Option<String>,
    /// Set true when the bus has been edited away from its imported source, so
    /// emit switches from verbatim `source` to synthesized-from-fields. Older
    /// `.lvld` files and UI-authored buses default false.
    #[serde(default)]
    pub modified: bool,
}

/// One row of the master mix-matrix (Tier 3.1): a bus summed into the master at
/// a given gain. See [`Session::master_mix`].
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct MasterMixEntry {
    /// The referenced bus name (matches a [`Bus::name`]).
    pub bus: String,
    /// Per-bus gain in decibels (e.g. `-1db` → `-1.0`).
    pub gain_db: f64,
}

/// A named region of the arrangement (Tier 2.2). Pure metadata over the flat
/// clip timeline — it does NOT own clips; it records a bar range and per-track
/// transform overrides that apply within that range. See [`Session::sections`].
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Section {
    /// The `.lace` `section <name>` identifier, carried through for the round
    /// trip (the emitter reuses it as the segment section name where it can).
    pub name: String,
    /// 0-based bar this section starts on. Matches `Clip.start_bars` /
    /// `TempoChange.bar` / `Marker.bar`.
    pub start_bar: f64,
    /// Length of the section in bars.
    pub length_bars: f64,
    /// Per-track transform overrides, keyed by `Track.id`. A track absent from
    /// the map (or present with all-`None` fields) uses its track-level defaults
    /// for this section's bar range — so the common "same pan everywhere" case
    /// stores nothing here and emits the track default.
    #[serde(default)]
    pub track_overrides: std::collections::HashMap<u32, SectionTransforms>,
}

impl Section {
    /// Does this section carry any real per-track override? (An empty map, or a
    /// map of all-`None` entries, means "nothing to honour beyond the track
    /// defaults" — the emitter can ignore it.) Drives whether the presence of
    /// sections forces the segmented emit path.
    pub fn has_overrides(&self) -> bool {
        self.track_overrides.values().any(|t| !t.is_empty())
    }
}

/// Per-section overrides of a track's mix transforms (Tier 2.2). Each field is
/// `Option`: `None` = "no override here, fall back to the `Track`-level default
/// for this section's bar range"; `Some(v)` = "use `v` within this section".
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SectionTransforms {
    /// Stereo pan override (-1 left … 1 right). `None` → track default.
    #[serde(default)]
    pub pan: Option<f64>,
    /// Linear gain override (1.0 = unity). `None` → track default.
    #[serde(default)]
    pub volume: Option<f64>,
    /// Transpose override (semitones). `None` → track default.
    #[serde(default)]
    pub transpose: Option<i32>,
    /// Swing override (0 straight … 1 max). `None` → track default.
    #[serde(default)]
    pub swing: Option<f64>,
}

impl SectionTransforms {
    /// True when every field is `None` — i.e. this carries no override at all.
    pub fn is_empty(&self) -> bool {
        self.pan.is_none() && self.volume.is_none() && self.transpose.is_none() && self.swing.is_none()
    }
}

/// A named, reusable effect chain (Tier 1.3): an ordered list of
/// [`EffectSpec`]s that one or more [`Track`]s share by reference
/// (`Track.effect_chain_id`). Editing the chain updates every track that
/// references it — the effect-chain analogue of the shared [`Pattern`]
/// (Tier 1.1). Because Lovelace has no shared-chain syntax, the emitter renders
/// the chain inline (`-> fx1 -> fx2 -> …`) on each referencing track's synth
/// body; the sharing lives in the model, not the `.lace` text.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EffectChain {
    /// Stable id referenced by `Track.effect_chain_id`.
    pub id: u32,
    /// Optional human label for the chain (shown in the UI; e.g. "Vocal Bus").
    /// Cosmetic — the emitter never writes it (no `.lace` construct carries it).
    /// `#[serde(default)]` keeps older project files loading.
    #[serde(default)]
    pub source_name: Option<String>,
    /// The shared effect chain, emitted inline (in order) on every referencing
    /// track exactly as `Track.effects` would be.
    pub effects: Vec<EffectSpec>,
}

/// One mid-song tempo (and optionally time-signature) change (Tier 2.1).
/// `bar` is the 0-based bar where the new values take effect; from that bar
/// until the next change (or the end of the song) the song plays at `bpm`.
/// `time_signature` is `Some` only when this change also switches the meter —
/// otherwise the meter in force before the change carries on.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
pub struct TempoChange {
    /// 0-based bar this change takes effect on. Matches `Clip.start_bars` /
    /// `Marker.bar`. A change at bar 0 is redundant with the static
    /// `bpm`/`time_signature` and is not produced by the importer.
    pub bar: f64,
    /// Beats-per-minute from `bar` onward.
    pub bpm: f64,
    /// New time signature from `bar` onward, when this change also switches the
    /// meter. `None` ⇒ the current meter continues.
    #[serde(default)]
    pub time_signature: Option<(u8, u8)>,
}

/// A sound. The phrases of one track play it, or one phrase on the canvas.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InstrumentDefinition {
    pub id: u32,
    pub name: String,
    pub expression: String,
    pub kind: InstrumentKind,
    /// A sound kept on the canvas to start new sounds from. It plays nothing
    /// itself: a phrase that uses it gets a copy.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub library: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum InstrumentKind {
    Melodic,
    Drums,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct CanvasPosition {
    pub x: f64,
    pub y: f64,
}

/// A named, reusable pattern: a self-contained musical cell shared by one or
/// more [`Clip`]s (Tier 1.1). The unit of structural reuse — editing a
/// `Pattern` updates every clip that references it (edit-once-update-all).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Pattern {
    /// Stable id referenced by `Clip.pattern_id`.
    pub id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instrument_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas_position: Option<CanvasPosition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<String>,
    /// The original `.lace` `pattern <name>` identifier, carried through so a
    /// round trip keeps the pattern's name (Phase-0-style identifier
    /// preservation). `None` for UI-authored patterns — the emitter falls back
    /// to `pat_<id>`. `#[serde(default)]` keeps older project files loading.
    #[serde(default)]
    pub source_name: Option<String>,
    /// The shared note content, positioned relative to the pattern's own start
    /// (in beats). Polyphony (chords / overlapping notes) is expressed directly
    /// — Lovelace patterns are natively polyphonic, so the emitter renders this
    /// as a single polyphonic pattern body rather than splitting it into voice
    /// lanes (see the design doc's voice-lane decision).
    pub notes: Vec<Note>,
    /// The pattern's musical length in beats (content length snapped to the
    /// grid by the importer). Drives the trailing rest in the emitted body and
    /// the default span of a referencing clip.
    pub length_beats: f64,
}

/// Verbatim `.lace` source the editable Session model can't represent yet,
/// plus the original `song` name. The keystone of the non-destructive round
/// trip: anything we can't (yet) turn into first-class UI state survives import
/// → save unchanged, as a read-only region. See
/// `planning/design-docs/phase0-preserved-regions.md`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PreservedLace {
    /// Unmapped top-level items, sliced verbatim from the imported source, in
    /// source order. Re-emitted character-for-character (after the generated
    /// synths/patterns/tracks, before `play(…)`) so name references like
    /// `send(track, bus)` still resolve.
    #[serde(default)]
    pub regions: Vec<PreservedRegion>,
    /// The original `song <name> { … }` identifier. The emitter uses it instead
    /// of regenerating `daw_session`, so a round trip keeps the song's identity.
    /// `None` for UI-authored sessions (emitter falls back to `daw_session`).
    #[serde(default)]
    pub song_name: Option<String>,
}

/// One verbatim-preserved top-level `.lace` item.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PreservedRegion {
    /// What kind of construct this was (drives UI display + lets the emitter
    /// order regions sensibly). Cosmetic to the round trip itself — the source
    /// is the load-bearing field.
    pub kind: PreservedKind,
    /// The exact source text of the item, sliced from the imported `.lace`
    /// (keyword through the closing brace / end of statement). Re-emitted
    /// byte-for-byte.
    pub source: String,
    /// The construct's name where it has one (`bus`/graph `synth` name, etc.),
    /// for UI display. `None` for anonymous items like `master`/`send`.
    #[serde(default)]
    pub label: Option<String>,
}

/// The category of a [`PreservedRegion`]. Used for display + ordering; the
/// `source` string is what actually round-trips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PreservedKind {
    /// `bus name { … }`
    Bus,
    /// `master { … }`
    Master,
    /// `duck { … }`
    Duck,
    /// A `send(track, bus)` routing statement.
    Send,
    /// A graph-form `synth name { node…; out = … }` body we can't yet model as
    /// a structured graph (0.3: must not corrupt into `saw(@pitch)`).
    GraphSynth,
    /// A top-level `const NAME = random(…)` (or other non-reducible VM const)
    /// (0.3: must not bake to a midpoint).
    RandomConst,
    /// Mid-song `ctx tempo = …` / `ctx time = …` changes the Session can't model.
    MidSongCtx,
    /// Any other unmapped top-level item.
    Other,
}

/// A plugin package import: which package, and which exported names to bring in.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LaceImport {
    /// Import path relative to the plugins directory — a package file stem such
    /// as `"bass"`. Emitted verbatim inside the `from "…"` clause.
    pub path: String,
    /// The exported device names imported from that package.
    pub names: Vec<String>,
}

/// Saved playback loop bracket. `start_beats < end_beats`; `enabled` may be
/// false even when the bracket is non-empty (the user has dimmed the loop
/// but kept the region around for later re-enable).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
pub struct LoopRegion {
    pub start_beats: f64,
    pub end_beats: f64,
    pub enabled: bool,
}

fn default_metronome_volume() -> f64 {
    0.5
}

/// A named position on the arrangement timeline. `bar` is 0-based; the UI
/// shows it 1-based.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Marker {
    pub id: u32,
    pub bar: f64,
    pub name: String,
    /// Optional CSS-hex colour override for the flag. `None` falls back to the
    /// shared default. Cosmetic — the emitter ignores markers entirely.
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Track {
    pub id: u32,
    pub name: String,
    /// Lovelace synth body inserted into `synth s_<id> { out = <body> }`.
    /// Example: `saw(@pitch) -> lpf(1000, 0.5)`.
    pub instrument: String,
    /// The original `synth` identifier this track's instrument came from, when
    /// the track maps 1:1 to a named synth in the imported `.lace` (Phase 0.2 —
    /// preserve user identifiers). The emitter uses it to name the per-track
    /// synth instead of regenerating `s_<id>`, so a round trip keeps the
    /// instrument's name. `None` for UI-authored tracks or inline instruments
    /// (emitter falls back to `s_<id>`). `#[serde(default)]` keeps older
    /// project files loading unchanged.
    #[serde(default)]
    pub source_synth: Option<String>,
    pub clips: Vec<Clip>,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub solo: bool,
    /// The track fader: linear gain after the track's effects, emitted as
    /// `|> fader(x)`. 1.0 = unity, above 1.0 boosts. Default 1.0.
    #[serde(default = "default_volume")]
    pub volume: f64,
    /// Stereo pan. -1.0 = full left, 0 = centre, 1.0 = full right. Default 0.0.
    #[serde(default)]
    pub pan: f64,
    /// Transpose all the track's notes by this many semitones. Default 0.
    #[serde(default)]
    pub transpose: i32,
    /// Post-voice effect chain, emitted on the track's `plays` expression as
    /// `… -> kind(p1, p2, …)` in declaration order. Used when the track has no
    /// shared `effect_chain_id` (Tier 1.3) — i.e. the track owns its own chain.
    #[serde(default)]
    pub effects: Vec<EffectSpec>,
    /// When set, this track REFERENCES a shared [`EffectChain`]
    /// (`Session.effect_chains`) instead of its own `effects` (Tier 1.3). The
    /// referenced chain's effects are emitted inline on each referencing track
    /// (Lovelace has no shared-chain syntax, so inline emission is the lossless
    /// form), and editing the shared chain updates every referencing track —
    /// edit-once-update-all, like Tier 1.1 patterns. `None` → the track uses its
    /// own `effects` (every UI-authored track and every older `.lvld` project).
    /// `#[serde(default)]` keeps older project files loading unchanged.
    #[serde(default)]
    pub effect_chain_id: Option<u32>,
    /// Optional CSS-hex colour overriding the positional auto-colour in the
    /// UI. Purely cosmetic — the emitter ignores it.
    #[serde(default)]
    pub color: Option<String>,
    /// When true, the track renders as a slim "mini-view" in the arrangement.
    /// Cosmetic — playback is unaffected.
    #[serde(default)]
    pub collapsed: bool,
    /// Per-track expanded row height in px (drag the header's bottom edge to
    /// set). `None` falls back to the default. Cosmetic — the emitter ignores
    /// it. `collapsed` overrides this entirely.
    #[serde(default)]
    pub height: Option<f64>,
    /// When true, the track's clips are pinned in place (no move / resize /
    /// new-clip from the arrangement lane). Cosmetic — playback is unaffected.
    #[serde(default)]
    pub locked: bool,
    /// When true, this is a *group* (folder) track: it has no instrument or
    /// clips of its own and produces no audio — it's a container. Its `muted` /
    /// `solo` / `volume` fold into its member tracks at emit time.
    #[serde(default)]
    pub is_group: bool,
    /// The id of the group (folder) track this track belongs to, if any. Group
    /// tracks themselves are never nested (`group_id` is `None` for a group).
    #[serde(default)]
    pub group_id: Option<u32>,
    /// Parameter automation curves, keyed by parameter name (`"volume"`,
    /// `"pan"`, `"transpose"`). When a curve has at least two points it
    /// overrides the static value at emit time: the volume curve is the
    /// fader's, emitted as `|> fader(line { … })`.
    #[serde(default)]
    pub automation: std::collections::HashMap<String, Vec<AutoPoint>>,
    /// Which automation curve (param name) is currently shown overlaid on this
    /// track's lane in the arrangement, if any. Cosmetic — playback unaffected.
    #[serde(default)]
    pub automation_view: Option<String>,
    /// Per-track timing offset (beats; negative = earlier, positive = later).
    /// Applied at emit time as a shift on every clip's note start, with the
    /// resulting absolute start clamped to ≥ 0 (Lovelace patterns can't start
    /// in negative time). Default 0.
    #[serde(default)]
    pub delay_beats: f64,
    /// When true, this track is exempt from solo: it plays even when other
    /// tracks are soloed (a "click-track" override). The track's own solo
    /// flag becomes moot. Mute still silences it as usual.
    #[serde(default)]
    pub solo_defeat: bool,
    /// When true, the whole effects chain is bypassed at emit time (kept in
    /// the rack so it can be flipped back on). Per-effect `enabled` flags are
    /// honoured underneath this — fx_bypass just short-circuits the whole
    /// chain. Useful for A/B-ing the dry track signal vs the processed one.
    #[serde(default)]
    pub fx_bypass: bool,
    /// Free-form per-track notes — the user's annotations on this track.
    /// Cosmetic; the emitter and MIDI export ignore it. Defaults to `None`
    /// so older project files round-trip unchanged.
    #[serde(default)]
    pub notes: Option<String>,
    /// Short display icon — an emoji or 1–2 characters shown next to the
    /// track name in the arrangement / mixer. Cosmetic; the emitter and MIDI
    /// export ignore it. `#[serde(default)]` keeps older project files
    /// loading unchanged.
    #[serde(default)]
    pub icon: Option<String>,
    /// When true, this track's clips open in the piano roll's *drum view* by
    /// default: rows are labeled with GM drum-kit names (Kick, Snare, …), the
    /// kit rows are visually centred, and step mode is auto-enabled. Cosmetic
    /// — playback / emit / MIDI export are unaffected (notes are still notes).
    /// `#[serde(default)]` keeps older project files loading unchanged.
    #[serde(default)]
    pub drum_view: bool,
    /// Per-track swing / shuffle override (Tier 1.4 of the lossless-shared-model
    /// arc). `None` ⇒ inherit the session-global [`Session::swing`]; `Some(n)` ⇒
    /// this track swings by `n` (0 = straight, 1 = max), overriding the global
    /// default. Emitted as `|> swing(n)` on the track's section line.
    ///
    /// Before 1.4 swing was global only: the importer lifted the *first*
    /// `|> swing(N)` it saw onto `Session.swing` and emitted it on every track,
    /// so a file where only one track swings (e.g. `05_switchback.lace`'s
    /// `hats_d_track |> swing(0.16)`) lost that per-track distinction. This
    /// field carries each track's own swing through the round trip. `None` is
    /// the common case (track follows the global); `#[serde(default)]` keeps
    /// older project files loading unchanged. See
    /// `planning/design-docs/tier1.4-per-track-swing.md`.
    #[serde(default)]
    pub swing: Option<f64>,
    /// Aux sends from this track into named buses (Tier 3.2). A `.lace`
    /// top-level `send(track, bus)` routes an additional copy of `track`'s
    /// signal into `bus`; each such statement whose source is THIS track becomes
    /// one [`Send`] here. References the bus by NAME (matching [`Bus::name`] /
    /// [`MasterMixEntry::bus`]). While unmodified each send re-emits its verbatim
    /// `source` byte-identically; a UI-authored / edited send synthesizes
    /// `send(t_<id>, bus)` from the fields. Empty for tracks with no sends;
    /// `#[serde(default)]` keeps older project files loading unchanged. See
    /// `planning/design-docs/tier3.2-3.3-sends-duck.md`.
    #[serde(default)]
    pub sends: Vec<Send>,
    /// Macro knobs (sprint 571): up to 4 per track, each sweeping a set of
    /// effect / synth params from one 0..1 knob position. A pure DAW-layer
    /// construct — the emitter ignores them entirely (each mapping's resolved
    /// value already lives in `effects` / `instrument` once the knob is turned).
    /// Persisted so the mappings + positions survive save/load. Empty for tracks
    /// with no macros; `#[serde(default)]` keeps older project files loading
    /// unchanged.
    #[serde(default)]
    pub macros: Vec<Macro>,
}

/// A macro knob (sprint 571): one normalized position (0..1) that sweeps a set
/// of underlying params at once. DAW-layer only — [`Session`] emit never reads
/// it (the resolved values are already baked into the track's effects /
/// instrument). See [`Track::macros`] and the frontend `macros.ts`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Macro {
    /// Display name ("Brightness", "Movement", …).
    pub name: String,
    /// Current knob position, 0..1.
    #[serde(default)]
    pub value: f64,
    /// The params this knob drives, each with its own range.
    #[serde(default)]
    pub mappings: Vec<MacroMapping>,
    /// MIDI CC "learn" binding (sprint 579): the controller number whose value
    /// (0..127 → 0..1) turns this knob live. `None` = unbound. Persisted so the
    /// hardware mapping survives save/load; `#[serde(default)]` keeps older
    /// project files (predating the field) loading unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cc: Option<u32>,
}

/// One target of a [`Macro`]: a single param the knob sweeps across `[min, max]`.
/// `kind == "effect"` points at `Track.effects[effect].params[param]`;
/// `kind == "synth"` points at a `synth_param` written into `Track.instrument`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct MacroMapping {
    /// `"effect"` or `"synth"`.
    pub kind: String,
    /// For `kind == "effect"` — index into `Track.effects`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<u32>,
    /// For `kind == "effect"` — positional param index within that effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub param: Option<u32>,
    /// For `kind == "synth"` — which sculpt param to drive (`"cutoff"`, …).
    #[serde(default, rename = "synthParam", skip_serializing_if = "Option::is_none")]
    pub synth_param: Option<String>,
    /// Param value at knob position 0.
    pub min: f64,
    /// Param value at knob position 1 (`min > max` inverts the mapping).
    pub max: f64,
}

/// An aux send from a track into a bus (Tier 3.2): the first-class,
/// introspectable form of a `.lace` `send(track, bus)` statement. See
/// [`Track::sends`] for the verbatim-vs-model emit rule. (No `PartialEq`: kept
/// uniform with [`Bus`], which can't derive it.)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Send {
    /// The destination bus NAME (matches a [`Bus::name`]). Kept as a name (not an
    /// id) because that's the bus's `.lace` identity — same convention as
    /// [`MasterMixEntry::bus`] and [`Duck`].
    pub bus: String,
    /// Optional send gain in dB. `None` for every corpus send (the two-arg
    /// `send(t, b)` form carries no level), and the synthesized emit omits it
    /// while `None`, so the corpus round trip is unaffected. `#[serde(default)]`
    /// keeps older project files loading.
    ///
    /// Emitted as the runtime's optional third arg (`send(t_1, bus, -3.0db)`)
    /// and read back by the importer (PL-000037). A hand-authored bare linear
    /// level (`send(t, b, 0.5)`) is accepted too and converted to dB on import.
    /// Note the runtime clamps the send at unity, so a POSITIVE gain round-trips
    /// through the model but does not actually boost.
    #[serde(default)]
    pub gain_db: Option<f64>,
    /// Verbatim `.lace` source of the original `send(...)` statement, captured on
    /// import. While `modified` is false this is the EMIT AUTHORITY — re-emitted
    /// byte-for-byte. `None` for a UI-authored send (always synthesized).
    #[serde(default)]
    pub source: Option<String>,
    /// Set true when the send has been edited away from its imported source, so
    /// emit switches from verbatim `source` to synthesized-from-fields. Older
    /// `.lvld` files and UI-authored sends default false.
    #[serde(default)]
    pub modified: bool,
}

/// A sidechain duck rule (Tier 3.3): the first-class, introspectable form of a
/// `.lace` `duck { trigger: … target: … amount: …db attack: …ms release: …ms }`
/// block. The `trigger` signal drives a gain reduction (`amount_db`) on the
/// `target`, shaped by the attack/release envelope. See [`Session::ducks`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Duck {
    /// The bus/track NAME whose signal drives the ducking. Kept as a name (not an
    /// id) — that's its `.lace` identity, and a duck may reference either a bus
    /// or a track in the same name space.
    pub trigger: String,
    /// The pitch of the one kit pad of `trigger` that drives the ducking, such
    /// as 36 for the pad on C2. `None` listens to all of `trigger`. The `.lace`
    /// text writes it as `trigger[C2]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger_pad: Option<u8>,
    /// The bus/track NAME whose level is reduced when `trigger` is loud.
    pub target: String,
    /// Gain reduction in dB (e.g. `-4db` → `-4.0`).
    pub amount_db: f64,
    /// Envelope attack in milliseconds (`6ms` → `6.0`). `None` when the source
    /// omitted `attack:`.
    #[serde(default)]
    pub attack_ms: Option<f64>,
    /// Envelope release in milliseconds (`120ms` → `120.0`). `None` when the
    /// source omitted `release:`.
    #[serde(default)]
    pub release_ms: Option<f64>,
    /// Verbatim `.lace` source of the original `duck { … }` block, captured on
    /// import. While `modified` is false this is the EMIT AUTHORITY — re-emitted
    /// byte-for-byte. `None` for a UI-authored duck (always synthesized).
    #[serde(default)]
    pub source: Option<String>,
    /// Set true when the duck has been edited away from its imported source, so
    /// emit switches from verbatim `source` to synthesized-from-fields. Older
    /// `.lvld` files and UI-authored ducks default false.
    #[serde(default)]
    pub modified: bool,
}

/// Interpolation shape of an automation segment (Tier 2.4). Mirrors EXACTLY the
/// envelope easings the Lovelace runtime honors for `curve(easing) { … }`
/// (`EnvCurve` in `src/stdlib/env.rs:11-28`): `Linear` (the default and the
/// `line { … }` form), `Exponential` (`curve(exponential)`), `Logarithmic`
/// (`curve(logarithmic)`). The runtime resolves the easing per-envelope, not
/// per-segment, and supports no step/bezier shape — so this enum carries only
/// what `to_lace` can emit without the runtime silently flattening it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CurveKind {
    /// Straight line between this point and the next (`line { … }`). Default,
    /// matching every pre-Tier-2.4 project (`#[serde(default)]` on `AutoPoint`).
    #[default]
    Linear,
    /// Exponential easing (`curve(exponential) { … }`): fast start, slow end
    /// when rising. Runtime: `EnvCurve::Exponential`.
    Exponential,
    /// Logarithmic easing (`curve(logarithmic) { … }`): slow start, fast end
    /// when rising. Runtime: `EnvCurve::Logarithmic`.
    Logarithmic,
    /// Step / sample-and-hold (`curve(step) { … }`): the value HOLDS at this
    /// breakpoint until the next breakpoint's time, then jumps. Runtime:
    /// `EnvCurve::Step`. Used for stepped/quantised automation.
    Step,
}

impl CurveKind {
    /// The Lovelace `curve(...)` easing keyword, or `None` for `Linear` (which
    /// emits the bare `line { … }` form instead of a `curve(linear) { … }`).
    fn lace_easing(self) -> Option<&'static str> {
        match self {
            CurveKind::Linear => None,
            CurveKind::Exponential => Some("exponential"),
            CurveKind::Logarithmic => Some("logarithmic"),
            CurveKind::Step => Some("step"),
        }
    }
}

/// One breakpoint of a parameter-automation curve. `beat` is the absolute
/// position on the timeline (in beats, 0-based); `value` is the parameter's
/// value there. The curve holds the first value before the first point and the
/// last value after the last.
///
/// `curve` (Tier 2.4) is the interpolation shape FROM this point toward the
/// next; it defaults to [`CurveKind::Linear`] so older `.lvld` files (which
/// have no `curve` field) load with today's exact behaviour. The runtime
/// resolves easing per-envelope, so the emitter derives one envelope easing
/// from the point set — see [`automation_curve_lace`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AutoPoint {
    pub beat: f64,
    pub value: f64,
    #[serde(default)]
    pub curve: CurveKind,
}

/// One effect in a track's post-instrument chain. `kind` is a Lovelace effect
/// name (`lpf`, `reverb`, `delay`, …) and `params` are its positional
/// arguments. The DAW's effect catalog (frontend) is the source of valid
/// shapes; the emitter renders `kind(params…)`, swapping in a `line { … }`
/// envelope for any param that carries an automation curve.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectSpec {
    pub kind: String,
    #[serde(default)]
    pub params: Vec<f64>,
    /// When false, the effect is bypassed (skipped in the emitted chain) but
    /// kept in the rack so it can be toggled back on. Defaults to true, which
    /// also fills in for older project files that predate this field.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Per-parameter automation curves, keyed by the param's positional index.
    /// A curve with ≥2 points overrides the static `params[i]` at emit time —
    /// emitted as `kind(…, line { … }, …)`. (`#[serde(default)]` fills in an
    /// empty map for older project files.)
    #[serde(default)]
    pub param_automation: std::collections::HashMap<usize, Vec<AutoPoint>>,
    /// Moving sources on the effect's values, such as an LFO on a cutoff.
    /// Each moves its values around their base: the stored number, or the
    /// curve when the value has one. See [`crate::modulators`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modulators: Vec<crate::modulators::Modulator>,
}

impl Default for EffectSpec {
    fn default() -> Self {
        Self {
            kind: String::new(),
            params: Vec::new(),
            enabled: true,
            param_automation: std::collections::HashMap::new(),
            modulators: Vec::new(),
        }
    }
}

/// How the stored numbers of an effect map onto its `.lace` call, for the
/// effects whose call has named arguments.
///
/// An effect is stored as a plain list of numbers. Most effects write those
/// numbers as positional arguments in order. The effects here write the
/// first `positional` numbers that way and the rest as named arguments
/// (`compress(-18, 2, 0.03, 0.2, 0, knee: 6, detector_hpf: 100)`). A text
/// choice, such as the compressor's `detector`, is stored as the index of
/// the choice. An effect saved with fewer numbers, as every effect from
/// before these arguments existed was, writes only the numbers it has, so it
/// emits exactly what it emitted before.
pub(crate) struct EffectLayout {
    /// The `.lace` name of every stored number, in order.
    pub names: &'static [&'static str],
    /// The engine's default for every stored number. The importer fills a
    /// gap with it when a call names a later argument.
    pub defaults: &'static [f64],
    pub positional: usize,
    /// For a text choice: the stored number's index and the texts it picks from.
    pub choices: &'static [(usize, &'static [&'static str])],
}

impl EffectLayout {
    pub(crate) fn choice(&self, index: usize) -> Option<&'static [&'static str]> {
        self.choices.iter().find(|(i, _)| *i == index).map(|(_, c)| *c)
    }
}

/// The compressor's detector choices, stored as 0 and 1.
pub(crate) const DETECTORS: &[&str] = &["peak", "rms"];

pub(crate) fn effect_layout(kind: &str) -> Option<EffectLayout> {
    match kind {
        "compress" => Some(EffectLayout {
            names: &["threshold", "ratio", "attack", "release", "makeup", "knee", "detector", "detector_hpf", "mix"],
            defaults: &[-20.0, 4.0, 0.01, 0.1, 0.0, 6.0, 0.0, 0.0, 1.0],
            positional: 5,
            choices: &[(6, DETECTORS)],
        }),
        "lpf" | "hpf" => Some(EffectLayout {
            names: &["cutoff", "res", "slope"],
            defaults: &[1000.0, 0.0, 12.0],
            positional: 2,
            choices: &[],
        }),
        _ => None,
    }
}

/// The index of a delay's note length, its fourth stored number, in beats.
/// A delay with a note length writes its time as `0.75beats`, so the engine
/// reads it at the song's tempo and the echoes stay on the beat. A note
/// length of 0, or a delay with three numbers, has a free time: the first
/// number, in seconds.
pub(crate) const DELAY_NOTE_LENGTH: usize = 3;

/// A delay's note length as the `.lace` time, to a millionth of a beat.
pub(crate) fn delay_beats_lace(beats: f64) -> String {
    format!("{}beats", format_float((beats * 1e6).round() / 1e6))
}

/// The stored numbers of a four-band `multiband`: three crossovers, four
/// thresholds, then one ratio, attack, release, makeup and knee for every
/// band.
pub(crate) const MULTIBAND_PARAMS: usize = 12;
pub(crate) const MULTIBAND_SCALARS: [&str; 5] = ["ratio", "attack", "release", "makeup", "knee"];

/// How long before an effect curve's first point the value on the control
/// gives way to the curve: a few samples at any usual tempo.
const CURVE_TAKEOVER_BEATS: f64 = 1e-4;

impl EffectSpec {
    /// The curve on stored number `index`, sorted. Before its first point
    /// the effect plays the value on its control, `params[index]`, so a curve
    /// that starts later in the song leaves the bars before it as they were.
    /// `None` without a curve of two points or more.
    fn held_curve(&self, index: usize, value: impl Fn(f64) -> f64) -> Option<Vec<AutoPoint>> {
        let mut points = self.param_automation.get(&index).filter(|p| p.len() >= 2)?.clone();
        points.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        for p in &mut points {
            p.value = value(p.value);
        }
        let first = points[0].beat;
        let control = self.params.get(index).copied().map(&value);
        if let Some(control) = control.filter(|_| first > CURVE_TAKEOVER_BEATS) {
            let hold = |beat: f64| AutoPoint { beat, value: control, curve: CurveKind::Linear };
            points.splice(0..0, [hold(0.0), hold(first - CURVE_TAKEOVER_BEATS)]);
        }
        Some(points)
    }

    /// The effect as its call in the playback text, where a track is
    /// `t_<id>`.
    pub(crate) fn to_call(&self, beats_per_bar: f64) -> String {
        self.to_call_with(beats_per_bar, &|id| format!("t_{id}"))
    }

    /// The effect as its call. A follower names a track as `track_name`
    /// gives it.
    pub(crate) fn to_call_with(&self, beats_per_bar: f64, track_name: &dyn Fn(u32) -> String) -> String {
        let modulated = |i: usize, base: String| crate::modulators::with_modulators(base, &self.kind, i, &self.modulators, track_name);
        let curve = |i: usize| automation_curve_lace(self.held_curve(i, |v| v).as_ref(), 1.0, beats_per_bar);
        let arg = |i: usize| modulated(i, curve(i).unwrap_or_else(|| format_float(self.params[i])));
        match self.kind.as_str() {
            // A gain in dB. `fader` reads a decibel literal as a level. A
            // curve becomes a curve of linear levels, one per point, so the
            // level between two points moves linearly in amplitude.
            "gain" if self.params.len() == 1 => {
                let linear = self.held_curve(0, |db| (10f64.powf(db / 20.0) * 1e6).round() / 1e6);
                let level = match automation_curve_lace(linear.as_ref(), 1.0, beats_per_bar) {
                    Some(curve) => curve,
                    None => format!("{}db", format_float(self.params[0])),
                };
                return format!("fader({})", modulated(0, level));
            }
            // A delay writes its time, its feedback and its mix. The time is
            // the note length in beats when it has one, and seconds otherwise.
            "delay" if self.params.len() > DELAY_NOTE_LENGTH => {
                let beats = self.params[DELAY_NOTE_LENGTH];
                let time = if beats > 0.0 { modulated(0, delay_beats_lace(beats)) } else { arg(0) };
                let rest: Vec<String> = (1..DELAY_NOTE_LENGTH).map(arg).collect();
                return format!("delay({time}, {})", rest.join(", "));
            }
            crate::equalizer::KIND => {
                let moved = |i: usize| crate::modulators::moves(&self.modulators, i);
                return crate::equalizer::to_call(&self.params, curve, moved, modulated);
            }
            "multiband" if self.params.len() == MULTIBAND_PARAMS => {
                let p = |i: usize| modulated(i, format_float(self.params[i]));
                let mut out = format!("multiband([{}, {}, {}], threshold: [{}, {}, {}, {}]", p(0), p(1), p(2), p(3), p(4), p(5), p(6));
                for (k, name) in MULTIBAND_SCALARS.iter().enumerate() {
                    out.push_str(&format!(", {name}: {}", p(7 + k)));
                }
                out.push(')');
                return out;
            }
            _ => {}
        }
        let args: Vec<String> = match effect_layout(&self.kind) {
            Some(layout) => (0..self.params.len())
                .map(|i| {
                    if i < layout.positional {
                        return arg(i);
                    }
                    let name = layout.names.get(i).copied().unwrap_or("arg");
                    match layout.choice(i) {
                        Some(texts) => {
                            let at = (self.params[i].round().max(0.0) as usize).min(texts.len() - 1);
                            format!("{name}: \"{}\"", texts[at])
                        }
                        None => format!("{name}: {}", arg(i)),
                    }
                })
                .collect(),
            None => (0..self.params.len()).map(arg).collect(),
        };
        format!("{}({})", self.kind, args.join(", "))
    }
}

fn default_volume() -> f64 {
    1.0
}

fn default_true() -> bool {
    true
}

/// Append a top-level region's text to the emit buffer, matching the historical
/// trailing-newline behaviour: regions are sliced without their trailing newline,
/// so add one if missing, then a blank line to separate items. Used by both emit
/// paths so verbatim and synthesized regions space identically.
fn push_region_text(buf: &mut String, text: &str) {
    buf.push_str(text);
    if !text.ends_with('\n') {
        buf.push('\n');
    }
    buf.push('\n');
}

/// Tier 3.2: render a model [`Send`] as `send(<track>, <bus>)` (the
/// synthesized / future-edit path). `track` is the identifier the emitted
/// program declares the owning track with. An optional `gain_db` is appended
/// as a third arg when present (corpus sends have none, so it's omitted).
fn synthesize_send(track: &str, send: &Send) -> String {
    let gain = send
        .gain_db
        .map(|g| format!(", {}db", format_float(g)))
        .unwrap_or_default();
    format!("send({track}, {}{gain})", crate::song_text::bus_ident(&send.bus))
}

/// Tier 3.3: render a model [`Duck`] as a `duck { trigger: … target: … amount:
/// …db attack: …ms release: …ms }` block (the synthesized / future-edit path).
/// trigger/target emit by NAME (their `.lace` identity); the attack/release
/// lines are omitted when `None`. Used when a duck has been edited or was
/// authored in the UI (no verbatim source).
fn synthesize_duck(duck: &Duck) -> String {
    let pad = duck.trigger_pad.map(|pitch| format!("[{}]", lovelace::drums::pitch_name(pitch))).unwrap_or_default();
    let mut out = format!(
        "duck {{\n  trigger: {}{pad}\n  target: {}\n  amount: {}db",
        crate::song_text::bus_ident(&duck.trigger),
        crate::song_text::bus_ident(&duck.target),
        format_float(duck.amount_db),
    );
    if let Some(a) = duck.attack_ms {
        out.push_str(&format!("\n  attack: {}ms", format_float(a)));
    }
    if let Some(r) = duck.release_ms {
        out.push_str(&format!("\n  release: {}ms", format_float(r)));
    }
    out.push_str("\n}");
    out
}

/// Tier 4.1: render a model [`GraphSynth`] as a `synth NAME { node…; mod…; out =
/// … }` block (the synthesized / future-edit path). Node/mod values and the `out`
/// are written from their stored source-text expressions. Used when a graph synth
/// has been edited or was authored in the UI (no verbatim source).
fn synthesize_graph_synth(g: &GraphSynth) -> String {
    let mut out = format!("synth {} {{\n", g.name);
    for node in &g.nodes {
        out.push_str(&format!("  node {} = {}\n", node.name, node.value));
    }
    for m in &g.mods {
        out.push_str(&format!("  mod {} = {}\n", m.name, m.value));
    }
    out.push_str(&format!("  out = {}\n}}", g.out));
    out
}

/// A bar position as `bar(n)` writes it: `8`, or `8.5`.
fn bar_number(bar: f64) -> String {
    if bar.fract() == 0.0 { format!("{}", bar as i64) } else { format!("{bar}") }
}

/// A number as a person writes it: `98`, or `98.5`.
fn plain_number(x: f64) -> String {
    if x.fract() == 0.0 { format!("{}", x as i64) } else { format!("{x}") }
}

fn format_float(v: f64) -> String {
    if (v - v.round()).abs() < 1e-6 {
        format!("{:.1}", v)
    } else {
        format!("{}", v)
    }
}

/// Render a parameter-automation curve as a Lovelace `line { … }` envelope, with
/// every breakpoint value multiplied by `scale` (used to fold a parent folder's
/// + the master's volume into a volume curve). Times are written in bars
/// (`0`, `2bars`, `1.5bars`, …) so the curve tracks the musical timeline.
/// Returns `None` when there are fewer than two points (nothing to interpolate).
/// Piecewise-linear evaluation of a sorted (by beat) AutoPoint list at
/// an arbitrary beat. Holds the first value before the first point and the
/// last value after the last (matching `LineEnvelope::interpolate`'s
/// semantics). Used for combining the master pan curve with a track pan
/// curve at the track's breakpoint beats.
/// Append `-> stage` to the chain of a `master { … }` block, on its own line
/// when the block is written one stage per line.
pub(crate) fn with_last_stage(block: &str, stage: &str) -> String {
    let Some(close) = block.rfind('}') else { return block.to_string() };
    let body_end = block[..close].trim_end().len();
    let separator = if block[body_end..close].contains('\n') { "\n  " } else { " " };
    format!("{}{separator}-> {stage}{}", &block[..body_end], &block[body_end..])
}

pub(crate) fn eval_breakpoints(points: &[AutoPoint], beat: f64) -> f64 {
    if points.is_empty() {
        return 0.0;
    }
    let mut sorted: Vec<&AutoPoint> = points.iter().collect();
    sorted.sort_by(|a, b| { a.beat.partial_cmp(&b.beat).unwrap_or(std::cmp::Ordering::Equal)
    });
    if beat <= sorted[0].beat {
        return sorted[0].value;
    }
    if beat >= sorted.last().unwrap().beat {
        return sorted.last().unwrap().value;
    }
    for i in 0..sorted.len() - 1 {
        let (t0, v0) = (sorted[i].beat, sorted[i].value);
        let (t1, v1) = (sorted[i + 1].beat, sorted[i + 1].value);
        if beat >= t0 && beat < t1 {
            let t = if (t1 - t0).abs() < 1e-12 { 0.0 } else { (beat - t0) / (t1 - t0) };
            return v0 + (v1 - v0) * t;
        }
    }
    sorted.last().unwrap().value
}

fn automation_curve_lace(points: Option<&Vec<AutoPoint>>, scale: f64, beats_per_bar: f64,) -> Option<String> {
    let points = points?;
    if points.len() < 2 {
        return None;
    }
    let mut pts: Vec<&AutoPoint> = points.iter().collect();
    pts.sort_by(|a, b| { a.beat.partial_cmp(&b.beat).unwrap_or(std::cmp::Ordering::Equal)
    });
    let bpb = if beats_per_bar > 0.0 { beats_per_bar } else { 4.0 };
    let body = pts
        .iter()
        .map(|p| {
            let bars = (p.beat.max(0.0)) / bpb;
            let time = if bars.abs() < 1e-9 { "0".to_string() } else { format!("{}bars", format_float(bars)) };
            format!("{}: {}", time, format_float(p.value * scale))
        })
        .collect::<Vec<_>>()
        .join(", ");
    // Tier 2.4: the runtime carries ONE easing per envelope (`CurveEnvelope`),
    // so derive a single envelope easing from the point set. All-Linear (the
    // default) → the bare `line { … }` form, byte-identical to pre-Tier-2.4
    // output. The last point's `curve` never matters (nothing interpolates past
    // it), so it's excluded; the first non-Linear shape among the remaining
    // segments wins.
    let easing = pts
        .iter()
        .take(pts.len().saturating_sub(1))
        .find_map(|p| p.curve.lace_easing());
    match easing {
        None => Some(format!("line {{ {body} }}")),
        // The runtime resolves the easing arg as a STRING via
        // `EnvCurve::from_str` (`src/vm/dispatch.rs:5651`); a bare identifier
        // (`curve(exponential)`) would be an undefined-variable error, so emit
        // a quoted literal: `curve("exponential") { … }`.
        Some(name) => Some(format!("curve({name:?}) {{ {body} }}")),
    }
}

/// Format a note velocity for the `(velocity: …)` attribute. Velocities are
/// stored as `f32`; widening to `f64` before formatting would print noise
/// (`0.8` → `0.800000011920929`), so format the `f32` directly — Rust's
/// `Display` already picks the shortest round-tripping decimal.
fn format_velocity(v: f32) -> String {
    let v = v.clamp(0.0, 1.0);
    if v.fract() == 0.0 {
        format!("{v:.1}") // keep it a float literal: `1` would be an int
    } else {
        format!("{v}")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Clip {
    pub id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas_y: Option<f64>,
    pub start_bars: f64,
    pub length_bars: f64,
    pub notes: Vec<Note>,
    /// When set, this clip is an *instance* of a shared [`Pattern`]
    /// (`Session.patterns`) — its musical content is defined by that pattern,
    /// not by its own `notes` field (Tier 1.1). The `notes` field is still kept
    /// populated as a denormalised cache (so the MIDI exporter, the legacy
    /// emitter path, and the golden harness's semantic grade keep working), but
    /// the `Pattern` is the source of truth: editing the pattern updates every
    /// clip that references it. `None` → a standalone clip whose `notes` are
    /// authoritative (every UI-authored clip and every older `.lvld` project).
    /// A destructive per-instance note edit detaches the clip by clearing this
    /// (`pattern_id = None`, the "make unique" gesture). `#[serde(default)]`
    /// keeps older project files loading unchanged.
    #[serde(default)]
    pub pattern_id: Option<u32>,
    /// Authoritative phrase repeat period in beats, including trailing silence.
    /// `None` preserves legacy note-derived whole-bar looping.
    #[serde(default)]
    pub loop_unit_beats: Option<f64>,
    /// Optional display name (shown on the clip in the arrangement).
    #[serde(default)]
    pub name: Option<String>,
    /// When true, the clip's notes are skipped (its span becomes a rest).
    #[serde(default)]
    pub muted: bool,
    /// Non-destructive pitch offset (semitones) baked into the clip's notes at
    /// emit time. Composes with the track's own `transpose`. Default 0.
    #[serde(default)]
    pub transpose: i32,
    /// When true, the clip's note content (taken as the smallest whole number
    /// of bars containing it) tiles to fill `length_bars` instead of leaving a
    /// silent tail. (`loop` is a Rust keyword, hence the field name.)
    #[serde(rename = "loop", default)]
    pub loop_clip: bool,
    /// Per-clip gain (0..1) — multiplies each note's velocity at emit time, so
    /// it attenuates the clip relative to its track. Default 1.0.
    #[serde(default = "default_volume")]
    pub gain: f64,
    /// Fade-in length (in beats) — note velocities ramp 0→1 over this span from
    /// the clip's start (per note onset). 0 disables. Default 0.
    #[serde(default)]
    pub fade_in_beats: f64,
    /// Fade-out length (in beats) — note velocities ramp 1→0 over this span up
    /// to the clip's end. 0 disables. Default 0.
    #[serde(default)]
    pub fade_out_beats: f64,
    /// Optional clip colour (a CSS hex like `#61afef`) overriding the track
    /// colour in the UI. Purely cosmetic — not used by the emitter.
    #[serde(default)]
    pub color: Option<String>,
    /// Free-form clip annotation ("this is the breakdown" / "try -2 semis").
    /// Distinct from MIDI `notes`. Cosmetic; emitter / MIDI export ignore it.
    #[serde(default)]
    pub comment: Option<String>,
    /// When true, the clip can't be moved / resized from the arrangement —
    /// context-menu actions still work, so the user can always unlock.
    /// Composes with the track-level lock; either being set freezes the
    /// clip. Cosmetic; playback is unaffected. `#[serde(default)]` keeps
    /// older project files loading unchanged.
    #[serde(default)]
    pub locked: bool,
    /// When set, this is a TRUE audio clip: the string is a sample-valued
    /// expression — a `file("…")` optionally wrapped in the edit chain
    /// (trim/fade/normalize/gain/reverse/stretch/pitch) — that plays once,
    /// linearly, at its recorded pitch, starting at the clip's position. It is
    /// emitted as `sample <id> = <audio>` + `<id> at beat(start)`, NOT as a
    /// note-triggered pattern, so `notes` is ignored for an audio clip. `None`
    /// → an ordinary note/MIDI clip. `#[serde(default)]` keeps older projects
    /// loading unchanged.
    #[serde(default)]
    pub audio: Option<String>,
}

impl Default for Clip {
    fn default() -> Self {
        Self {
            id: 0,
            canvas_y: None,
            start_bars: 0.0,
            length_bars: 1.0,
            notes: Vec::new(),
            pattern_id: None,
            loop_unit_beats: None,
            name: None,
            muted: false,
            transpose: 0,
            loop_clip: false,
            gain: 1.0,
            fade_in_beats: 0.0,
            fade_out_beats: 0.0,
            color: None,
            comment: None,
            locked: false,
            audio: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Note {
    /// MIDI pitch (60 = C4, 69 = A4 = 440 Hz).
    pub pitch: u8,
    pub start_beats: f64,
    pub length_beats: f64,
    pub velocity: f32,
    /// When true, this note is skipped at emit/export time (it's still kept in
    /// the clip so it can be un-muted). Default false. (`#[serde(default)]` also
    /// fills it in for older project files.)
    #[serde(default)]
    pub muted: bool,
    /// Per-note attributes beyond `velocity` (Tier 1.2 of the
    /// lossless-shared-model arc). A `.lace` note may carry arbitrary
    /// `(name: value, …)` attributes; the parser accepts any name and the
    /// runtime honours `velocity` (its own typed field above) and `pan`,
    /// silently ignoring the rest as forward-compat authored intent (e.g.
    /// `(dirt: 0.5)` in `examples/electronic/track.lace`). Previously only
    /// `velocity` survived import — every other attribute was dropped. This map
    /// captures all the *non-velocity* numeric attributes so they round-trip
    /// import → emit → reparse intact. A `BTreeMap` (not `HashMap`) so the
    /// emit order is deterministic (stable round trip + stable golden tests).
    /// Empty for the common no-attribute note; `#[serde(default)]` keeps older
    /// project files loading unchanged. See
    /// `planning/design-docs/tier1.2-note-attributes.md`.
    #[serde(default)]
    pub attributes: std::collections::BTreeMap<String, f64>,
    /// Structured, runtime-honoured gesture local to this note. Kept separate
    /// from the open attribute map so expression data is typed, discoverable,
    /// and cannot collide with a user-authored attribute name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expression: Option<NoteExpression>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum NoteExpressionCurve {
    #[default]
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct NoteExpressionPoint {
    pub position: f64,
    pub value: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct NoteExpressionRange {
    pub from: f64,
    pub to: f64,
    pub curve: NoteExpressionCurve,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<NoteExpressionPoint>,
}

impl NoteExpressionRange {
    pub fn with_points(mut self, mut points: Vec<NoteExpressionPoint>) -> Self {
        points.retain(|p| p.position.is_finite() && p.value.is_finite());
        for point in &mut points {
            point.position = point.position.clamp(0.0, 1.0);
        }
        points.sort_by(|a, b| a.position.total_cmp(&b.position));
        let mut unique: Vec<NoteExpressionPoint> = Vec::with_capacity(points.len() + 2);
        for point in points {
            if unique
                .last()
                .is_some_and(|last| last.position == point.position)
            {
                unique.pop();
            }
            unique.push(point);
        }
        if unique.len() >= 2 {
            if unique[0].position > 0.0 {
                unique.insert(
                    0,
                    NoteExpressionPoint {
                        position: 0.0,
                        value: unique[0].value,
                    },
                );
            }
            if unique.last().unwrap().position < 1.0 {
                unique.push(NoteExpressionPoint {
                    position: 1.0,
                    value: unique.last().unwrap().value,
                });
            }
            self.from = unique[0].value;
            self.to = unique.last().unwrap().value;
            self.points = unique;
        } else {
            self.points.clear();
        }
        self
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum NoteExpressionRate {
    Beats(f64),
    Hz(f64),
}

impl Default for NoteExpressionRate {
    fn default() -> Self {
        Self::Beats(0.5)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PeriodicNoteExpression {
    pub rate: NoteExpressionRate,
    pub depth: NoteExpressionRange,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct NoteExpression {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bend: Option<NoteExpressionRange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vibrato: Option<PeriodicNoteExpression>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tremolo: Option<PeriodicNoteExpression>,
}

#[derive(Debug)]
pub enum EmitError {
    NoTracks,
    UnsupportedDuration(f64),
}

impl std::fmt::Display for EmitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EmitError::NoTracks => write!(f, "session has no tracks"),
            EmitError::UnsupportedDuration(b) => {
                write!(f, "cannot represent {} beats as a clean musical fraction", b)
            }
        }
    }
}

impl std::error::Error for EmitError {}

/// Where the effects of a track that plays through a lane bus run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LaneEffects {
    /// On the lane bus, once for all the voices of the track, when the
    /// track plays as several tracks.
    OnBus,
    /// On the track itself, before its fader.
    OnTrack,
}

#[derive(Debug, Clone)]
struct ResolvedPhraseLane {
    owner_id: u32,
    voice_ids: Vec<u32>,
    /// Whether the bus runs the owner's effects, once for all its voices.
    effects_on_bus: bool,
    effect_suffix: String,
    bus_name: String,
}

/// The silent sound an empty audio track carries, so the track is a valid
/// part of the program before a recording lands on it.
pub const SILENT_SOUND: &str = "sine(@pitch) -> amp(0)";

/// A track's sound as it is written into the program. Projects saved by
/// earlier versions spell the silent sound with `volume(0)`, which is not a
/// stage of a signal chain, so that spelling is written as [`SILENT_SOUND`].
fn sound_expression(instrument: &str) -> &str {
    let spelled_with_volume = instrument.split_whitespace().eq(["sine(@pitch)", "->", "volume(0)"]);
    if spelled_with_volume { SILENT_SOUND } else { instrument }
}

impl Session {
    /// The song as text for playback. Tracks, synths and patterns are
    /// named by id (`t_1`, `s_1`, `p_1`), so the audio graph and the stems
    /// find them by id, and a rename changes nothing that plays.
    pub fn to_lace(&self) -> Result<String, EmitError> {
        self.emit(false, false)
    }

    /// The identifiers of the tracks and groups in [`Self::to_song_text`],
    /// by track id.
    pub(crate) fn song_text_idents(&self) -> Vec<(u32, String)> {
        let ids = Idents::readable(self, self);
        self.tracks.iter().map(|t| (t.id, ids.group(t.id).map_or_else(|| ids.track(t.id), str::to_string))).collect()
    }

    /// The song as text for people and agents to read and edit. Tracks,
    /// synths and patterns are named after the names a person gave them
    /// (`track lead_vocal "Lead Vocal"`). It plays the same as [`Self::to_lace`],
    /// and reading it back keeps the names.
    pub fn to_song_text(&self) -> Result<String, EmitError> {
        self.emit(false, true)
    }

    /// The text of a mix program, see `crate::mixdown::mix_session`. It is
    /// [`Session::to_lace`] with one difference. A track that a duck uses
    /// plays through a bus of its own in both, so the duck can hear it or
    /// lower it. Here the track's effects stay on the track, before its
    /// fader, and the bus carries none. A mix program has one input track
    /// per DAW track, so no effect runs twice.
    pub(crate) fn to_mix_lace(&self) -> Result<String, EmitError> {
        self.emit_with(false, false, LaneEffects::OnTrack)
    }

    /// Resolve reusable content once at the native boundary. Placement geometry
    /// remains local; missing definitions retain the legacy clip and lane sound.
    fn resolve_placement<'a>(&'a self, clip: &Clip) -> (Clip, Option<&'a InstrumentDefinition>) {
        let mut placement = clip.clone();
        let pattern = clip.pattern_id.and_then(|id| self.patterns.iter().find(|p| p.id == id));
        if let Some(pattern) = pattern {
            placement.notes = pattern.notes.clone();
            placement.audio = pattern.audio.clone();
            placement.loop_unit_beats = Some(pattern.length_beats);
        }
        let instrument = pattern.and_then(|p| p.instrument_id)
            .and_then(|id| self.instruments.iter().find(|i| i.id == id));
        (placement, instrument)
    }

    fn apply_placement_instrument(track: &mut Track, instrument: Option<&InstrumentDefinition>) {
        if let Some(instrument) = instrument {
            track.instrument = instrument.expression.clone();
            track.source_synth = None;
            track.drum_view = instrument.kind == InstrumentKind::Drums;
        }
    }

    /// Build a minimal, deterministic session that instantiates one selected
    /// MIDI track for native live-note preview.
    ///
    /// The real instrument declaration (including graph synths), active insert
    /// rack, parent-group mix transform, relevant bus/send path, and master DSP
    /// stay intact. Arrangement notes and timing metadata are replaced by one
    /// known seed note; the native preview compiler captures its runtime routing
    /// metadata and clears the seed schedule before accepting live note events.
    pub fn for_note_preview(&self, track_id: u32) -> Result<Self, String> {
        let selected = self
            .tracks
            .iter()
            .find(|track| track.id == track_id)
            .ok_or_else(|| format!("preview track {track_id} not found"))?;
        if selected.is_group {
            return Err(format!(
                "track {track_id} is a group, not an instrument track"
            ));
        }
        if !selected.clips.is_empty() && selected.clips.iter().all(|clip| clip.audio.is_some()) {
            return Err(format!(
                "track {track_id} contains audio clips, not previewable MIDI notes"
            ));
        }

        let parent_id = selected.group_id;
        const KIT_PREVIEW_PITCHES: [u8; 11] = [36, 38, 39, 42, 44, 45, 46, 47, 49, 50, 51];
        let seed_pitches: &[u8] = if selected.instrument.trim_start().starts_with("drum_kit(") {
            &KIT_PREVIEW_PITCHES
        } else {
            &[69]
        };
        let mut preview = self.clone();
        preview
            .tracks
            .retain(|track| track.id == track_id || Some(track.id) == parent_id);
        for track in &mut preview.tracks {
            track.muted = false;
            track.solo = false;
            if track.id == track_id {
                track.clips = vec![Clip {
                    canvas_y: None,
                    id: 0,
                    start_bars: 0.0,
                    length_bars: 1.0,
                    notes: seed_pitches
                        .iter()
                        .map(|pitch| Note {
                            pitch: *pitch,
                            start_beats: 0.0,
                            length_beats: 4.0,
                            velocity: 0.8,
                            ..Note::default()
                        })
                        .collect(),
                    ..Clip::default()
                }];
                for send in &mut track.sends {
                    // A preserved send can name tracks removed by isolation;
                    // synthesize it from the now-authoritative model instead.
                    send.source = None;
                    send.modified = true;
                }
            } else {
                track.clips.clear();
            }
        }

        preview.finish_preview_isolation(track_id);
        Ok(preview)
    }

    /// Build a bounded, deterministic Browser preview from the first audible
    /// region on a pure-audio track. The clip moves to time zero but keeps its
    /// exact source edits and the track's candidate inserts, fader, parent
    /// group, buses, sends, and master path. The canonical Session is untouched.
    /// Audition canonical phrase timing through the scheduled engine, including
    /// note expression and rests, rather than the live keyboard preview path.
    pub fn for_phrase_preview(&self, track_id: u32) -> Result<(Self, f64), String> {
        let selected = self
            .tracks
            .iter()
            .find(|track| track.id == track_id)
            .ok_or_else(|| format!("preview track {track_id} not found"))?;
        let clip = selected.clips.first()
            .ok_or_else(|| format!("track {track_id} has no phrase"))?;
        let (mut clip, instrument) = self.resolve_placement(clip);
        let mut canonical = self.clone();
        let track = canonical.tracks.iter_mut().find(|track| track.id == track_id).unwrap();
        Self::apply_placement_instrument(track, instrument);
        track.clips = vec![clip.clone()];
        let mut preview = if clip.audio.is_some() {
            canonical.for_audio_preview(track_id)?.0
        } else {
            canonical.for_note_preview(track_id)?
        };
        let max_beats = (clip.length_bars * self.time_signature.0.max(1) as f64).max(0.25);
        clip.start_bars = 0.0;
        clip.pattern_id = None;
        clip.muted = false;
        preview
            .tracks
            .iter_mut()
            .find(|track| track.id == track_id)
            .unwrap()
            .clips = vec![clip];
        Ok((preview, max_beats))
    }

    pub fn for_audio_preview(&self, track_id: u32) -> Result<(Self, f64), String> {
        let selected = self
            .tracks
            .iter()
            .find(|track| track.id == track_id)
            .ok_or_else(|| format!("preview track {track_id} not found"))?;
        if selected.is_group {
            return Err(format!("track {track_id} is a group, not an audio track"));
        }
        if selected.clips.is_empty() || selected.clips.iter().any(|clip| clip.audio.is_none()) {
            return Err(format!(
                "track {track_id} is not a pure-audio preview destination"
            ));
        }
        let mut clip = selected
            .clips
            .iter()
            .filter(|clip| {
                !clip.muted
                    && clip
                        .audio
                        .as_deref()
                        .is_some_and(|audio| !audio.trim().is_empty())
            })
            .min_by(|left, right| {
                left.start_bars
                    .partial_cmp(&right.start_bars)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| left.id.cmp(&right.id))
            })
            .cloned()
            .ok_or_else(|| format!("track {track_id} has no audible audio region"))?;
        let beats_per_bar = self.time_signature.0.max(1) as f64;
        let max_beats = (clip.length_bars * beats_per_bar)
            .max(beats_per_bar)
            .min(8.0);
        clip.start_bars = 0.0;
        clip.muted = false;

        let parent_id = selected.group_id;
        let mut preview = self.clone();
        preview
            .tracks
            .retain(|track| track.id == track_id || Some(track.id) == parent_id);
        for track in &mut preview.tracks {
            track.muted = false;
            track.solo = false;
            if track.id == track_id {
                track.clips = vec![clip.clone()];
                for send in &mut track.sends {
                    send.source = None;
                    send.modified = true;
                }
            } else {
                track.clips.clear();
            }
        }
        preview.finish_preview_isolation(track_id);
        Ok((preview, max_beats))
    }

    /// Keep only routing state that can still be truthful after one track is
    /// isolated. Shared by note and audio preview so those paths cannot drift.
    fn finish_preview_isolation(&mut self, track_id: u32) {
        self.patterns.clear();
        self.sections.clear();
        self.tempo_changes.clear();
        self.markers.clear();
        self.loop_region = None;
        self.master_muted = false;

        let (mut bus_names, shared_chain_id) = {
            let selected = self
                .tracks
                .iter()
                .find(|track| track.id == track_id)
                .expect("selected preview track retained");
            (
                selected
                    .sends
                    .iter()
                    .map(|send| send.bus.clone())
                    .collect::<std::collections::HashSet<_>>(),
                selected.effect_chain_id,
            )
        };
        bus_names.extend(
            self.buses
                .iter()
                .filter(|bus| bus.inputs.contains(&track_id))
                .map(|bus| bus.name.clone()),
        );
        self.buses.retain(|bus| bus_names.contains(&bus.name));
        for bus in &mut self.buses {
            bus.inputs.retain(|id| *id == track_id);
            bus.source = None;
            bus.modified = true;
        }
        self.master_mix
            .retain(|entry| bus_names.contains(&entry.bus));
        // Cross-track sidechains have no truthful trigger in an isolated
        // preview. Other tracks are silent, so omit their routing declarations.
        self.ducks.clear();

        self.effect_chains
            .retain(|chain| Some(chain.id) == shared_chain_id);
        self.preserved.regions.retain(|region| {
            matches!(
                region.kind,
                PreservedKind::GraphSynth | PreservedKind::RandomConst | PreservedKind::Other
            )
        });
        self.preserved.song_name = None;
    }

    /// Tier 1.3: the effect chain a track emits. A track that references a
    /// shared [`EffectChain`] (`effect_chain_id`) uses that chain's effects;
    /// otherwise it uses its own `Track.effects`. A dangling reference (the
    /// chain id doesn't resolve — shouldn't happen in a consistent session)
    /// falls back to the track's own effects so emission never silently drops
    /// the whole chain. The shared chain is the single source of truth: editing
    /// it updates every referencing track (edit-once-update-all).
    pub(crate) fn track_effects<'a>(&'a self, track: &'a Track) -> &'a [EffectSpec] {
        if let Some(cid) = track.effect_chain_id {
            if let Some(chain) = self.effect_chains.iter().find(|c| c.id == cid) {
                return &chain.effects;
            }
        }
        &track.effects
    }

    /// The `key: value` lines a track declaration carries in the text for
    /// people, each on its own line after the play line. Empty for the
    /// playback text, which leaves a track that does not play out of the
    /// song instead.
    fn track_settings_text(&self, track: &Track, ids: &Idents) -> String {
        if !ids.for_people() {
            return String::new();
        }
        let mut lines = String::new();
        let bypass = track.fx_bypass && !self.track_effects(track).is_empty();
        for (key, on) in [("mute", track.muted), ("solo", track.solo), ("solo_safe", track.solo_defeat), ("bypass", bypass)] {
            if on {
                lines.push_str(&format!("\n  {key}: true"));
            }
        }
        if let Some(group) = self.group_of(track).and_then(|g| ids.group(g.id)) {
            lines.push_str(&format!("\n  group: {group}"));
        }
        if track.delay_beats.abs() > 1e-9 {
            lines.push_str(&format!("\n  delay: {}", beats_literal(track.delay_beats)));
        }
        // A drum track reads back with the drum icon when the text gives none.
        let icon = track.icon.as_deref().filter(|icon| {
            !(*icon == crate::lace_import::DRUM_ICON && crate::lace_import::opens_as_drums(&track.instrument))
        });
        for (key, text) in [("color", track.color.as_deref()), ("icon", icon), ("note", track.notes.as_deref())] {
            if let Some(text) = text {
                lines.push_str(&format!("\n  {key}: {}", crate::song_text::quote(text)));
            }
        }
        lines
    }

    /// Whether the text for people writes the clips of `track` as a list of
    /// clips. A track keeps the short form, `<track>_sound plays
    /// <track>_notes`, when it has no clip, or one clip with no setting that
    /// starts at bar 0 and lasts until the end of the song. That clip plays
    /// its own notes, or a phrase whose notes end in the last bar of the song
    /// (`<track>_sound plays <phrase>`).
    ///
    /// The reader gives a track of the short form one clip from bar 0 to the
    /// end of the song. With a phrase, the song ends at the bar where the
    /// phrase's notes end, so the phrase must end in the last bar.
    fn writes_clip_list(&self, track: &Track, song_bars: f64) -> bool {
        let beats_per_bar = self.time_signature.0 as f64;
        let short = |clip: &Clip| {
            if clip.start_bars != 0.0 || clip.length_bars != song_bars || !clip_is_plain(&Clip { pattern_id: None, ..clip.clone() }) {
                return false;
            }
            match (clip.pattern_id, self.clip_phrase(clip)) {
                (None, _) => true,
                (Some(_), Some(phrase)) => {
                    let end = notes_end(&phrase.notes);
                    end > CLIP_EPS
                        && (end / beats_per_bar - 1e-9).ceil() == song_bars
                        && phrase.length_beats <= song_bars * beats_per_bar + 1e-9
                }
                (Some(_), None) => false,
            }
        };
        match note_clips(track).as_slice() {
            [] => false,
            [clip] => !short(clip),
            _ => true,
        }
    }

    /// The patterns the clips of `track` play: each phrase once, the first
    /// time a clip of any track plays it, and the own notes of each other
    /// clip.
    fn emit_clip_patterns(&self, buf: &mut String, track: &Track, ids: &Idents, beats_per_bar: f64, declared: &mut Vec<u32>) {
        let mut own = 0;
        for clip in note_clips(track) {
            match self.clip_phrase(clip) {
                Some(phrase) => {
                    if declared.contains(&phrase.id) {
                        continue;
                    }
                    declared.push(phrase.id);
                    let ident = ids.phrase(phrase.id, phrase.source_name.as_deref());
                    buf.push_str(&format!(
                        "pattern {} = {{\n  {}\n}}\n\n",
                        ids.phrase_head(phrase.id, &ident),
                        notes_pattern_body(pattern_note_events(&phrase.notes), phrase.length_beats),
                    ));
                }
                None => {
                    let (length, _) = own_clip_length(clip, beats_per_bar);
                    buf.push_str(&format!(
                        "pattern {} = {{\n  {}\n}}\n\n",
                        ids.clip_notes(track.id, own),
                        notes_pattern_body(pattern_note_events(&clip.notes), length),
                    ));
                    own += 1;
                }
            }
        }
    }

    /// The phrase a clip plays, when it plays one the session has.
    fn clip_phrase(&self, clip: &Clip) -> Option<&Pattern> {
        clip.pattern_id.and_then(|id| self.patterns.iter().find(|p| p.id == id))
    }

    /// `[ hook "Hook" at bar(8) for 8bars { loop: true }, … ]`, one clip per
    /// line, in the order the clips start.
    fn clip_list_text(&self, track: &Track, ids: &Idents, beats_per_bar: f64) -> String {
        // Bars are only written in a meter of quarter notes. In any other
        // meter the language's bar differs from the session's, which counts
        // `time_signature.0` beats to the bar.
        let bars = self.time_signature.1 == 4;
        let mut own = 0;
        let mut lines = Vec::new();
        for clip in note_clips(track) {
            let (pattern, loop_setting) = match self.clip_phrase(clip) {
                Some(phrase) => {
                    let ident = ids.phrase(phrase.id, phrase.source_name.as_deref());
                    let unit = if phrase.length_beats > CLIP_EPS { phrase.length_beats } else { derived_loop_unit(&phrase.notes, beats_per_bar) };
                    let written = phrase.length_beats.max(notes_end(&phrase.notes));
                    (ident, loop_text(unit, written))
                }
                None => {
                    let ident = ids.clip_notes(track.id, own);
                    own += 1;
                    let (written, unit) = own_clip_length(clip, beats_per_bar);
                    (ident, loop_text(unit, written.max(notes_end(&clip.notes))))
                }
            };
            let mut line = pattern;
            if let Some(name) = clip.name.as_deref().filter(|n| !n.is_empty()) {
                line.push_str(&format!(" {}", crate::song_text::quote(name)));
            }
            line.push_str(&format!(" at {}", clip_place_text(clip.start_bars, beats_per_bar, bars)));
            line.push_str(&format!(" for {}", clip_length_text(clip.length_bars, beats_per_bar, bars)));
            let mut settings: Vec<String> = Vec::new();
            if clip.loop_clip {
                settings.push(format!("loop: {loop_setting}"));
            }
            if clip.muted {
                settings.push("mute: true".into());
            }
            if clip.transpose != 0 {
                settings.push(format!("transpose: {}", clip.transpose));
            }
            if (clip.gain - 1.0).abs() > 1e-9 {
                settings.push(format!("gain: {}", format_float(clip.gain)));
            }
            if clip.fade_in_beats.abs() > 1e-9 {
                settings.push(format!("fade_in: {}", beats_literal(clip.fade_in_beats)));
            }
            if clip.fade_out_beats.abs() > 1e-9 {
                settings.push(format!("fade_out: {}", beats_literal(clip.fade_out_beats)));
            }
            if let Some(color) = clip.color.as_deref() {
                settings.push(format!("color: {}", crate::song_text::quote(color)));
            }
            if let Some(note) = clip.comment.as_deref() {
                settings.push(format!("note: {}", crate::song_text::quote(note)));
            }
            if clip.locked {
                settings.push("locked: true".into());
            }
            if !settings.is_empty() {
                line.push_str(&format!(" {{ {} }}", settings.join("  ")));
            }
            lines.push(format!("    {line},\n"));
        }
        format!("[\n{}  ]", lines.concat())
    }

    /// Whether the text writes `track` into the song even when it does not
    /// play. The text for people writes every track and says why one is
    /// silent with its settings and its group's settings.
    fn written_when_silent(&self, _track: &Track, ids: &Idents) -> bool {
        ids.for_people()
    }

    /// The group `track` is in, when that group exists.
    fn group_of(&self, track: &Track) -> Option<&Track> {
        let id = track.group_id?;
        self.tracks.iter().find(|t| t.is_group && t.id == id)
    }

    /// The level a track's fader is scaled by: its group's level in the
    /// playback text. In the text for people the group says its own level.
    fn group_scale(&self, track: &Track, ids: &Idents) -> f64 {
        match self.group_of(track) {
            Some(group) if !ids.for_people() => group.volume,
            _ => 1.0,
        }
    }

    /// The sections of a song written as one section, in the text for
    /// people: `section "Intro" at bar(0) to bar(8)`. A song written as one
    /// section per part carries its sections' names on those parts instead.
    fn emit_named_stretches(&self, buf: &mut String, ids: &Idents) {
        if !ids.for_people() || self.sections.is_empty() {
            return;
        }
        for section in &self.sections {
            buf.push_str(&format!(
                "section {} at bar({}) to bar({})\n",
                crate::song_text::quote(&section.name),
                bar_number(section.start_bar),
                bar_number(section.start_bar + section.length_bars),
            ));
        }
        buf.push('\n');
    }

    /// The song's title as the name string after its identifier, in the text
    /// for people.
    fn title_text(&self, ids: &Idents) -> String {
        match self.title.as_deref() {
            Some(title) if ids.for_people() && !title.is_empty() => format!(" {}", crate::song_text::quote(title)),
            _ => String::new(),
        }
    }

    /// The tempo and meter changes, one line each: `tempo 98 at bar(8)` and
    /// `time 3/4 at bar(16)`. They come before the tracks, because a curve in
    /// bars is placed when its track is declared.
    ///
    /// A change of meter alone is a `time` line, and the tempo goes on. Any
    /// other change has a `tempo` line, even one that keeps the tempo, so the
    /// reader gives back each change. A change takes effect at its bar
    /// rounded to a whole bar, and when two changes fall on one bar, the one
    /// listed last wins, as in the tempo map.
    fn emit_tempo_changes(&self, buf: &mut String) {
        if self.tempo_changes.is_empty() {
            return;
        }
        let mut changes: Vec<TempoChange> = Vec::new();
        let mut sorted: Vec<TempoChange> = self
            .tempo_changes
            .iter()
            .filter(|change| change.bar.is_finite())
            .map(|change| TempoChange { bar: change.bar.round().max(0.0), ..*change })
            .collect();
        sorted.sort_by(|a, b| a.bar.total_cmp(&b.bar));
        for change in sorted {
            match changes.last_mut() {
                Some(last) if last.bar == change.bar => {
                    last.bpm = change.bpm;
                    last.time_signature = change.time_signature.or(last.time_signature);
                }
                _ => changes.push(change),
            }
        }
        // The language counts a bar in quarter notes of its meter. The session
        // counts `time_signature.0` beats to the bar.
        let bar = |bar: f64| bar_number(bar * self.time_signature.1 as f64 / 4.0);
        let mut bpm = self.bpm;
        for change in &changes {
            if change.bpm != bpm || change.time_signature.is_none() {
                buf.push_str(&format!("tempo {} at bar({})\n", plain_number(change.bpm), bar(change.bar)));
            }
            if let Some((num, denom)) = change.time_signature {
                buf.push_str(&format!("time {num}/{denom} at bar({})\n", bar(change.bar)));
            }
            bpm = change.bpm;
        }
        buf.push('\n');
    }

    /// The markers of the text for people: `marker "Drop" at bar(8)`.
    fn emit_markers(&self, buf: &mut String, ids: &Idents) {
        if !ids.for_people() || self.markers.is_empty() {
            return;
        }
        for marker in &self.markers {
            let color = marker
                .color
                .as_deref()
                .map(|c| format!(" {{ color: {} }}", crate::song_text::quote(c)))
                .unwrap_or_default();
            buf.push_str(&format!("marker {} at bar({}){color}\n", crate::song_text::quote(&marker.name), bar_number(marker.bar)));
        }
        buf.push('\n');
    }

    /// The `group` declarations of the text for people.
    fn emit_groups(&self, buf: &mut String, ids: &Idents) {
        for group in self.tracks.iter().filter(|t| t.is_group) {
            let Some(head) = ids.group_head(group.id, &group.name) else { continue };
            let mut lines = String::new();
            if (group.volume - 1.0).abs() > 1e-9 {
                lines.push_str(&format!("\n  volume: {}", format_float(group.volume)));
            }
            for (key, on) in [("mute", group.muted), ("solo", group.solo), ("collapsed", group.collapsed)] {
                if on {
                    lines.push_str(&format!("\n  {key}: true"));
                }
            }
            if let Some(color) = group.color.as_deref() {
                lines.push_str(&format!("\n  color: {}", crate::song_text::quote(color)));
            }
            let body = if lines.is_empty() { " ".to_string() } else { format!("{lines}\n") };
            buf.push_str(&format!("group {head} {{{body}}}\n\n"));
        }
    }

    /// Render a DAW rack after the runtime's voice pool. Effects inside
    /// `synth out` would instead be cloned into every voice.
    fn track_effect_suffix(&self, track: &Track, beats_per_bar: f64) -> String {
        if track.fx_bypass { return String::new(); }
        self.track_effects(track)
            .iter()
            .filter(|effect| effect.enabled)
            .map(|effect| format!(" -> {}", effect.to_call(beats_per_bar)))
            .collect()
    }

    /// The rack of a track whose effects move onto its lane bus. A bus has no
    /// `bypass`, so in the text for people a bypassed rack writes each
    /// effect as `off(…)`.
    fn lane_effect_suffix(&self, track: &Track, ids: &Idents) -> String {
        let beats_per_bar = self.time_signature.0 as f64;
        if !ids.for_people() || !track.fx_bypass {
            return self.written_effect_suffix(track, beats_per_bar, ids);
        }
        let name = |id: u32| ids.track(id);
        self.track_effects(track).iter().map(|effect| format!(" -> off({})", effect.to_call_with(beats_per_bar, &name))).collect()
    }

    /// The rack as the text for people writes it: every effect, one that is
    /// switched off as `off(…)`. A bypassed rack is written in full, and the
    /// track says `bypass: true`. The playback text leaves out what does not
    /// play.
    fn written_effect_suffix(&self, track: &Track, beats_per_bar: f64, ids: &Idents) -> String {
        if !ids.for_people() {
            return self.track_effect_suffix(track, beats_per_bar);
        }
        let name = |id: u32| ids.track(id);
        self.track_effects(track)
            .iter()
            .map(|effect| match effect.enabled {
                true => format!(" -> {}", effect.to_call_with(beats_per_bar, &name)),
                false => format!(" -> off({})", effect.to_call_with(beats_per_bar, &name)),
            })
            .collect()
    }

    /// The name of the synth each track plays. A track reuses its
    /// `source_synth` when that is a graph synth, or when no other track
    /// claims the name, since two tracks would otherwise declare one synth
    /// twice. Every other track gets `s_<id>`, with `_` added while a reused
    /// name already has it.
    fn synth_ident_for<'a>(&'a self, graph_synth_names: &'a std::collections::HashSet<&'a str>, ids: &'a Idents) -> impl Fn(&Track) -> String + 'a {
        let mut claims: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for t in self.tracks.iter().filter(|t| !t.is_group) {
            if let Some(name) = t.source_synth.as_deref() {
                *claims.entry(name).or_insert(0) += 1;
            }
        }
        let reused = move |name: &str| graph_synth_names.contains(name) || claims.get(name).copied() == Some(1);
        move |t: &Track| match t.source_synth.as_deref() {
            Some(name) if reused(name) => name.to_string(),
            _ => {
                let mut ident = ids.synth(t.id);
                while reused(&ident) {
                    ident.push('_');
                }
                ident
            }
        }
    }

    /// Tier 4.1: the set of names that are declared by a graph-synth decl —
    /// either a preserved `PreservedKind::GraphSynth` region (imported, verbatim)
    /// or a model [`GraphSynth`] (UI-authored / edited). The generated synth-decl
    /// loop uses this to (a) reuse the name as a track's synth ident and (b) skip
    /// emitting a duplicate `synth NAME { out = … }` decl — the graph-synth decl
    /// is emitted by `emit_model_graph_synths` in the synth-decl section.
    fn graph_synth_names(&self) -> std::collections::HashSet<&str> {
        self.preserved
            .regions
            .iter()
            .filter(|r| r.kind == PreservedKind::GraphSynth)
            .filter_map(|r| r.label.as_deref())
            .chain(self.graph_synths.iter().map(|g| g.name.as_str()))
            .collect()
    }

    /// Tier 3.1: emit one preserved top-level region. Bus / Master regions are
    /// emitted **from the first-class model** (verbatim source while unmodified,
    /// synthesized-from-fields once edited) so the model is the single source of
    /// truth for routing — every other kind (Duck / Send / GraphSynth /
    /// RandomConst / Other) is still emitted from its verbatim slice. This keeps
    /// the byte-identical round trip: an unmodified corpus bus/master re-emits
    /// the exact same bytes the verbatim-region loop used to.
    ///
    /// `MidSongCtx` is the caller's responsibility to filter (it differs between
    /// the flat and segmented paths); everything passed here is emitted.
    fn emit_preserved_region(
        &self,
        region: &PreservedRegion,
        buf: &mut String,
        beats_per_bar: f64,
        ids: &Idents,
        endpoints: &std::collections::HashMap<String, Vec<String>>,
    ) {
        match region.kind {
            PreservedKind::Bus => {
                // Match the model bus by name (the preserved region's label).
                let model = region
                    .label
                    .as_deref()
                    .and_then(|name| self.buses.iter().find(|b| b.name == name));
                match model {
                    // Unmodified + has source → byte-identical verbatim emit.
                    Some(bus) if !bus.modified && bus.source.is_some() => {
                        push_region_text(buf, &Self::remap_routing_source(bus.source.as_deref().unwrap(), endpoints));
                    }
                    // Modified (a future edit) → synthesize from the model fields.
                    Some(bus) => {
                        let text = self.synthesize_bus(bus, beats_per_bar, ids);
                        push_region_text(buf, &text);
                    }
                    // No model bus (shouldn't happen for imported files) → keep
                    // the verbatim slice rather than drop the bus.
                    None => push_region_text(buf, &Self::remap_routing_source(&region.source, endpoints)),
                }
            }
            PreservedKind::Master => {
                // The master block as it was written, then the master rack,
                // then the master fader. A session with no kept block writes
                // its master in `emit_master_tail`.
                let block = self
                    .master_rack_stages(beats_per_bar, ids)
                    .into_iter()
                    .chain(self.master_fader_stage(beats_per_bar))
                    .fold(region.source.clone(), |block, stage| with_last_stage(&block, &stage));
                push_region_text(buf, &block);
            }
            PreservedKind::Send => {
                // Tier 3.2: match this Send region to its model `Send` by
                // verbatim source equality (a send region's source is the unique
                // `send(t, b)` line). Unmodified + has source → byte-identical
                // verbatim; modified / source-less → synthesize from the fields.
                let model = self.find_send_for_region(&region.source);
                match model {
                    Some((_, send)) if !send.modified && send.source.is_some() => {
                        push_region_text(buf, &Self::remap_routing_source(send.source.as_deref().unwrap(), endpoints));
                    }
                    Some((track_id, send)) => {
                        push_region_text(buf, &self.synthesize_sends(track_id, send, ids));
                    }
                    None => push_region_text(buf, &Self::remap_routing_source(&region.source, endpoints)),
                }
            }
            PreservedKind::Duck => {
                // Tier 3.3: match this Duck region to its model `Duck` by verbatim
                // source equality. Unmodified → verbatim (byte-identical);
                // modified / source-less → synthesize the `duck { … }` block.
                let model = self
                    .ducks
                    .iter()
                    .find(|d| d.source.as_deref() == Some(region.source.as_str()));
                match model {
                    Some(duck) if !duck.modified && duck.source.is_some() => {
                        push_region_text(buf, duck.source.as_deref().unwrap());
                    }
                    Some(duck) => push_region_text(buf, &synthesize_duck(duck)),
                    None => push_region_text(buf, &region.source),
                }
            }
            // Tier 4.1: GraphSynth regions are NOT dispatched here — the caller
            // skips them and emits graph synths from the model in the synth-decl
            // section (so tracks can reference them). Kept verbatim as a safety
            // net if a caller ever passes one through.
            _ => push_region_text(buf, &region.source),
        }
    }

    /// Tier 3.2: find the model [`Send`] (with its owning track id) whose
    /// verbatim `source` matches a Send preserved region's source. The send
    /// statement text is unique per send, so source-equality is an exact match.
    fn find_send_for_region(&self, region_source: &str) -> Option<(u32, &Send)> {
        self.tracks.iter().find_map(|t| {
            t.sends
                .iter()
                .find(|s| s.source.as_deref() == Some(region_source))
                .map(|s| (t.id, s))
        })
    }


    /// Tier 3.1: emit model buses that have NO preserved region (UI-authored, or
    /// added after import). Buses that DO have a region are emitted in-place by
    /// the region loop via `emit_preserved_region` (verbatim or synthesized); we
    /// must not double-emit those, so we skip any whose name is carried by a
    /// preserved Bus region's label.
    fn emit_model_buses_without_region(&self, buf: &mut String, beats_per_bar: f64, ids: &Idents) {
        let region_bus_names: std::collections::HashSet<&str> = self
            .preserved
            .regions
            .iter()
            .filter(|r| r.kind == PreservedKind::Bus)
            .filter_map(|r| r.label.as_deref())
            .collect();
        for bus in self.buses.iter().filter(|b| !region_bus_names.contains(b.name.as_str())) {
            let text = if !bus.modified && bus.source.is_some() {
                bus.source.clone().unwrap()
            } else {
                self.synthesize_bus(bus, beats_per_bar, ids)
            };
            push_region_text(buf, &text);
        }
    }

    /// Tier 3.2 / 3.3: emit model sends + ducks that have NO preserved region
    /// (UI-authored, or added after import). Sends/ducks that DO have a region
    /// are emitted in-place by the region loop via `emit_preserved_region`
    /// (verbatim or synthesized); we must not double-emit those, so we skip any
    /// whose verbatim `source` is carried by a preserved Send/Duck region.
    fn emit_model_sends_ducks_without_region(&self, buf: &mut String, ids: &Idents) {
        let send_region_sources: std::collections::HashSet<&str> = self
            .preserved
            .regions
            .iter()
            .filter(|r| r.kind == PreservedKind::Send)
            .map(|r| r.source.as_str())
            .collect();
        for (track_id, send) in self
            .tracks
            .iter()
            .flat_map(|t| t.sends.iter().map(move |s| (t.id, s)))
        {
            // A send with a matching preserved region was already emitted above.
            if send
                .source
                .as_deref()
                .is_some_and(|s| send_region_sources.contains(s))
            {
                continue;
            }
            let text = if !send.modified && send.source.is_some() {
                send.source.clone().unwrap()
            } else {
                self.synthesize_sends(track_id, send, ids)
            };
            push_region_text(buf, &text);
        }

        let duck_region_sources: std::collections::HashSet<&str> = self
            .preserved
            .regions
            .iter()
            .filter(|r| r.kind == PreservedKind::Duck)
            .map(|r| r.source.as_str())
            .collect();
        for duck in &self.ducks {
            // A duck with a matching preserved region was already emitted above.
            if duck
                .source
                .as_deref()
                .is_some_and(|s| duck_region_sources.contains(s))
            {
                continue;
            }
            let text = if !duck.modified && duck.source.is_some() {
                duck.source.clone().unwrap()
            } else {
                synthesize_duck(duck)
            };
            push_region_text(buf, &text);
        }
    }

    /// Tier 4.1: emit every model graph synth FROM THE MODEL, in the synth-decl
    /// section (so the tracks below can reference it — fixing the Phase-0
    /// forward-reference where a verbatim region landed after its referencing
    /// track). `!modified && source.is_some()` → verbatim source (byte-identical
    /// round trip); else → synthesized from the fields. The matching
    /// `PreservedKind::GraphSynth` region is SKIPPED by the region loop (it would
    /// otherwise double-emit), exactly as Tier 3.1 skips bus/master regions.
    fn emit_model_graph_synths(&self, buf: &mut String) {
        for g in &self.graph_synths {
            let text = if !g.modified && g.source.is_some() {
                g.source.clone().unwrap()
            } else {
                synthesize_graph_synth(g)
            };
            push_region_text(buf, &text);
        }
    }

    /// Tier 3.1: render a model `Bus` as `.lace` (the synthesized / future-edit
    /// path). Inputs reference tracks by their EMITTED identifier (`t_<id>`) —
    /// the DAW emitter names every track `track t_<id>`, so the bus must use the
    /// same ident for `inputs:` to resolve at render time (NOT the human
    /// `Track.name`, which is not what the emitted program declares). The FX
    /// chain reuses `EffectSpec::to_call`. Used when a bus has been edited or was
    /// authored in the UI (no verbatim source).
    /// Decide whether `t` takes the Tier 1.1 *reuse path* (each distinct shared
    /// pattern emitted once, played N times → a single `track t_<id>`) or the
    /// whole-track path (`None`), which writes the track's notes as one
    /// pattern of its own. `patterns_by_id` indexes `self.patterns` by id.
    fn track_reuse_plan(
        &self,
        t: &Track,
        beats_per_bar: f64,
        patterns_by_id: &std::collections::HashMap<u32, &Pattern>,
    ) -> Option<Vec<(f64, u32)>> {
        if t.clips.is_empty() || t.delay_beats.abs() > 1e-9 {
            return None;
        }
        let mut clips: Vec<&Clip> = t.clips.iter().collect();
        clips.sort_by(|a, b| { a.start_bars.partial_cmp(&b.start_bars).unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut segments: Vec<(f64, u32)> = Vec::new();
        let mut cursor_beats = 0.0_f64;
        for c in &clips {
            let pid = c.pattern_id?; // every clip must reference a pattern
            if c.audio.is_some()
                || c.muted
                || c.loop_clip
                || c.transpose != 0
                || (c.gain - 1.0).abs() > 1e-9
                || c.fade_in_beats.abs() > 1e-9
                || c.fade_out_beats.abs() > 1e-9
            {
                return None; // overlay the flat reuse form can't carry → legacy
            }
            let pat = patterns_by_id.get(&pid)?;
            // A clip shorter than its phrase is cut at its end, which the
            // `>>` form cannot say.
            if c.length_bars * beats_per_bar + 1e-6 < pat.length_beats {
                return None;
            }
            // The shared pattern must be flat-representable.
            if flat_pattern_body(&pat.notes, pat.length_beats).is_none() {
                return None;
            }
            let start_beats = c.start_bars * beats_per_bar;
            if start_beats + 1e-6 < cursor_beats {
                return None; // overlapping clips → legacy lane path
            }
            let gap = (start_beats - cursor_beats).max(0.0);
            segments.push((gap, pid));
            cursor_beats = start_beats + pat.length_beats;
        }
        Some(segments)
    }

    /// The track a `bus`, `send` or `duck` names for `track_id` in the
    /// playback text: `t_<id>`.
    pub(crate) fn bus_input_idents(&self, track_id: u32) -> Vec<String> {
        self.track_idents(track_id, &Idents::machine(self))
    }

    /// The tracks the text declares for `track_id`: one track, which plays
    /// every note of the DAW track.
    fn track_idents(&self, track_id: u32, ids: &Idents) -> Vec<String> {
        vec![ids.track(track_id)]
    }

    /// The `send(…)` of `track_id` to a bus.
    fn synthesize_sends(&self, track_id: u32, send: &Send, ids: &Idents) -> String {
        self.track_idents(track_id, ids)
            .iter()
            .map(|ident| synthesize_send(ident, send))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn synthesize_bus(&self, bus: &Bus, beats_per_bar: f64, ids: &Idents) -> String {
        let inputs = bus
            .inputs
            .iter()
            .flat_map(|id| self.track_idents(*id, ids))
            .collect::<Vec<_>>()
            .join(", ");
        let mut out = format!("bus {} {{\n  inputs: [{}]", ids.bus_head(&bus.name), inputs);
        for fx in bus.effects.iter().filter(|fx| fx.enabled) {
            out.push_str(&format!("\n  -> {}", fx.to_call_with(beats_per_bar, &|id| ids.track(id))));
        }
        out.push_str("\n}");
        out
    }

    /// Tier 3.1: render a model master mix-matrix as
    /// `master { mix [bus: gaindb, …] -> fx -> fx }` (the synthesized path, used
    /// for a UI-authored master with no preserved verbatim block). Gains emit in
    /// dB. Returns `None` when there's nothing to emit (no matrix and no FX).
    fn synthesize_master_mix(&self, beats_per_bar: f64) -> Option<String> {
        let active_fx: Vec<&EffectSpec> = if self.master_fx_bypass {
            Vec::new()
        } else {
            self.master_effects.iter().filter(|fx| fx.enabled).collect()
        };
        if self.master_mix.is_empty() && active_fx.is_empty() {
            return None;
        }
        let mut out = String::from("master {\n  mix [\n");
        for entry in &self.master_mix {
            out.push_str(&format!("    {}: {}db,\n", crate::song_text::bus_ident(&entry.bus), format_float(entry.gain_db)));
        }
        out.push_str("  ]");
        for fx in &active_fx {
            out.push_str(&format!("\n  -> {}", fx.to_call(beats_per_bar)));
        }
        if let Some(stage) = self.master_fader_stage(beats_per_bar) {
            out.push_str(&format!("\n  -> {stage}"));
        }
        out.push_str("\n}");
        Some(out)
    }

    /// Same as [`to_lace`], but prepends a metronome track (accent click on the
    /// first beat of each bar, a quieter click on the rest). Used for playback
    /// only — `bounce` and the preview use [`to_lace`].
    pub fn to_lace_with_metronome(&self) -> Result<String, EmitError> {
        self.emit(true, false)
    }

    fn preserved_names(&self) -> impl Iterator<Item = &str> {
        self.preserved
            .regions
            .iter()
            .filter_map(|region| region.label.as_deref())
            .chain(self.preserved.song_name.as_deref())
    }

    /// Build the audio-clip emission for the currently-active tracks: a deduped
    /// list of `sample <id> = <expr>` decls and, per placed clip, its absolute
    /// start (in bars) plus the placement expression (a bare `clip_N` ident, or
    /// `(clip_N |> fx… |> volume(..) |> pan(..))` when the owning track has a
    /// non-identity channel strip). Shared by the flat and segmented emit paths.
    ///
    /// Sprint 568: the segmented (mid-song tempo / per-section override) path now
    /// places audio clips too, instead of silently dropping them. The caller
    /// turns each `(start_bars, expr)` into `expr at beat(start_bars *
    /// beats_per_bar)` — a song-absolute *musical* beat. The runtime maps that
    /// beat through the section tempo map (see
    /// `AudioEngine::prepare_scheduled_oneshots_mapped`), so a clip placed after
    /// a tempo change lands at the correct wall-clock time; the emitted beat is
    /// therefore identical whether or not a tempo map is present, and import
    /// reads it back as `beats / beats_per_bar` unchanged.
    ///
    /// The strip is resolved from the track-level fader / FX rack (the
    /// `ClipStrip` model is track-level), matching the flat path; a per-section
    /// volume/pan override is not folded onto a clip.
    fn build_audio_clip_placements(
        &self,
        beats_per_bar: f64,
        track_active: &dyn Fn(&Track) -> bool,
        phrase_lanes: &[ResolvedPhraseLane],
    ) -> (Vec<(String, String)>, Vec<(f64, String)>) {
        let mut decls: Vec<(String, String)> = Vec::new();
        let mut ident_of: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        let mut placements: Vec<(f64, String)> = Vec::new();
        let reserved: std::collections::HashSet<_> = self.preserved_names().collect();
        let mut sample_names = (0..)
            .map(|index| format!("clip_{index}"))
            .filter(|name| !reserved.contains(name.as_str()));
        for t in self
            .tracks
            .iter()
            .filter(|t| !t.is_group && track_active(t))
        {
            let mut clips: Vec<&Clip> = t
                .clips
                .iter()
                .filter(|c| c.audio.is_some() && !c.muted)
                .collect();
            clips.sort_by(|a, b| {
                a.start_bars
                    .partial_cmp(&b.start_bars)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            for c in clips {
                let expr = c.audio.as_deref().unwrap_or("").trim();
                if expr.is_empty() {
                    continue;
                }
                let ident = if let Some(id) = ident_of.get(expr) {
                    id.clone()
                } else {
                    let id = sample_names.next().expect("generated sample identifier");
                    ident_of.insert(expr.to_string(), id.clone());
                    decls.push((id.clone(), expr.to_string()));
                    id
                };
                // Route the clip through its owning track's channel strip: FX
                // rack inserts first, then a non-unity volume, then a non-centre
                // pan — mirroring the engine's one-shot loop (inserts per channel,
                // then the volume·pan fader). A default track emits the bare
                // ident, so strip-free projects round-trip byte-identically.
                let mut chain = ident.clone();
                if !t.fx_bypass {
                    for fx in self.track_effects(t).iter().filter(|fx| fx.enabled) {
                        chain = format!("{} |> {}", chain, fx.to_call(beats_per_bar));
                    }
                }
                let routed_lane = phrase_lanes
                    .iter()
                    .find(|lane| lane.voice_ids.contains(&t.id));
                // A sample's `|> volume` is its strip gain, after the inserts:
                // the track fader, scaled by the folder's fader. Master pan
                // shifts every track's pan, as on note tracks.
                let (volume, pan) = {
                    let section = self.sections.iter().find(|section| {
                        c.start_bars >= section.start_bar
                            && c.start_bars < section.start_bar + section.length_bars
                    });
                    let overrides = section.and_then(|section| section.track_overrides.get(&t.id));
                    let group_volume = t
                        .group_id
                        .and_then(|id| self.tracks.iter().find(|track| track.id == id))
                        .map_or(1.0, |group| group.volume);
                    let volume = overrides.and_then(|value| value.volume).unwrap_or(t.volume) * group_volume;
                    let pan = (overrides.and_then(|value| value.pan).unwrap_or(t.pan)
                        + self.master_pan)
                        .clamp(-1.0, 1.0);
                    (volume, pan)
                };
                if (volume - 1.0).abs() > f64::EPSILON {
                    chain = format!("{} |> volume({})", chain, format_float(volume));
                }
                if pan.abs() > f64::EPSILON {
                    chain = format!("{} |> pan({})", chain, format_float(pan));
                }
                let placed = if let Some(lane) = routed_lane {
                    format!("route_sample(({}), {})", chain, lane.bus_name)
                } else if chain == ident {
                    chain
                } else {
                    format!("({})", chain)
                };
                placements.push((c.start_bars, placed));
            }
        }
        (decls, placements)
    }

    /// Establish the clock before eager effects and sample declarations run.
    fn emit_initial_clock(&self, buf: &mut String) -> String {
        let bpm = (self.bpm.round() as i64).to_string();
        let tempo = if self.preserved.regions.iter().any(|region| {
            matches!(region.kind, PreservedKind::RandomConst | PreservedKind::Other)
                && region.label.as_deref() == Some("BPM")
        }) {
            bpm
        } else {
            buf.push_str(&format!("const BPM = {bpm}\n\n"));
            "BPM".to_owned()
        };
        let (beats, unit) = self.time_signature;
        buf.push_str(&format!("ctx tempo = {tempo}\nctx time = {beats}/{unit}\n\n"));
        tempo
    }

    /// Emit the declarations read by eager sample expressions before the samples
    /// themselves. Return their indices so the routing tail does not emit them again.
    fn emit_audio_sources(
        &self,
        buf: &mut String,
        samples: &[(String, String)],
    ) -> std::collections::HashSet<usize> {
        let mut dependencies = std::collections::HashSet::new();
        if samples.is_empty() {
            return dependencies;
        }

        let regions = &self.preserved.regions;
        let by_name: std::collections::HashMap<_, _> = regions.iter().enumerate()
            .filter(|(_, region)| matches!(region.kind, PreservedKind::RandomConst | PreservedKind::Other))
            .filter_map(|(index, region)| Some((region.label.as_deref()?, index)))
            .collect();
        let mut pending: Vec<&str> = samples.iter().map(|(_, source)| source.as_str()).collect();
        while let Some(source) = pending.pop() {
            for token in lovelace::Lexer::new(source).tokenize() {
                let lovelace::TokenKind::Ident(name) = token.kind else { continue };
                let Some(&index) = by_name.get(name.as_str()) else { continue };
                if dependencies.insert(index) {
                    pending.push(&regions[index].source);
                }
            }
        }

        for (index, region) in regions.iter().enumerate() {
            if dependencies.contains(&index) {
                push_region_text(buf, &region.source);
            }
        }
        for (name, source) in samples {
            buf.push_str(&format!("sample {name} = {source}\n"));
        }
        buf.push('\n');
        dependencies
    }

    /// Rewrite only routing operands, preserving imported DSP and bus endpoints.
    /// AST spans avoid changing declaration names, comments, or effect arguments.
    pub(crate) fn remap_routing_source(source: &str, endpoints: &std::collections::HashMap<String, Vec<String>>) -> String {
        use lovelace::ast::{Expr, Item, Spanned};
        type Endpoints = std::collections::HashMap<String, Vec<String>>;
        // A voice or a section part of a track routes like the whole track:
        // `pad_v1` and `pad_seg2` in the readable text, `t_3_1` in text the
        // DAW wrote for playback with one track per voice.
        fn lookup<'e>(endpoints: &'e Endpoints, name: &str) -> Option<&'e Vec<String>> {
            endpoints
                .get(name)
                .or_else(|| crate::song_text::part_base(name).and_then(|base| endpoints.get(base)))
                .or_else(|| crate::song_text::machine_voice_base(name).and_then(|base| endpoints.get(base)))
        }
        fn collect(expr: &Spanned<Expr>, endpoints: &Endpoints, source: &str,
            edits: &mut Vec<(usize, usize, String)>) {
            match &expr.node {
                Expr::Array(items) => {
                    // A list of inputs is written again as a whole when an
                    // input changes, so the voices of one track that expand
                    // to the same endpoints are listed once.
                    let mut out: Vec<String> = Vec::new();
                    let mut changed = false;
                    for item in items {
                        let name = match &item.node { Expr::Ident(n) | Expr::String(n) => Some(n.as_str()), _ => None };
                        match name.and_then(|n| lookup(endpoints, n).map(|values| (n, values))) {
                            Some((name, values)) => {
                                if !matches!(values.as_slice(), [value] if value.trim_matches('"') == name) {
                                    changed = true;
                                }
                                for value in values {
                                    if out.contains(value) { changed = true; } else { out.push(value.clone()); }
                                }
                            }
                            None => out.push(source[item.span.start.offset..item.span.end.offset].to_string()),
                        }
                    }
                    // A list that already names its endpoints, in either
                    // spelling, keeps its spelling.
                    let written: Vec<&str> = items
                        .iter()
                        .map(|item| match &item.node {
                            Expr::Ident(n) | Expr::String(n) => n.as_str(),
                            _ => "",
                        })
                        .collect();
                    if written == out.iter().map(|value| value.trim_matches('"')).collect::<Vec<_>>() {
                        changed = false;
                    }
                    if changed {
                        edits.push((expr.span.start.offset, expr.span.end.offset, format!("[{}]", out.join(", "))));
                    }
                }
                Expr::Ident(name) | Expr::String(name) => {
                    if let Some(values) = lookup(endpoints, name) {
                        // An operand that already names its one endpoint keeps
                        // its spelling.
                        if let [value] = values.as_slice() {
                            if value.trim_matches('"') == name {
                                return;
                            }
                        }
                        let value = if values.len() == 1 { values[0].clone() }
                            else { format!("[{}]", values.join(", ")) };
                        edits.push((expr.span.start.offset, expr.span.end.offset, value));
                    }
                }
                Expr::Paren(inner) => collect(inner, endpoints, source, edits),
                Expr::Tuple(items) => {
                    for item in items { collect(item, endpoints, source, edits); }
                }
                _ => {}
            }
        }
        let parsed = lovelace::Parser::parse(source);
        let Some(program) = parsed.ast else { return source.to_string(); };
        let mut edits = Vec::new();
        for item in &program.items {
            match &item.node {
                Item::Bus(bus) => collect(&bus.inputs, endpoints, source, &mut edits),
                Item::Expr(expr) => {
                    if let Expr::Call { callee, args } = &expr.node {
                        if matches!(&callee.node, Expr::Ident(name) if name == "send") {
                            if let Some(arg) = args.first() { collect(&arg.value, endpoints, source, &mut edits); }
                        }
                    }
                }
                _ => {}
            }
        }
        let mut output = source.to_string();
        edits.sort_by_key(|edit| std::cmp::Reverse(edit.0));
        for (start, end, replacement) in edits { output.replace_range(start..end, &replacement); }
        output
    }

    /// Named lane sums are shared by the dry output, sends, buses and ducks.
    /// Inputs are track-name strings: segmented track declarations may appear
    /// later, but routing is installed before section playback schedules them.
    /// What a routing operand that names a track becomes: the track's lane
    /// bus, or the declared tracks that play it, as strings. Each track is
    /// found by its machine identifier, its name and its readable identifier.
    fn routing_endpoints(
        &self,
        lanes: &[ResolvedPhraseLane],
        rendered: &std::collections::HashMap<u32, Vec<String>>,
        ids: &Idents,
    ) -> std::collections::HashMap<String, Vec<String>> {
        let endpoint = |id: u32| -> Vec<String> {
            if let Some(lane) = lanes.iter().find(|lane| lane.owner_id == id) {
                vec![lane.bus_name.clone()]
            } else {
                rendered
                    .get(&id)
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|name| format!("\"{}\"", name))
                    .collect()
            }
        };
        let mut endpoints = std::collections::HashMap::new();
        for track in &self.tracks {
            endpoints.insert(format!("t_{}", track.id), endpoint(track.id));
        }
        for track in &self.tracks {
            endpoints.entry(track.name.clone()).or_insert_with(|| endpoint(track.id));
        }
        for track in &self.tracks {
            if let Some(ident) = ids.readable_track(track.id) {
                endpoints.entry(ident.to_string()).or_insert_with(|| endpoint(track.id));
            }
        }
        endpoints
    }

    fn emit_phrase_routing(
        &self,
        buf: &mut String,
        beats_per_bar: f64,
        lanes: &[ResolvedPhraseLane],
        rendered: &std::collections::HashMap<u32, Vec<String>>,
        ids: &Idents,
    ) {
        let endpoint = |id: u32| -> Vec<String> {
            if let Some(lane) = lanes.iter().find(|lane| lane.owner_id == id) {
                vec![lane.bus_name.clone()]
            } else {
                rendered
                    .get(&id)
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|name| format!("\"{}\"", name))
                    .collect()
            }
        };
        let endpoints = self.routing_endpoints(lanes, rendered, ids);
        for lane in lanes {
            let inputs = lane
                .voice_ids
                .iter()
                .flat_map(|id| rendered.get(id).into_iter().flatten())
                .map(|name| format!("\"{}\"", name))
                .collect::<Vec<_>>()
                .join(", ");
            buf.push_str(&format!(
                "bus {} {{\n  inputs: [{}]{}\n}}\n\n",
                lane.bus_name, inputs, lane.effect_suffix
            ));
        }
        for bus in &self.buses {
            if let Some(source) = bus.source.as_deref().filter(|_| !bus.modified) {
                push_region_text(buf, &Self::remap_routing_source(source, &endpoints));
                continue;
            }

            let inputs = bus
                .inputs
                .iter()
                .flat_map(|id| endpoint(*id))
                .collect::<Vec<_>>()
                .join(", ");
            buf.push_str(&format!("bus {} {{\n  inputs: [{}]", ids.bus_head(&bus.name), inputs));
            for effect in bus.effects.iter().filter(|effect| effect.enabled) {
                buf.push_str(&format!("\n  -> {}", effect.to_call(beats_per_bar)));
            }
            buf.push_str("\n}\n\n");
        }
        for track in &self.tracks {
            if lanes
                .iter()
                .any(|lane| lane.owner_id != track.id && lane.voice_ids.contains(&track.id))
            {
                continue;
            }
            for send in &track.sends {
                if let Some(source) = send.source.as_deref().filter(|_| !send.modified) {
                    // A send has one source operand; expand polyphonic/segmented
                    // track endpoints into separate sends without changing gain.
                    for value in endpoint(track.id) {
                        let mut send_endpoints = endpoints.clone();
                        send_endpoints.insert(track.name.clone(), vec![value.clone()]);
                        if let Some(ident) = ids.readable_track(track.id) {
                            send_endpoints.insert(ident.to_string(), vec![value.clone()]);
                        }
                        send_endpoints.insert(format!("t_{}", track.id), vec![value]);
                        // One line per send, as a send from the model below.
                        buf.push_str(Self::remap_routing_source(source, &send_endpoints).trim_end());
                        buf.push('\n');
                    }
                    continue;
                }

                let gain = send
                    .gain_db
                    .map(|gain| format!(", {}db", format_float(gain)))
                    .unwrap_or_default();
                for source in endpoint(track.id) {
                    buf.push_str(&format!("send({}, {}{})\n", source, crate::song_text::bus_ident(&send.bus), gain));
                }
            }
        }
        // Bus-source sends cannot be represented by Track.sends. Their
        // preserved regions remain authoritative even when phrase routing runs.
        for region in &self.preserved.regions {
            if region.kind == PreservedKind::Send && self.find_send_for_region(&region.source).is_none() {
                push_region_text(buf, &Self::remap_routing_source(&region.source, &endpoints));
            }
        }
        for duck in &self.ducks {
            let resolve = |name: &str| -> String {
                lanes
                    .iter()
                    .find(|lane| {
                        self.tracks.iter().any(|track| {
                            track.id == lane.owner_id && ids.refers_to_track(name, track.id, &track.name)
                        }) || name == format!("t_{}", lane.owner_id)
                    })
                    .map(|lane| lane.bus_name.clone())
                    .unwrap_or_else(|| name.to_string())
            };
            let mut routed = duck.clone();
            routed.trigger = resolve(&duck.trigger);
            routed.target = resolve(&duck.target);
            push_region_text(buf, &synthesize_duck(&routed));
        }
    }

    /// Materialize phrase content only for rendering. The persisted model keeps
    /// reusable definitions and placement identity intact. Each distinct sound
    /// on a lane gets its own render track with the lane's mixer and insert FX.
    fn resolved_phrase_session_with_plan(&self, ids: &Idents, lane_effects: LaneEffects) -> (Self, Vec<ResolvedPhraseLane>) {
        let mut resolved = self.clone();
        let mut lanes = Vec::new();
        let mut next_id = self.tracks.iter().map(|t| t.id).max().unwrap_or(0);
        resolved.tracks.clear();
        for track in &self.tracks {
            let mut groups: Vec<(Option<u32>, Track)> = Vec::new();
            for clip in &track.clips {
                let (placement, instrument) = self.resolve_placement(clip);
                let key = instrument.map(|i| i.id);
                let group_index = match groups.iter().position(|(id, _)| *id == key) {
                    Some(index) => index,
                    None => {
                        let mut voice = track.clone();
                        voice.clips.clear();
                        if !groups.is_empty() {
                            // Pick an unused render-only id, including at u32::MAX.
                            loop {
                                next_id = next_id.wrapping_add(1);
                                if !self.tracks.iter().any(|t| t.id == next_id)
                                    && !resolved.tracks.iter().any(|t| t.id == next_id)
                                    && !groups.iter().any(|(_, t)| t.id == next_id)
                                {
                                    break;
                                }
                            }
                            voice.id = next_id;
                            for send in &mut voice.sends {
                                send.source = None;
                            }
                            for section in &mut resolved.sections {
                                if let Some(value) = section.track_overrides.get(&track.id).cloned()
                                {
                                    section.track_overrides.insert(voice.id, value);
                                }
                            }
                        }
                        Self::apply_placement_instrument(&mut voice, instrument);
                        groups.push((key, voice));
                        groups.len() - 1
                    }
                };
                groups[group_index].1.clips.push(placement);
            }
            if groups.is_empty() {
                resolved.tracks.push(track.clone());
            } else {
                let voice_ids = groups.iter().map(|(_, voice)| voice.id).collect::<Vec<_>>();
                let named_by_duck = self.ducks.iter().any(|duck| {
                    [duck.trigger.as_str(), duck.target.as_str()]
                        .iter()
                        .any(|name| ids.refers_to_track(name, track.id, &track.name))
                });
                let has_linked_placement = track.clips.iter().any(|clip| clip.pattern_id.is_some());
                if has_linked_placement && (voice_ids.len() > 1
                    || track.clips.iter().any(|clip| clip.audio.is_some())
                    || groups
                        .iter()
                        .any(|(_, voice)| voice.clips.iter().any(|clip| clip.audio.is_some()))
                    ) || named_by_duck
                {
                    let mut bus_name = format!("phrase_lane_{}", track.id);
                    while self.buses.iter().any(|bus| bus.name == bus_name) {
                        bus_name.push('_');
                    }
                    // One track that plays notes runs its own effects, as
                    // the mix program does. Several tracks, or audio clips
                    // placed apart from the notes, share the bus's effects.
                    let several_voices = voice_ids.len() > 1
                        || groups.iter().any(|(_, voice)| voice.clips.iter().any(|clip| clip.audio.is_some()));
                    let effects_on_bus = lane_effects == LaneEffects::OnBus && several_voices;
                    let effect_suffix = if effects_on_bus { self.lane_effect_suffix(track, ids) } else { String::new() };
                    lanes.push(ResolvedPhraseLane {
                        owner_id: track.id,
                        voice_ids: voice_ids.clone(),
                        effects_on_bus,
                        effect_suffix,
                        bus_name,
                    });
                    if effects_on_bus {
                        for (_, voice) in &mut groups {
                            voice.effects.clear();
                            voice.effect_chain_id = None;
                            voice.fx_bypass = true;
                        }
                    }
                }
                resolved
                    .tracks
                    .extend(groups.into_iter().map(|(_, track)| track));
            }
        }
        (resolved, lanes)
    }

    #[cfg(test)]
    fn resolved_phrase_session(&self) -> Self {
        self.resolved_phrase_session_with_plan(&Idents::machine(self), LaneEffects::OnBus).0
    }

    /// Writes the song. `readable` picks the identifiers: see
    /// [`Self::to_lace`] and [`Self::to_song_text`].
    fn emit(&self, metronome: bool, readable: bool) -> Result<String, EmitError> {
        self.emit_with(metronome, readable, LaneEffects::OnBus)
    }

    fn emit_with(&self, metronome: bool, readable: bool, lane_effects: LaneEffects) -> Result<String, EmitError> {
        let own = Idents::machine(self);
        // A duck end that is a track needs that track's lane bus, because the
        // engine ducks a bus or a signal, never a track.
        let duck_ends_on_a_track = self.ducks.iter().any(|duck| {
            self.tracks.iter().any(|track| {
                [duck.trigger.as_str(), duck.target.as_str()]
                    .iter()
                    .any(|name| own.refers_to_track(name, track.id, &track.name))
            })
        });
        if duck_ends_on_a_track
            || self
                .tracks
                .iter()
                .flat_map(|t| &t.clips)
                .any(|c| c.pattern_id.is_some())
        {
            let (resolved, mut lanes) = self.resolved_phrase_session_with_plan(&own, lane_effects);
            let ids = if readable {
                Idents::readable(&resolved, self)
            } else {
                Idents::machine_with(&resolved, self)
            };
            for lane in &mut lanes {
                if let Some(name) = ids.track_bus(lane.owner_id) {
                    lane.bus_name = name;
                }
                if lane.effects_on_bus {
                    if let Some(owner) = self.tracks.iter().find(|t| t.id == lane.owner_id) {
                        lane.effect_suffix = self.lane_effect_suffix(owner, &ids);
                    }
                }
            }
            return resolved.emit_resolved(metronome, &lanes, &ids);
        }
        let ids = if readable { Idents::readable(self, self) } else { own };
        self.emit_resolved(metronome, &[], &ids)
    }

    fn emit_resolved(
        &self,
        metronome: bool,
        phrase_lanes: &[ResolvedPhraseLane],
        ids: &Idents,
    ) -> Result<String, EmitError> {
        if self.tracks.is_empty() {
            return Err(EmitError::NoTracks);
        }

        // Tier 2.1 / 2.2: a song with mid-song tempo/time changes OR with
        // authored per-section transform overrides is emitted as one section per
        // segment, where the timeline is split at the union of tempo-change bars
        // and section boundaries. Each segment carries its own `ctx tempo`/`ctx
        // time` (Tier 2.1) and per-track pan/volume/transpose resolved from the
        // covering section's overrides (Tier 2.2). A song with neither takes the
        // original single-section path below unchanged — so a session with no
        // tempo changes and no per-section overrides round-trips byte-for-byte
        // as before (the legacy + Tier 1.1 reuse paths are untouched).
        // A tempo change is one line, and the tracks run across it.
        let has_section_overrides = self.sections.iter().any(|s| s.has_overrides());
        if has_section_overrides {
            return self.emit_segmented(metronome, phrase_lanes, ids);
        }

        let beats_per_bar = self.time_signature.0 as f64;
        let max_bars = self
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .map(|c| (c.start_bars + c.length_bars).ceil() as u32)
            .max()
            .unwrap_or(1)
            .max(1);

        // Group (folder) tracks: a lookup `id -> &Track` for the folders, plus a
        // helper that resolves a track's parent folder (if any). Folder tracks
        // produce no audio of their own — their mute / solo / volume fold into
        // their members below.
        let groups: std::collections::HashMap<u32, &Track> = self
            .tracks
            .iter()
            .filter(|t| t.is_group)
            .map(|t| (t.id, t))
            .collect();
        let group_of = |t: &Track| -> Option<&Track> { t.group_id.and_then(|gid| groups.get(&gid).copied()) };

        // Solo overrides mute: if anything (a track *or* a folder) is soloed,
        // only soloed things play. A member of a soloed folder counts as soloed;
        // a member whose folder is muted counts as muted.
        let any_solo = self.tracks.iter().any(|t| t.solo);
        let track_active = |t: &Track| -> bool {
            if t.muted {
                return false;
            }
            // solo_defeat exempts a track from the solo system — it stays
            // audible regardless of who else is soloed.
            if t.solo_defeat {
                let g = group_of(t);
                return !g.is_some_and(|g| g.muted);
            }
            let g = group_of(t);
            if any_solo {
                t.solo || g.is_some_and(|g| g.solo)
            } else {
                !g.is_some_and(|g| g.muted)
            }
        };
        // Volume contributed by a track's parent folder (1.0 when none).

        let total_song_beats = max_bars as f64 * beats_per_bar;

        // ── Audio clips (Clip.audio) → deduped `sample` decls + `at` placements.
        // Each audio clip is a sample-valued expression (a `file("…")` optionally
        // wrapped in the trim/fade/normalize/gain/reverse/stretch/pitch edit
        // chain) played once, linearly, at its recorded pitch. Identical source
        // expressions share one `sample` decl — a take placed at several
        // positions becomes one decl and many `at`s, mirroring the language
        // model. The decls are emitted with the synths below; the placements are
        // appended to the section body on their OWN lines (a `track + sample` is
        // a type error, so they are not `+`-joined with track refs). Muted /
        // un-soloed tracks contribute nothing.
        // A track is "pure audio" when it has clips and every one is an audio
        // clip: it emits ONLY `sample` decls + `at` placements, and is excluded
        // from the synth/pattern/track/section-ref machinery (which would emit a
        // `track` referencing a synth we never declared). A track that MIXES
        // note and audio clips is not pure-audio: its note clips take the normal
        // path and its audio clips are still placed by the pass below.
        let is_pure_audio = |t: &Track| -> bool {
            !t.clips.is_empty() && t.clips.iter().all(|c| c.audio.is_some())
        };
        // Sprint 565/566/568: the deduped `sample` decls + strip-carrying
        // placement exprs are built by the shared `build_audio_clip_placements`
        // helper (also used by the segmented path). Here the single section runs
        // at the song tempo, so `start_bars * beats_per_bar` IS the wall-clock
        // beat; the helper's routing (FX rack → volume → pan) and dedup are
        // identical to the pre-refactor inline loop.
        let (audio_sample_decls, audio_placement_specs) =
            self.build_audio_clip_placements(beats_per_bar, &track_active, phrase_lanes);
        let audio_placements: Vec<String> = audio_placement_specs
            .iter()
            .map(|(start_bars, placed)| {
                format!(
                    "{} at beat({})",
                    placed,
                    format_float(start_bars * beats_per_bar)
                )
            })
            .collect();

        let mut buf = String::new();

        // Plugin imports first, so the devices they bring in are in scope for
        // every synth/effect reference below. Empty-name entries are skipped.
        let mut emitted_import = false;
        for imp in &self.imports {
            if imp.names.is_empty() {
                continue;
            }
            buf.push_str(&format!(
                "from \"{}\" import {{ {} }}\n",
                imp.path,
                imp.names.join(", ")
            ));
            emitted_import = true;
        }
        if emitted_import {
            buf.push('\n');
        }

        let tempo = self.emit_initial_clock(&mut buf);
        self.emit_tempo_changes(&mut buf);
        self.emit_groups(&mut buf, ids);

        // Phase 0.2/0.1: resolve each non-group track to the synth identifier it
        // should reference. A track that was imported from a named `synth`
        // carries `source_synth`; we reuse that identifier (so the round trip
        // keeps the user's name) when it's unique among the tracks that claim
        // it. When the referenced synth is a graph synth (preserved verbatim
        // and/or a Tier-4.1 model `GraphSynth`), we must NOT also emit a
        // generated `synth` decl for it — the graph-synth decl is emitted by
        // `emit_model_graph_synths` (just below this loop, in the synth section).
        // `synth_ident_for` returns the name to reference; the loop below emits
        // the generated `synth … { out = … }` only for non-graph synths.
        let graph_synth_names = self.graph_synth_names();
        let synth_ident_for = self.synth_ident_for(&graph_synth_names, ids);

        for t in self.tracks.iter().filter(|t| !t.is_group) {
            let synth_ident = synth_ident_for(t);
            // The synth is already declared by a graph-synth decl (preserved
            // verbatim region and/or Tier-4.1 model) — don't emit a generated
            // decl that would shadow / duplicate it.
            if graph_synth_names.contains(synth_ident.as_str()) {
                continue;
            }
            // A pure-audio track has no instrument to emit — its clips become
            // `sample` decls + `at` placements below. Emitting `synth s_X { out
            // = }` for it would be invalid.
            if is_pure_audio(t) {
                continue;
            }
            buf.push_str(&format!("synth {} {{\n  out = {}\n}}\n\n", synth_ident, sound_expression(&t.instrument)));
        }

        let sample_dependencies = self.emit_audio_sources(&mut buf, &audio_sample_decls);

        // Tier 4.1: graph synths WITHOUT a preserved region (UI-authored / added
        // after import) are emitted here, in the synth-decl section, so the
        // tracks below can reference them. Graph synths WITH a region are emitted
        // by the preserved-region loop (verbatim / synthesized) further down.
        self.emit_model_graph_synths(&mut buf);

        // Tier 1.1 — pattern reuse. Index the shared patterns by id and decide,
        // per track, whether it can take the *reuse path* (its clips are all
        // flat-representable instances of shared patterns, non-overlapping,
        // bar-aligned, no per-clip/track overlays the flat form can't carry).
        // Qualifying tracks emit each distinct referenced pattern ONCE and play
        // it N times; everything else takes the legacy whole-track lane path.
        let patterns_by_id: std::collections::HashMap<u32, &Pattern> =
            self.patterns.iter().map(|p| (p.id, p)).collect();
        // The reuse plan for a track: an ordered list of (gap_before_beats,
        // pattern_id) segments forming the track's play expression. `None` ⇒
        // legacy path. Extracted to `track_reuse_plan` so the bus emitter can
        // ask the same question (reuse-path track → one `t_<id>`; legacy →
        // per-lane idents) without duplicating the decision.
        let reuse_plan = |t: &Track| -> Option<Vec<(f64, u32)>> {
            self.track_reuse_plan(t, beats_per_bar, &patterns_by_id)
        };

        // The text for people writes a track's clips as a list of clips,
        // unless the track is simple enough for one pattern of its notes.
        let song_bars = max_bars as f64;
        let writes_clips = |t: &Track| ids.for_people() && self.writes_clip_list(t, song_bars);

        // Which tracks take the reuse path, and their segment plans.
        let track_plans: Vec<(&Track, Option<Vec<(f64, u32)>>)> = self
            .tracks
            .iter()
            .filter(|t| !t.is_group && !is_pure_audio(t))
            .map(|t| (t, if writes_clips(t) { None } else { reuse_plan(t) }))
            .collect();

        // Emit each shared pattern referenced by at least one reuse-path track
        // EXACTLY ONCE, plus the rest-patterns used to position instances.
        let mut used_pattern_ids: Vec<u32> = Vec::new();
        let mut gap_durations: std::collections::HashSet<i64> = std::collections::HashSet::new();
        for (_t, plan) in &track_plans {
            if let Some(segs) = plan {
                for &(gap, pid) in segs {
                    if !used_pattern_ids.contains(&pid) {
                        used_pattern_ids.push(pid);
                    }
                    if gap > 1e-6 {
                        gap_durations.insert((gap * 1920.0).round() as i64);
                    }
                }
            }
        }
        // Pattern identifier: the preserved source name where it's unique among
        // the used patterns, else a synthetic `pat_<id>` (mirrors synth naming).
        let mut pattern_name_claims: std::collections::HashMap<&str, usize> =
            std::collections::HashMap::new();
        for &pid in &used_pattern_ids {
            if let Some(name) = patterns_by_id.get(&pid).and_then(|p| p.source_name.as_deref()) {
                *pattern_name_claims.entry(name).or_insert(0) += 1;
            }
        }
        let pattern_ident = |pid: u32| -> String {
            let kept = patterns_by_id
                .get(&pid)
                .and_then(|p| p.source_name.as_deref())
                .filter(|name| pattern_name_claims.get(name).copied() == Some(1));
            ids.phrase(pid, kept)
        };
        let gap_ident = |ticks: i64| -> String { format!("gap_{ticks}") };
        for &pid in &used_pattern_ids {
            let pat = patterns_by_id[&pid];
            let body = flat_pattern_body(&pat.notes, pat.length_beats)
                .expect("reuse-path patterns are flat-representable by construction");
            buf.push_str(&format!("pattern {} = {{\n  {}\n}}\n\n", ids.phrase_head(pid, &pattern_ident(pid)), body));
        }
        let mut gap_ticks_sorted: Vec<i64> = gap_durations.into_iter().collect();
        gap_ticks_sorted.sort_unstable();
        for &ticks in &gap_ticks_sorted {
            let beats = ticks as f64 / 1920.0;
            buf.push_str(&format!(
                "pattern {} = {{\n  r:{}\n}}\n\n",
                gap_ident(ticks),
                beats_to_dur_quantized(beats)
            ));
        }

        // Every other track plays one pattern of its own notes. Notes that
        // overlap play at once, on lines joined with `+` (see
        // `notes_pattern_body`), so the track's effects run once, on the sum.
        let own_notes: Vec<&Track> = track_plans.iter().filter(|(_t, plan)| plan.is_none()).map(|(t, _)| *t).collect();
        let mut declared_phrases: Vec<u32> = Vec::new();
        for t in &own_notes {
            if writes_clips(t) {
                self.emit_clip_patterns(&mut buf, t, ids, beats_per_bar, &mut declared_phrases);
                continue;
            }
            // The text for people keeps the notes in place and writes the
            // delay as a setting. The playback text moves the notes.
            let events = match ids.for_people() {
                true => track_note_events(&Track { delay_beats: 0.0, ..(*t).clone() }, beats_per_bar),
                false => track_note_events(t, beats_per_bar),
            };
            buf.push_str(&format!(
                "pattern {} = {{\n  {}\n}}\n\n",
                ids.notes(t.id),
                notes_pattern_body(events, total_song_beats)
            ));
        }

        // Reuse-path tracks: ONE `track t_<id>` that plays a `>>`-sequence of
        // shared pattern references (with rest-patterns for the gaps), so a
        // pattern referenced K times is declared once and played K times.
        for (t, plan) in &track_plans {
            let Some(segs) = plan else { continue };
            let synth_ident = synth_ident_for(t);
            let mut refs: Vec<String> = Vec::new();
            for &(gap, pid) in segs {
                if gap > 1e-6 {
                    refs.push(gap_ident((gap * 1920.0).round() as i64));
                }
                refs.push(pattern_ident(pid));
            }
            buf.push_str(&format!(
                "track {} {{\n  {} plays {}{}{}\n}}\n\n",
                ids.track_head(t.id, &ids.track(t.id)),
                synth_ident,
                refs.join(" >> "),
                self.written_effect_suffix(t, beats_per_bar, ids),
                self.track_settings_text(t, ids),
            ));
        }

        for t in &own_notes {
            let plays = match writes_clips(t) {
                true => self.clip_list_text(t, ids, beats_per_bar),
                false => ids.notes(t.id),
            };
            buf.push_str(&format!(
                "track {} {{\n  {} plays {}{}{}\n}}\n\n",
                ids.track_head(t.id, &ids.track(t.id)),
                synth_ident_for(t),
                plays,
                self.written_effect_suffix(t, beats_per_bar, ids),
                self.track_settings_text(t, ids),
            ));
        }

        // Master pan automation is additive into each track's pan transform. The static
        // `master_pan` is ignored when a curve is present (curve takes
        // over). Track-level pan curves get their breakpoint values
        // *summed* with the master-pan curve evaluated at the same
        // beat, so the runtime sees a single combined envelope.
        let master_pan_curve = self.master_automation.get("pan").filter(|pts| pts.len() >= 2);

        let mut section_lines: Vec<String> = Vec::new();
        let mut any_track_plays = false;
        for (t, _) in &track_plans {
            if track_active(t) {
                any_track_plays = true;
            } else if !self.written_when_silent(t, ids) {
                continue;
            }
            // The parent folder's fader folds into the track's fader.
            let vol_scale = self.group_scale(t, ids);
            let eff_volume = t.volume * vol_scale;
            // The track fader: a curve (≥2 points) overrides the static value,
            // and the parent folder's fader scales either.
            let volume_transform = automation_curve_lace(t.automation.get("volume"), vol_scale, beats_per_bar)
                .map(|env| format!(" |> fader({env})"))
                .or_else(|| { ((eff_volume - 1.0).abs() > 1e-6).then(|| format!(" |> fader({})", format_float(eff_volume)))
                    });
            // Master pan composition: static `master_pan` folds into the
            // track's pan transform additively (when no master pan curve);
            // when a master pan curve is present, evaluate it at the union
            // of breakpoint beats with the track's own pan curve and emit
            // a single combined `|> pan(line { … })`.
            let pan_offset = if master_pan_curve.is_some() { 0.0 } else { self.master_pan };
            let pan_transform = if let Some(track_pts) = t.automation.get("pan").filter(|v| v.len() >= 2) {
                // Track pan curve + optional master pan curve (or static
                // pan_offset). Sum each track breakpoint with the master
                // curve evaluated at that beat (or with pan_offset when
                // there's no master curve), clamping to [-1, 1].
                let combined: Vec<AutoPoint> = track_pts
                    .iter()
                    .map(|p| {
                        let master_at = master_pan_curve
                            .map(|m| eval_breakpoints(m, p.beat))
                            .unwrap_or(pan_offset);
                        AutoPoint {
                            beat: p.beat,
                            value: (p.value + master_at).clamp(-1.0, 1.0),
                            // Preserve the track curve's segment shape; the
                            // combine only shifts the value (master pan added
                            // per breakpoint), not the interpolation kind.
                            curve: p.curve,
                        }
                    })
                    .collect();
                automation_curve_lace(Some(&combined), 1.0, beats_per_bar)
                    .map(|env| format!(" |> pan({env})"))
            } else if let Some(master_pts) = master_pan_curve {
                // No track curve — emit the master pan curve as the track's
                // pan envelope, with the track's static pan added per
                // breakpoint.
                let shifted: Vec<AutoPoint> = master_pts
                    .iter()
                    .map(|p| AutoPoint {
                        beat: p.beat,
                        value: (p.value + t.pan).clamp(-1.0, 1.0),
                        // Carry the master curve's segment shape through.
                        curve: p.curve,
                    })
                    .collect();
                automation_curve_lace(Some(&shifted), 1.0, beats_per_bar)
                    .map(|env| format!(" |> pan({env})"))
            } else {
                let eff_pan = (t.pan + pan_offset).clamp(-1.0, 1.0);
                (eff_pan.abs() > 1e-6).then(|| format!(" |> pan({})", format_float(eff_pan)))
            };
            let mut line = format!("{}:{}bars", ids.track(t.id), max_bars);
            if let Some(v) = &volume_transform {
                line.push_str(v);
            }
            if let Some(p) = &pan_transform {
                line.push_str(p);
            }
            // Track transpose: a `transpose` automation curve (sprint
            // 375) takes precedence over the static `transpose`. The
            // runtime (sprint 371) reads the curve per-event and
            // applies the rounded semitone offset.
            if let Some(env) = automation_curve_lace(t.automation.get("transpose"), 1.0, beats_per_bar) {
                line.push_str(&format!(" |> transpose({env})"));
            } else if t.transpose != 0 {
                line.push_str(&format!(" |> transpose({})", t.transpose));
            }
            // Tier 1.4: the track's own swing overrides the session global;
            // `None` inherits `Session.swing`.
            let track_swing = t.swing.unwrap_or(self.swing);
            if track_swing > 1e-6 {
                line.push_str(&format!(" |> swing({})", format_float(track_swing.min(1.0))));
            }
            section_lines.push(line);
        }

        if metronome {
            buf.push_str(&format!(
                "synth s_metro {{\n  out = sine(@pitch) -> adsr(0.001, 0.03, 0.0, 0.02)\n}}\n\n\
                 pattern p_metro = {{\n  {}\n}}\n\n\
                 track t_metro {{\n  s_metro plays p_metro\n}}\n\n",
                metronome_pattern_body(total_song_beats as u32, beats_per_bar as u32)
            ));
            section_lines.push(format!(
                "t_metro:{}bars |> volume({})",
                max_bars,
                format_float(self.metronome_volume.clamp(0.0, 1.5)),
            ));
        }

        let rendered: std::collections::HashMap<u32, Vec<String>> = self
            .tracks
            .iter()
            .filter(|track| !track.is_group)
            .map(|track| {
                let names = if track.clips.iter().all(|clip| clip.audio.is_some())
                    && !track.clips.is_empty()
                {
                    Vec::new()
                } else {
                    self.track_idents(track.id, ids)
                };
                (track.id, names)
            })
            .collect();
        if !phrase_lanes.is_empty() {
            self.emit_phrase_routing(&mut buf, beats_per_bar, phrase_lanes, &rendered, ids);
        }
        let endpoints = self.routing_endpoints(phrase_lanes, &rendered, ids);

        // Build a placeholder synth+pattern+track for an all-silent section
        // so the parser still has something to render when everything is
        // muted (and no track is soloed) and the metronome is off.
        if !metronome && !any_track_plays && audio_placements.is_empty() {
            buf.push_str(&format!(
                "synth s_silent {{\n  out = sine(@pitch)\n}}\n\n\
                 pattern p_silent = {{\n  r:{}bars\n}}\n\n\
                 track t_silent {{\n  s_silent plays p_silent\n}}\n\n",
                max_bars
            ));
            section_lines.push(format!("t_silent:{}bars", max_bars));
        }
        let mut section_body = section_lines.join("\n  + ");
        // Audio-clip placements follow the `+`-joined track refs on their own
        // lines (a `track + sample` is a type error, so they can't be joined
        // with `+`). For a pure-audio section, `section_body` starts empty and
        // becomes just the placements.
        for placement in &audio_placements {
            if !section_body.is_empty() {
                section_body.push_str("\n  ");
            }
            section_body.push_str(placement);
        }

        let main_section = std::iter::once("main".to_owned())
            .chain((2..).map(|index| format!("main_{index}")))
            .find(|candidate| {
                !self
                    .preserved_names()
                    .any(|name| name == candidate.as_str())
            })
            .expect("generated arrangement section identifier");
        let main_label = if main_section == "main" {
            ""
        } else {
            " \"main\""
        };
        buf.push_str(&format!(
            "section {main_section}{main_label} {{\n  {section_body}\n}}\n\n"
        ));

        // Phase 0.2: keep the song's original identifier on a round trip
        // instead of regenerating `daw_session`. Falls back to `daw_session`
        // for UI-authored sessions that never had a `.lace` song name.
        self.emit_named_stretches(&mut buf, ids);
        self.emit_markers(&mut buf, ids);
        let song_name = self.preserved.song_name.as_deref().unwrap_or("daw_session");
        buf.push_str(&format!("song {}{} {{\n", song_name, self.title_text(ids)));
        buf.push_str(&format!("  ctx tempo = {tempo}\n"));
        buf.push_str(&format!(
            "  ctx time = {}/{}\n\n",
            self.time_signature.0, self.time_signature.1
        ));
        buf.push_str(&format!("  structure {{ {main_section} }}\n}}\n\n"));

        // Phase 0.1: re-emit preserved verbatim regions (bus / master / duck /
        // send / graph synths / mid-song ctx / random consts) character-for-
        // character. They live at top level alongside the generated program so
        // their name references still resolve syntactically. These are the
        // read-only regions the non-destructive round trip protects — emitted
        // after the song so any `master`/`bus`/`send` sees the tracks declared
        // above, before `play(…)` runs.
        // Tier 3.1: Bus / Master regions emit from the first-class model
        // (verbatim while unmodified — byte-identical — else synthesized);
        // everything else emits from its verbatim slice. `emit_preserved_region`
        // makes this dispatch in source order, preserving interleaving with
        // duck / send regions.
        // Tier 4.1: GraphSynth regions are SKIPPED here — graph synths are
        // emitted from the model in the synth-decl section above (so the tracks
        // can reference them), exactly as Tier 3.1 skips bus/master regions.
        for (index, region) in self.preserved.regions.iter().enumerate() {
            if sample_dependencies.contains(&index) {
                continue;
            }
            if !phrase_lanes.is_empty()
                && matches!(
                    region.kind,
                    PreservedKind::Bus | PreservedKind::Send | PreservedKind::Duck
                )
            {
                continue;
            }
            if region.kind == PreservedKind::GraphSynth {
                continue;
            }
            self.emit_preserved_region(region, &mut buf, beats_per_bar, ids, &endpoints);
        }

        // Master FX rack — `master { mix -> fx1 -> fx2 -> ... }`. Emitted
        // before `play(daw_session)` so the engine sees the chain at the
        // moment `play()` runs. (Lovelace β.0 / PL-000009 made this
        // actually audible.) Disabled fx are skipped.
        //
        // `master_fx_bypass` shortcuts the whole chain — kept in the rack
        // so it can be flipped back on, mirroring per-track `fx_bypass`.
        // When a `master { … }` block was kept as written above, the rack
        // and the fader are its last stages, and no second block is written.
        if phrase_lanes.is_empty() {
            self.emit_model_buses_without_region(&mut buf, beats_per_bar, ids);
            self.emit_model_sends_ducks_without_region(&mut buf, ids);
        }
        self.emit_master_tail(&mut buf, beats_per_bar, ids);

        buf.push_str(&format!("play({})\n", song_name));

        Ok(buf)
    }

    /// Emit the trailing `master { … }` block for both emit paths, choosing one
    /// of three forms in priority order:
    ///   1. A `master` block was kept as written → already emitted with the
    ///      rack and the fader as its last stages; emit nothing here.
    ///   2. Tier 3.1 model master mix-matrix (`master_mix` populated, UI-authored)
    ///      → synthesize `master { mix [bus: gaindb, …] -> fx }`.
    ///   3. The DAW's implicit master FX rack → `master { mix -> fx -> … }`.
    fn emit_master_tail(&self, buf: &mut String, beats_per_bar: f64, ids: &Idents) {
        let has_preserved_master = self
            .preserved
            .regions
            .iter()
            .any(|r| r.kind == PreservedKind::Master);
        if has_preserved_master {
            return;
        }
        if !self.master_mix.is_empty() {
            if let Some(text) = self.synthesize_master_mix(beats_per_bar) {
                push_region_text(buf, &text);
            }
            return;
        }
        let stages: Vec<String> =
            self.master_rack_stages(beats_per_bar, ids).into_iter().chain(self.master_fader_stage(beats_per_bar)).collect();
        if !stages.is_empty() {
            buf.push_str(&format!("master {{ mix -> {} }}\n\n", stages.join(" -> ")));
        }
    }

    /// The number of stages a master block kept as text runs before the
    /// master rack. 0 when the session keeps no master block.
    pub(crate) fn kept_master_stages(&self) -> usize {
        let Some(region) = self.preserved.regions.iter().find(|r| r.kind == PreservedKind::Master) else { return 0 };
        let Some(program) = lovelace::Parser::parse(&region.source).ast else { return 0 };
        program
            .items
            .iter()
            .find_map(|item| match &item.node {
                lovelace::ast::Item::Master(decl) => Some(decl.effects.as_ref().map_or(0, |effects| {
                    let mut stages = Vec::new();
                    crate::lace_import::flatten_arrow(effects, &mut stages);
                    stages.len()
                })),
                _ => None,
            })
            .unwrap_or(0)
    }

    /// The effects of the master rack as stages of the master chain. The
    /// text for people writes an effect that does not play as `off(…)`. The
    /// playback text leaves it out.
    pub(crate) fn master_rack_stages(&self, beats_per_bar: f64, ids: &Idents) -> Vec<String> {
        self.master_effects
            .iter()
            .filter_map(|fx| match fx.enabled && !self.master_fx_bypass {
                true => Some(fx.to_call_with(beats_per_bar, &|id| ids.track(id))),
                false if ids.for_people() => Some(format!("off({})", fx.to_call_with(beats_per_bar, &|id| ids.track(id)))),
                false => None,
            })
            .collect()
    }

    /// The master fader as the last stage of the master chain: `fader(0)` when
    /// muted, the volume curve when it has two points, else the static level.
    /// `None` at unity.
    pub(crate) fn master_fader_stage(&self, beats_per_bar: f64) -> Option<String> {
        if self.master_muted {
            return Some("fader(0)".into());
        }
        if let Some(env) = automation_curve_lace(self.master_automation.get("volume"), 1.0, beats_per_bar) {
            return Some(format!("fader({env})"));
        }
        ((self.master_volume - 1.0).abs() > 1e-6).then(|| format!("fader({})", format_float(self.master_volume)))
    }

    /// The emit path for a song with a different mix per section.
    ///
    /// The single-section emitter above has one mix per track. Here the
    /// timeline `[0, max_bars)` is partitioned into contiguous *tempo segments*
    /// at the change bars, and each segment becomes its own `section` carrying a
    /// `ctx tempo` (and `ctx time`) in its body — a form the runtime honours
    /// per-section (it tracks an absolute sample cursor across sections, so a
    /// tempo change between two segments scales seconds-per-bar without
    /// corrupting cross-segment timing; verified in the design doc's spike).
    ///
    /// Note positions: clips were laid out (by the importer / UI) in *bars*
    /// against the song's initial beats-per-bar; we use that same factor to map
    /// bars→beats here, so a note at absolute bar B in a segment `[s, e)` is
    /// emitted at `(B - s)` bars into the segment. A change only alters
    /// seconds-per-bar, never which beat a bar starts on, so each segment is a
    /// clean partition of every track's events by absolute bar.
    fn emit_segmented(
        &self,
        metronome: bool,
        phrase_lanes: &[ResolvedPhraseLane],
        ids: &Idents,
    ) -> Result<String, EmitError> {
        // Bar→beat factor: the song's initial meter numerator. Held constant so
        // the segment slicing matches the importer's single-meter layout. (A
        // mid-song *meter* change still emits its `ctx time` for the runtime,
        // but does not re-grid clip layout — a documented Tier 2.1 limitation;
        // the critical case, switchback, is a pure tempo flip in constant 4/4.)
        let beats_per_bar = self.time_signature.0 as f64;

        let max_bars = self
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .map(|c| (c.start_bars + c.length_bars).ceil() as u32)
            .max()
            .unwrap_or(1)
            .max(1) as f64;

        // Segment boundaries: the UNION (Tier 2.2) of 0, max_bars, each in-range
        // tempo-change bar (Tier 2.1), AND each in-range authored-section
        // boundary (start and end). Splitting at section boundaries too lets a
        // per-section transform apply to exactly its bar range; reconciling the
        // two boundary sources here is how sections and tempo segments compose
        // without either being duplicated in storage. Snapped to whole bars so
        // segments align to the grid. Sorted + deduped.
        let mut boundaries: Vec<f64> = vec![0.0, max_bars];
        let mut seg_meta: std::collections::BTreeMap<i64, (f64, Option<(u8, u8)>)> =
            std::collections::BTreeMap::new();
        for ch in &self.tempo_changes {
            let bar = ch.bar.round().clamp(0.0, max_bars);
            if bar > 0.0 && bar < max_bars {
                boundaries.push(bar);
            }
            seg_meta.insert(bar.round() as i64, (ch.bpm, ch.time_signature));
        }
        for sec in &self.sections {
            for edge in [sec.start_bar, sec.start_bar + sec.length_bars] {
                let bar = edge.round().clamp(0.0, max_bars);
                if bar > 0.0 && bar < max_bars {
                    boundaries.push(bar);
                }
            }
        }
        boundaries.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        boundaries.dedup_by(|a, b| (*a - *b).abs() < 1e-9);

        // Tier 2.2: the authored `Section` covering a given segment-start bar (if
        // any). Used to resolve per-track transform overrides and to name the
        // emitted section. A segment within a section returns that section; a
        // tempo-only split outside any section returns `None` (→ `seg_<k>` name,
        // track defaults).
        let section_at = |start_bar: f64| -> Option<&Section> {
            self.sections.iter().find(|s| {
                start_bar + 1e-9 >= s.start_bar && start_bar < s.start_bar + s.length_bars - 1e-9
            })
        };
        // Resolve a track's effective (pan, volume, transpose) for a segment:
        // the covering section's override for that track id, falling back to the
        // track-level default per field. This is the Tier 2.2 layering — the
        // per-section value wins within its range, the track default elsewhere.
        let resolve_track_xform = |sec: Option<&Section>, t: &Track| -> (f64, f64, i32) {
            let over = sec.and_then(|s| s.track_overrides.get(&t.id));
            let pan = over.and_then(|o| o.pan).unwrap_or(t.pan);
            let volume = over.and_then(|o| o.volume).unwrap_or(t.volume);
            let transpose = over.and_then(|o| o.transpose).unwrap_or(t.transpose);
            (pan, volume, transpose)
        };

        // Resolve the (bpm, time_sig) in force at a given segment-start bar:
        // walk the changes whose bar ≤ start, last one wins; default to the
        // session's bar-0 values.
        let resolve = |start_bar: f64| -> (f64, (u8, u8)) {
            let mut bpm = self.bpm;
            let mut ts = self.time_signature;
            for ch in &self.tempo_changes {
                if ch.bar.round() <= start_bar + 1e-9 {
                    bpm = ch.bpm;
                    if let Some(t) = ch.time_signature {
                        ts = t;
                    }
                }
            }
            let _ = &seg_meta;
            (bpm, ts)
        };

        // Group (folder) tracks + active/volume helpers — same semantics as the
        // single-section emitter (mute / solo / solo_defeat / folder volume).
        let groups: std::collections::HashMap<u32, &Track> = self
            .tracks
            .iter()
            .filter(|t| t.is_group)
            .map(|t| (t.id, t))
            .collect();
        let group_of = |t: &Track| -> Option<&Track> { t.group_id.and_then(|gid| groups.get(&gid).copied()) };
        let any_solo = self.tracks.iter().any(|t| t.solo);
        let track_active = |t: &Track| -> bool {
            if t.muted {
                return false;
            }
            if t.solo_defeat {
                return !group_of(t).is_some_and(|g| g.muted);
            }
            let g = group_of(t);
            if any_solo {
                t.solo || g.is_some_and(|g| g.solo)
            } else {
                !g.is_some_and(|g| g.muted)
            }
        };

        // Sprint 568: audio clips survive the tempo map. Build the deduped
        // `sample` decls + strip-carrying placement exprs (same helper the flat
        // path uses), then route each placement into the segment section it
        // falls in below. Each is emitted at its song-absolute *musical* beat
        // (`start_bars * beats_per_bar`); the runtime maps that beat through the
        // per-section tempo map so a clip placed after a tempo change lands at
        // the correct wall-clock time.
        let (audio_sample_decls, audio_placement_specs) =
            self.build_audio_clip_placements(beats_per_bar, &track_active, phrase_lanes);

        let mut buf = String::new();

        // Plugin imports (shared across segments).
        let mut emitted_import = false;
        for imp in &self.imports {
            if imp.names.is_empty() {
                continue;
            }
            buf.push_str(&format!("from \"{}\" import {{ {} }}\n", imp.path, imp.names.join(", ")));
            emitted_import = true;
        }
        if emitted_import {
            buf.push('\n');
        }

        let tempo = self.emit_initial_clock(&mut buf);
        self.emit_groups(&mut buf, ids);

        // Synths (shared across segments). Mirrors the single-section path:
        // honour `source_synth` when it's a uniquely-claimed / graph-synth name,
        // else `s_<id>`; never re-declare a graph synth (its decl is emitted by
        // its own path).
        let graph_synth_names = self.graph_synth_names();
        let synth_ident_for = self.synth_ident_for(&graph_synth_names, ids);
        for t in self.tracks.iter().filter(|t| !t.is_group) {
            if !t.clips.is_empty() && t.clips.iter().all(|clip| clip.audio.is_some()) {
                continue;
            }
            let synth_ident = synth_ident_for(t);
            if graph_synth_names.contains(synth_ident.as_str()) {
                continue;
            }
            buf.push_str(&format!("synth {} {{\n  out = {}\n}}\n\n", synth_ident, sound_expression(&t.instrument)));
        }
        self.emit_model_graph_synths(&mut buf);
        let sample_dependencies = self.emit_audio_sources(&mut buf, &audio_sample_decls);
        if metronome {
            buf.push_str(
                "synth s_metro {\n  out = sine(@pitch) -> adsr(0.001, 0.03, 0.0, 0.02)\n}\n\n",
            );
        }

        // Per segment: slice each active track's events into the segment window,
        // re-base to segment-local beats, allocate lanes, emit patterns/tracks.
        // Section bodies list the lane tracks summed with `+`, prefixed by the
        // segment's `ctx tempo` / `ctx time`.
        let mut section_names: Vec<String> = Vec::new();
        let mut any_section_has_content = false;
        // Tier 2.2: dedupe emitted section names. The authored section name is
        // reused where it can be (Phase-0-style identifier preservation); if a
        // section is split into >1 segment (a tempo change lands inside it) or a
        // name collides, later uses get a `_<n>` suffix so the `.lace` stays
        // valid (one section decl per emitted segment).
        let mut used_section_names: std::collections::HashSet<_> =
            self.preserved_names().map(str::to_owned).collect();
        let mut rendered: std::collections::HashMap<u32, Vec<String>> =
            std::collections::HashMap::new();
        {
            for (si, window) in boundaries.windows(2).enumerate() {
                for track in self
                    .tracks
                    .iter()
                    .filter(|track| !track.is_group && (track_active(track) || self.written_when_silent(track, ids)))
                {
                    let events = track_note_events(track, beats_per_bar)
                        .into_iter()
                        .filter(|event| {
                            event.start >= window[0] * beats_per_bar - 1e-9
                                && event.start < window[1] * beats_per_bar - 1e-9
                        })
                        .collect::<Vec<_>>();
                    if events.is_empty() {
                        continue;
                    }
                    rendered.entry(track.id).or_default().push(ids.part_track(si, track.id));
                }
            }
            if !phrase_lanes.is_empty() {
                self.emit_phrase_routing(&mut buf, beats_per_bar, phrase_lanes, &rendered, ids);
            }
        }
        let endpoints = self.routing_endpoints(phrase_lanes, &rendered, ids);

        for (si, win) in boundaries.windows(2).enumerate() {
            let seg_start_bar = win[0];
            let seg_end_bar = win[1];
            let seg_bars = (seg_end_bar - seg_start_bar).max(1.0);
            let seg_start_beats = seg_start_bar * beats_per_bar;
            let seg_end_beats = seg_end_bar * beats_per_bar;
            let seg_total_beats = seg_bars * beats_per_bar;
            let (seg_bpm, seg_ts) = resolve(seg_start_bar);
            // Tier 2.2: the authored section covering this segment (drives the
            // per-track override resolution and the emitted section name).
            let seg_section = section_at(seg_start_bar);

            let mut seg_section_lines: Vec<String> = Vec::new();
            let mut any_track_plays = false;
            for t in self.tracks.iter().filter(|t| !t.is_group) {
                if !track_active(t) && !self.written_when_silent(t, ids) {
                    continue;
                }
                // Full-song events, then keep only those whose start lands in
                // this segment, re-based so the segment starts at beat 0.
                let events: Vec<NoteEvent> = track_note_events(t, beats_per_bar)
                    .into_iter()
                    .filter(|ev| { ev.start >= seg_start_beats - 1e-9 && ev.start < seg_end_beats - 1e-9
                    })
                    .map(|ev| NoteEvent { start: ev.start - seg_start_beats, ..ev })
                    .collect();
                if events.is_empty() {
                    continue;
                }
                let synth_ident = synth_ident_for(t);
                let pid = ids.part_notes(si, t.id);
                let tid = ids.part_track(si, t.id);
                buf.push_str(&format!("pattern {} = {{\n  {}\n}}\n\n", pid, notes_pattern_body(events, seg_total_beats)));
                buf.push_str(&format!(
                    "track {} {{\n  {} plays {}{}{}\n}}\n\n",
                    ids.track_part_head(t.id, &tid),
                    synth_ident,
                    pid,
                    self.written_effect_suffix(t, beats_per_bar, ids),
                    self.track_settings_text(t, ids),
                ));
                any_track_plays |= track_active(t);
                // Volume / pan / transpose folded into the line. Tier 2.2:
                // the per-section override (from the covering section) wins
                // over the track default per field; absent → the track
                // default — so a track panned `-0.08` in the DnB sections and
                // un-panned in the ballad sections emits `|> pan(-0.08)` only
                // in the DnB-segment lines.
                let (sec_pan, sec_volume, sec_transpose) = resolve_track_xform(seg_section, t);
                let eff_volume = sec_volume * self.group_scale(t, ids);
                let mut line = format!("{}:{}bars", tid, seg_bars as u32);
                if (eff_volume - 1.0).abs() > 1e-6 {
                    line.push_str(&format!(" |> fader({})", format_float(eff_volume)));
                }
                let eff_pan = (sec_pan + self.master_pan).clamp(-1.0, 1.0);
                if eff_pan.abs() > 1e-6 {
                    line.push_str(&format!(" |> pan({})", format_float(eff_pan)));
                }
                if sec_transpose != 0 {
                    line.push_str(&format!(" |> transpose({})", sec_transpose));
                }
                // Tier 1.4: per-track swing override; `None` inherits global.
                let track_swing = t.swing.unwrap_or(self.swing);
                if track_swing > 1e-6 {
                    line.push_str(&format!(" |> swing({})", format_float(track_swing.min(1.0))));
                }
                seg_section_lines.push(line);
            }

            if metronome {
                buf.push_str(&format!(
                    "pattern seg{}_p_metro = {{\n  {}\n}}\n\ntrack seg{}_t_metro {{\n  s_metro plays seg{}_p_metro\n}}\n\n",
                    si,
                    metronome_pattern_body(seg_total_beats as u32, beats_per_bar as u32),
                    si,
                    si,
                ));
                seg_section_lines.push(format!(
                    "seg{}_t_metro:{}bars |> volume({})",
                    si,
                    seg_bars as u32,
                    format_float(self.metronome_volume.clamp(0.0, 1.5)),
                ));
            }

            // Tier 2.2: name the emitted section after the authored section
            // covering it (sanitised to a valid ident), deduped; fall back to
            // `seg_<k>` for a tempo-only split outside any section.
            let seg_name = {
                let base = seg_section
                    .map(|s| ids.section_ident(&s.name))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("seg_{}", si));
                let mut name = base.clone();
                let mut n = 2;
                while used_section_names.contains(&name) {
                    name = format!("{}_{}", base, n);
                    n += 1;
                }
                used_section_names.insert(name.clone());
                name
            };
            // Sprint 568: audio-clip placements whose start bar falls in this
            // segment. Emitted at the song-absolute musical beat (the runtime
            // maps it through the tempo map); on their OWN body lines, since a
            // `track + sample` is a type error and can't be `+`-joined.
            let seg_placements: Vec<String> = audio_placement_specs
                .iter()
                .filter(|(sb, _)| *sb >= seg_start_bar - 1e-9 && *sb < seg_end_bar - 1e-9)
                .map(|(sb, placed)| {
                    format!("{} at beat({})", placed, format_float(sb * beats_per_bar))
                })
                .collect();

            // A segment with no note tracks still needs a `:bars` spacer so its
            // duration (and therefore the sample/beat position of every LATER
            // segment) is the segment's true length — not the play_section
            // fallback (4 bars) that a body of only one-shot placements would
            // trigger. So the silent placeholder is emitted whenever there are no
            // note lines, EVEN when audio placements are present; the placements
            // are then appended on their own lines (a `track + sample` is a type
            // error and can't be `+`-joined). Sprint 568.
            if !any_track_plays && !metronome {
                buf.push_str(&format!(
                    "synth seg{}_s_silent {{\n  out = sine(@pitch)\n}}\n\n\
                     pattern seg{}_p_silent = {{\n  r:{}bars\n}}\n\n\
                     track seg{}_t_silent {{\n  seg{}_s_silent plays seg{}_p_silent\n}}\n\n",
                    si, si, seg_bars as u32, si, si, si
                ));
                seg_section_lines.push(format!("seg{}_t_silent:{}bars", si, seg_bars as u32));
            } else {
                any_section_has_content = true;
            }
            let mut body = seg_section_lines.join("\n  + ");
            if !seg_placements.is_empty() {
                any_section_has_content = true;
            }
            for pl in &seg_placements {
                if !body.is_empty() {
                    body.push_str("\n  ");
                }
                body.push_str(pl);
            }
            let seg_head = match seg_section {
                Some(section) => ids.section_head(&seg_name, &section.name),
                None => seg_name.clone(),
            };
            buf.push_str(&format!(
                "section {} {{\n  ctx tempo = {}\n  ctx time = {}/{}\n\n  {}\n}}\n\n",
                seg_head,
                seg_bpm.round() as i64,
                seg_ts.0,
                seg_ts.1,
                body
            ));
            section_names.push(seg_name);
        }
        let _ = any_section_has_content;

        // Song block: bar-0 tempo/time, then the segment sections in order.
        self.emit_markers(&mut buf, ids);
        let song_name = self.preserved.song_name.as_deref().unwrap_or("daw_session");
        buf.push_str(&format!("song {}{} {{\n", song_name, self.title_text(ids)));
        buf.push_str(&format!("  ctx tempo = {tempo}\n"));
        buf.push_str(&format!(
            "  ctx time = {}/{}\n\n",
            self.time_signature.0, self.time_signature.1
        ));
        for name in &section_names {
            buf.push_str(&format!("  {}\n", name));
        }
        buf.push_str("}\n\n");

        // Preserved verbatim regions (bus / master / duck / send / graph synths
        // / random consts). NOTE: a preserved MidSongCtx region, if any, is
        // NOT re-emitted here — the tempo changes are now first-class on the
        // timeline and emitted as per-segment `ctx` above; re-emitting the old
        // verbatim ctx too would double the change. We filter those out.
        for (index, region) in self.preserved.regions.iter().enumerate() {
            if sample_dependencies.contains(&index) {
                continue;
            }
            if !phrase_lanes.is_empty()
                && matches!(
                    region.kind,
                    PreservedKind::Bus | PreservedKind::Send | PreservedKind::Duck
                )
            {
                continue;
            }
            if region.kind == PreservedKind::MidSongCtx {
                continue;
            }
            // Tier 4.1: GraphSynth regions are emitted from the model in the
            // synth-decl section above (so tracks can reference them); skip here.
            if region.kind == PreservedKind::GraphSynth {
                continue;
            }
            // Tier 3.1: Bus / Master from the model (verbatim while unmodified),
            // everything else verbatim — same dispatch as the flat path.
            self.emit_preserved_region(region, &mut buf, beats_per_bar, ids, &endpoints);
        }

        if phrase_lanes.is_empty() {
            self.emit_model_buses_without_region(&mut buf, beats_per_bar, ids);
            self.emit_model_sends_ducks_without_region(&mut buf, ids);
        }
        self.emit_master_tail(&mut buf, beats_per_bar, ids);

        buf.push_str(&format!("play({})\n", song_name));
        Ok(buf)
    }
}

/// Tier 2.2: sanitise an authored section name into a valid Lovelace ident for
/// emission — keep `[A-Za-z0-9_]`, map anything else to `_`, and ensure it
/// doesn't start with a digit (prefix `s_`). An empty/all-invalid name yields
/// `""`, which the caller replaces with the `seg_<k>` fallback.
pub(crate) fn sanitize_section_ident(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| { if c.is_ascii_alphanumeric() || c == '_' { c } else { '_'
            } })
        .collect();
    if out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        out.insert_str(0, "s_");
    }
    out
}


/// A click on every beat — `C6` on the first beat of each bar, `C5` otherwise —
/// each a 1/16 note followed by a 3/16 rest (one DAW "beat" = a 1/4 note).
fn metronome_pattern_body(total_beats: u32, beats_per_bar: u32) -> String {
    let bpb = beats_per_bar.max(1);
    (0..total_beats.max(1))
        .map(|i| {
            let click = if i % bpb == 0 { "C6" } else { "C5" };
            format!("{}:1/16 >> r:3/16", click)
        })
        .collect::<Vec<_>>()
        .join(" >> ")
}

/// `(absolute start in beats, length in beats, MIDI pitch, velocity 0..1)`.
/// One note event on the emitter's per-track timeline. Carries the per-note
/// attributes (Tier 1.2) alongside position/pitch/velocity so the legacy
/// lane-split emit path can re-emit them. The MIDI exporter uses the leaner
/// [`clip_note_events`] 4-tuple (it has no use for `(dirt: …)` etc.); the
/// emitter uses [`clip_note_events_attr`] which fills `attributes`.
#[derive(Debug, Clone, PartialEq)]
struct NoteEvent {
    start: f64,
    length: f64,
    pitch: u8,
    velocity: f32,
    attributes: std::collections::BTreeMap<String, f64>,
    expression: Option<NoteExpression>,
}

/// The notes a single clip contributes, positioned **relative to the clip's
/// start** (in beats), with the per-clip `transpose` applied and looping
/// expanded when `loop_clip` is set. Every note is clamped to the clip's
/// `length_bars` span; zero-length results are dropped. Returns
/// `(start_beats, length_beats, pitch, velocity)`. Shared by the `.lace`
/// emitter and the MIDI exporter so both agree.
pub(crate) fn clip_note_events(clip: &Clip, beats_per_bar: f64) -> Vec<(f64, f64, u8, f32)> {
    const EPS: f64 = 1e-9;
    let clip_len_beats = clip.length_bars * beats_per_bar;
    let pitch_of = |p: u8| (p as i32 + clip.transpose).clamp(0, 127) as u8;
    let gain = clip.gain.clamp(0.0, 1.0);
    // Fade envelope (over the whole slot, so a looped clip fades across the tile
    // sequence): velocities ramp 0→1 over the first `fade_in_beats` and 1→0 over
    // the last `fade_out_beats`, evaluated at each note's onset.
    let fade_in = clip.fade_in_beats.max(0.0);
    let fade_out = clip.fade_out_beats.max(0.0);
    let fade_at = |start: f64| -> f64 {
        let mut f = 1.0_f64;
        if fade_in > EPS && start < fade_in {
            f *= (start / fade_in).clamp(0.0, 1.0);
        }
        if fade_out > EPS {
            let to_end = clip_len_beats - start;
            if to_end < fade_out {
                f *= (to_end / fade_out).clamp(0.0, 1.0);
            }
        }
        f
    };
    let vel_of = |v: f32, start: f64| ((v as f64) * gain * fade_at(start)).clamp(0.0, 1.0) as f32;

    // One placement of the clip's notes, shifted by `offset` beats and clamped
    // to the slot.
    let push_copy = |offset: f64, out: &mut Vec<(f64, f64, u8, f32)>| {
        for n in &clip.notes {
            if n.muted {
                continue;
            }
            let start = offset + n.start_beats.max(0.0);
            if start >= clip_len_beats - EPS {
                continue;
            }
            let end = (start + n.length_beats).min(clip_len_beats);
            let len = (end - start).max(0.0);
            if len > EPS {
                out.push((start, len, pitch_of(n.pitch), vel_of(n.velocity, start)));
            }
        }
    };

    let mut out = Vec::new();
    if !clip.loop_clip {
        push_copy(0.0, &mut out);
        return out;
    }
    // Loop period: the smallest whole number of bars that contains all notes.
    let content_end = clip
        .notes
        .iter()
        .filter(|n| !n.muted)
        .map(|n| n.start_beats.max(0.0) + n.length_beats.max(0.0))
        .fold(0.0_f64, f64::max);
    if content_end <= EPS {
        return out; // nothing to loop
    }
    let unit_beats = clip
        .loop_unit_beats
        .filter(|unit| *unit > EPS)
        .unwrap_or_else(|| {
            ((content_end / beats_per_bar).ceil() * beats_per_bar).max(beats_per_bar)
        });
    let mut k = 0usize;
    while (k as f64) * unit_beats < clip_len_beats - EPS && k < 100_000 {
        push_copy(k as f64 * unit_beats, &mut out);
        k += 1;
    }
    out
}

/// Attribute-aware sibling of [`clip_note_events`] (Tier 1.2). Same geometry —
/// per-clip transpose / loop / gain / fade applied, notes clamped to the clip
/// span — but each event also carries the source note's `(name: value, …)`
/// attribute map so the emitter's lane path can re-emit them. The MIDI exporter
/// keeps using the leaner [`clip_note_events`] (it has no use for the
/// attributes). Returns `(start_beats, length_beats, pitch, velocity, attrs)`.
fn clip_note_events_attr(
    clip: &Clip,
    beats_per_bar: f64,
) -> Vec<(
    f64,
    f64,
    u8,
    f32,
    std::collections::BTreeMap<String, f64>,
    Option<NoteExpression>,
)> {
    const EPS: f64 = 1e-9;
    let clip_len_beats = clip.length_bars * beats_per_bar;
    let pitch_of = |p: u8| (p as i32 + clip.transpose).clamp(0, 127) as u8;
    let gain = clip.gain.clamp(0.0, 1.0);
    let fade_in = clip.fade_in_beats.max(0.0);
    let fade_out = clip.fade_out_beats.max(0.0);
    let fade_at = |start: f64| -> f64 {
        let mut f = 1.0_f64;
        if fade_in > EPS && start < fade_in {
            f *= (start / fade_in).clamp(0.0, 1.0);
        }
        if fade_out > EPS {
            let to_end = clip_len_beats - start;
            if to_end < fade_out {
                f *= (to_end / fade_out).clamp(0.0, 1.0);
            }
        }
        f
    };
    let vel_of = |v: f32, start: f64| ((v as f64) * gain * fade_at(start)).clamp(0.0, 1.0) as f32;

    let push_copy = |offset: f64,
                     out: &mut Vec<(
        f64,
        f64,
        u8,
        f32,
        std::collections::BTreeMap<String, f64>,
        Option<NoteExpression>,
    )>| {
        for n in &clip.notes {
            if n.muted {
                continue;
            }
            let start = offset + n.start_beats.max(0.0);
            if start >= clip_len_beats - EPS {
                continue;
            }
            let end = (start + n.length_beats).min(clip_len_beats);
            let len = (end - start).max(0.0);
            if len > EPS {
                out.push((
                    start,
                    len,
                    pitch_of(n.pitch),
                    vel_of(n.velocity, start),
                    n.attributes.clone(),
                    n.expression.clone(),
                ));
            }
        }
    };

    let mut out = Vec::new();
    if !clip.loop_clip {
        push_copy(0.0, &mut out);
        return out;
    }
    let content_end = clip
        .notes
        .iter()
        .filter(|n| !n.muted)
        .map(|n| n.start_beats.max(0.0) + n.length_beats.max(0.0))
        .fold(0.0_f64, f64::max);
    if content_end <= EPS {
        return out;
    }
    let unit_beats = clip
        .loop_unit_beats
        .filter(|unit| *unit > EPS)
        .unwrap_or_else(|| {
            ((content_end / beats_per_bar).ceil() * beats_per_bar).max(beats_per_bar)
        });
    let mut k = 0usize;
    while (k as f64) * unit_beats < clip_len_beats - EPS && k < 100_000 {
        push_copy(k as f64 * unit_beats, &mut out);
        k += 1;
    }
    out
}

/// Flatten all of a track's non-muted clips into one timeline of note events
/// with absolute beat positions, sorted by start (then by length). Applies the
/// track's `delay_beats` (clamping the resulting absolute start at 0).
/// Every note `track` plays, as `(start, length, pitch, velocity)` with
/// `start` the beat in the song.
#[cfg(test)]
pub(crate) fn track_notes(track: &Track, beats_per_bar: f64) -> Vec<(f64, f64, u8, f32)> {
    track_note_events(track, beats_per_bar).into_iter().map(|e| (e.start, e.length, e.pitch, e.velocity)).collect()
}

fn track_note_events(track: &Track, beats_per_bar: f64) -> Vec<NoteEvent> {
    let mut clips: Vec<&Clip> = track.clips.iter().collect();
    clips.sort_by(|a, b| {
        a.start_bars
            .partial_cmp(&b.start_bars)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let delay = track.delay_beats;
    let mut events: Vec<NoteEvent> = Vec::new();
    for clip in &clips {
        if clip.muted {
            continue;
        }
        let clip_start_beats = clip.start_bars * beats_per_bar;
        for (rel_start, len, pitch, vel, attributes, expression) in
            clip_note_events_attr(clip, beats_per_bar)
        {
            let raw = clip_start_beats + rel_start + delay;
            let start = raw.max(0.0);
            // A negative delay shaves any length that would have spilled into
            // negative time, so the note ends where it would have without delay.
            let len = if raw < 0.0 { (len + raw).max(0.0) } else { len };
            if len <= 1e-9 {
                continue;
            }
            events.push(NoteEvent {
                start,
                length: len,
                pitch,
                velocity: vel,
                attributes,
                expression,
            });
        }
    }
    events.sort_by(|a, b| {
        a.start
            .partial_cmp(&b.start)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.length.partial_cmp(&b.length).unwrap_or(std::cmp::Ordering::Equal),)
    });
    events
}

const CLIP_EPS: f64 = 1e-9;

/// The clips of a track that play notes, in the order they start.
fn note_clips(track: &Track) -> Vec<&Clip> {
    let mut clips: Vec<&Clip> = track.clips.iter().filter(|c| c.audio.is_none()).collect();
    clips.sort_by(|a, b| a.start_bars.partial_cmp(&b.start_bars).unwrap_or(std::cmp::Ordering::Equal));
    clips
}

/// Whether a clip plays its own notes, with no setting.
fn clip_is_plain(clip: &Clip) -> bool {
    clip.pattern_id.is_none()
        && !clip.loop_clip
        && !clip.muted
        && clip.name.as_deref().is_none_or(str::is_empty)
        && clip.color.is_none()
        && clip.comment.is_none()
        && !clip.locked
        && clip.transpose == 0
        && (clip.gain - 1.0).abs() <= 1e-9
        && clip.fade_in_beats.abs() <= 1e-9
        && clip.fade_out_beats.abs() <= 1e-9
}

/// Where the last note that sounds ends, in beats from the start.
fn notes_end(notes: &[Note]) -> f64 {
    notes.iter().filter(|n| !n.muted).map(|n| n.start_beats.max(0.0) + n.length_beats.max(0.0)).fold(0.0, f64::max)
}

/// The part a looped clip repeats when it gives none: the smallest whole
/// number of bars that holds its notes. The bounce does the same, see
/// [`clip_note_events`].
pub(crate) fn derived_loop_unit(notes: &[Note], beats_per_bar: f64) -> f64 {
    ((notes_end(notes) / beats_per_bar).ceil() * beats_per_bar).max(beats_per_bar)
}

/// For a clip of its own notes: the length its pattern is written to, and
/// the part a loop repeats. A looped clip's pattern lasts as long as the part
/// it repeats. Any other clip's pattern lasts as long as the clip.
fn own_clip_length(clip: &Clip, beats_per_bar: f64) -> (f64, f64) {
    let unit = clip.loop_unit_beats.filter(|u| *u > CLIP_EPS).unwrap_or_else(|| derived_loop_unit(&clip.notes, beats_per_bar));
    match clip.loop_clip {
        true => (unit, unit),
        false => (clip.length_bars * beats_per_bar, unit),
    }
}

/// The value of `loop:` for a clip whose pattern is written `written` beats
/// long and repeats every `unit` beats.
fn loop_text(unit: f64, written: f64) -> String {
    match (unit - written).abs() <= 1e-6 {
        true => "true".into(),
        false => beats_literal(unit),
    }
}

/// The notes of a pattern or a clip, as the pattern body writes them.
fn pattern_note_events(notes: &[Note]) -> Vec<NoteEvent> {
    let mut events: Vec<NoteEvent> = notes
        .iter()
        .filter(|n| !n.muted && n.length_beats > CLIP_EPS)
        .map(|n| NoteEvent {
            start: n.start_beats.max(0.0),
            length: n.length_beats,
            pitch: n.pitch,
            velocity: n.velocity,
            attributes: n.attributes.clone(),
            expression: n.expression.clone(),
        })
        .collect();
    events.sort_by(|a, b| {
        a.start
            .partial_cmp(&b.start)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.length.partial_cmp(&b.length).unwrap_or(std::cmp::Ordering::Equal))
    });
    events
}

/// A number as the shortest text that reads back as the same number.
fn exact_number(x: f64) -> String {
    if x.fract() == 0.0 && x.abs() < 1e15 { format!("{}", x as i64) } else { format!("{x}") }
}

/// `2beats`, `0.5beats`.
fn beats_literal(beats: f64) -> String {
    format!("{}beats", exact_number(beats))
}

/// Where a clip starts: `bar(n)` on a bar, else `beat(n)`.
fn clip_place_text(start_bars: f64, beats_per_bar: f64, bars: bool) -> String {
    match bars && start_bars.fract() == 0.0 {
        true => format!("bar({})", exact_number(start_bars)),
        false => format!("beat({})", exact_number(start_bars * beats_per_bar)),
    }
}

/// How long a clip lasts: `8bars` for whole bars, else in beats.
fn clip_length_text(length_bars: f64, beats_per_bar: f64, bars: bool) -> String {
    match bars && length_bars.fract() == 0.0 {
        true => format!("{}bars", exact_number(length_bars)),
        false => beats_literal(length_bars * beats_per_bar),
    }
}

/// Notes that start and end together with the same velocity, attributes and
/// expression. The text writes them as one chord, `[C4 E4 G4]:1`.
struct Chord {
    start: f64,
    length: f64,
    pitches: Vec<u8>,
    velocity: f32,
    attributes: std::collections::BTreeMap<String, f64>,
    expression: Option<NoteExpression>,
}

/// `events`, in start order, as chords in start order.
fn chords_of(events: Vec<NoteEvent>) -> Vec<Chord> {
    let tick = |beats: f64| (beats * 1920.0).round() as i64;
    let mut chords: Vec<Chord> = Vec::new();
    for ev in events {
        let joins = chords.iter_mut().rev().take_while(|c| tick(c.start) == tick(ev.start)).find(|c| {
            tick(c.length) == tick(ev.length)
                && (c.velocity - ev.velocity).abs() < 1e-3
                && c.attributes == ev.attributes
                && c.expression == ev.expression
        });
        match joins {
            Some(chord) => chord.pitches.push(ev.pitch),
            None => chords.push(Chord {
                start: ev.start,
                length: ev.length,
                pitches: vec![ev.pitch],
                velocity: ev.velocity,
                attributes: ev.attributes,
                expression: ev.expression,
            }),
        }
    }
    for chord in &mut chords {
        chord.pitches.sort_unstable();
    }
    chords
}

/// Greedy interval colouring: each chord, in start order, goes on the first
/// line whose last chord has ended. Chords that overlap land on separate
/// lines. Returns `[]` for no chords.
fn chord_lines(chords: Vec<Chord>) -> Vec<Vec<Chord>> {
    const EPS: f64 = 1e-6;
    let mut lines: Vec<Vec<Chord>> = Vec::new();
    for chord in chords {
        let target = lines
            .iter()
            .position(|line| line.last().map(|c| c.start + c.length).unwrap_or(0.0) <= chord.start + EPS);
        match target {
            Some(i) => lines[i].push(chord),
            None => lines.push(vec![chord]),
        }
    }
    lines
}

/// The body of the pattern a track plays: its notes, with rests up to
/// `total_beats`. Notes that overlap without starting and ending together
/// go on lines of their own, joined with `+`, which play at once:
///
/// ```text
/// [A3 C4 E4]:1 >> r:3
///   + r:1/4 >> A4:1/2 >> r:1/4
/// ```
fn notes_pattern_body(events: Vec<NoteEvent>, total_beats: f64) -> String {
    let lines = chord_lines(chords_of(events));
    if lines.is_empty() {
        return format!("r:{}", beats_to_dur_quantized(total_beats));
    }
    lines.iter().map(|line| chord_line_body(line, total_beats)).collect::<Vec<_>>().join("\n  + ")
}

/// One line of [`notes_pattern_body`]: rests filling the gaps, the chords,
/// and a rest out to `total_beats`.
fn chord_line_body(line: &[Chord], total_beats: f64) -> String {
    const EPS: f64 = 1e-6;
    let mut parts = Vec::with_capacity(line.len() * 2 + 1);
    let mut cursor = 0.0_f64;
    for chord in line {
        // The chords of a line do not overlap. A stray overlap from float
        // noise moves the chord later instead of failing.
        let start = chord.start.max(cursor);
        if start > cursor + EPS {
            parts.push(format!("r:{}", beats_to_dur_quantized(start - cursor)));
        }
        let dur = beats_to_dur_quantized(chord.length);
        parts.push(note_or_chord_token(&chord.pitches, &dur, chord.velocity, &chord.attributes, chord.expression.as_ref()));
        cursor = start + chord.length;
    }
    if cursor + EPS < total_beats {
        parts.push(format!("r:{}", beats_to_dur_quantized(total_beats - cursor)));
    }
    parts.join(" >> ")
}

/// Lovelace's default note velocity — notes at this velocity emit no
/// `(velocity: …)` attribute, and a note that arrives without one imports back
/// at this value. Both halves of that round trip read *this* constant
/// (`lace_import::note_velocity` / `chord_velocity`); they must never drift.
pub(crate) const DEFAULT_VELOCITY: f32 = 0.8;

/// Render a note's attribute list (Tier 1.2) as `(velocity: …, name: …, …)`,
/// or `""` when there's nothing to emit. `velocity` is included only when it
/// differs from Lovelace's default 0.8 (keeps the `.lace` tidy, matches the
/// pre-1.2 behaviour). The extra `attributes` (already deterministically
/// ordered by `BTreeMap`) follow, each formatted as a float. The parser
/// accepts any attribute name, so emitting them verbatim round-trips.
fn note_attribute_suffix(
    velocity: f32,
    attributes: &std::collections::BTreeMap<String, f64>,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if (velocity - DEFAULT_VELOCITY).abs() > 1e-3 {
        parts.push(format!("velocity: {}", format_velocity(velocity)));
    }
    for (name, value) in attributes {
        parts.push(format!("{}: {}", name, format_float(*value)));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("({})", parts.join(", "))
    }
}

fn note_expression_curve(curve: NoteExpressionCurve) -> &'static str {
    match curve {
        NoteExpressionCurve::Linear => "linear",
        NoteExpressionCurve::EaseIn => "ease_in",
        NoteExpressionCurve::EaseOut => "ease_out",
        NoteExpressionCurve::EaseInOut => "ease_in_out",
    }
}

fn format_expression_float(value: f64) -> String {
    if (value - value.round()).abs() < 1e-6 {
        format!("{}", value.round() as i64)
    } else {
        format_float(value)
    }
}

fn note_expression_range_source(range: &NoteExpressionRange) -> String {
    let range = range.clone().with_points(range.points.clone());
    if range.points.len() >= 2 {
        format!(
            "line {{ {} }}",
            range
                .points
                .iter()
                .map(|point| format!(
                    "{}: {}",
                    format_expression_float(point.position),
                    format_expression_float(point.value)
                ))
                .collect::<Vec<_>>()
                .join(", ")
        )
    } else {
        format!(
            "{}..{}",
            format_expression_float(range.from),
            format_expression_float(range.to)
        )
    }
}

fn note_expression_suffix(expression: Option<&NoteExpression>) -> String {
    let Some(expression) = expression else {
        return String::new();
    };
    let mut out = String::new();
    if let Some(bend) = expression.bend.as_ref() {
        out.push_str(&format!(
            " |> bend(semitones: {}, curve: \"{}\")",
            note_expression_range_source(bend),
            note_expression_curve(bend.curve),
        ));
    }
    for (name, periodic, depth_name) in [
        ("vibrato", expression.vibrato.as_ref(), "cents"),
        ("tremolo", expression.tremolo.as_ref(), "depth"),
    ] {
        let Some(periodic) = periodic else {
            continue;
        };
        let rate = match periodic.rate {
            NoteExpressionRate::Beats(beats) => format!("{}beats", format_expression_float(beats)),
            NoteExpressionRate::Hz(hz) => format!("{}hz", format_expression_float(hz)),
        };
        out.push_str(&format!(
            " |> {name}(rate: {rate}, {depth_name}: {}, curve: \"{}\")",
            note_expression_range_source(&periodic.depth),
            note_expression_curve(periodic.depth.curve),
        ));
    }
    out
}

/// Format one note/chord token at a given velocity + attributes. `pitches` with
/// >1 entry is a chord `[P1 P2 …]:dur`; a single pitch is `P:dur`. A
/// non-default velocity and any extra per-note attributes are appended as
/// `(velocity: …, name: …)` (Tier 1.2).
fn note_or_chord_token(
    pitches: &[u8],
    dur: &str,
    velocity: f32,
    attributes: &std::collections::BTreeMap<String, f64>,
    expression: Option<&NoteExpression>,
) -> String {
    let body = if pitches.len() == 1 {
        format!("{}:{}", midi_to_pitch(pitches[0]), dur)
    } else {
        let names: Vec<String> = pitches.iter().map(|&p| midi_to_pitch(p)).collect();
        format!("[{}]:{}", names.join(" "), dur)
    };
    let token = format!("{}{}", body, note_attribute_suffix(velocity, attributes));
    let expression = note_expression_suffix(expression);
    if expression.is_empty() {
        token
    } else {
        // A pattern transform binds looser than `>>`; grouping is therefore
        // required to keep this pipeline local to exactly this note/chord.
        format!("({token}{expression})")
    }
}

/// Tier 1.1: render a [`Pattern`]'s notes as a *flat* Lovelace pattern body
/// (sequence of single-notes / chords / rests) trimmed to the pattern's own
/// length, or `None` when the notes aren't flat-representable (true overlapping
/// polyphony of unequal length — those tracks fall back to the legacy lane
/// emitter; see the design doc). A "chord" is a maximal set of notes that share
/// the same start AND the same length AND the same velocity.
///
/// `notes` are positioned relative to the pattern start; `length_beats` is the
/// pattern's musical length (a trailing rest pads out to it).
fn flat_pattern_body(notes: &[Note], length_beats: f64) -> Option<String> {
    const EPS: f64 = 1e-6;
    let q = |b: f64| (b * 1920.0).round() as i64; // shared grid for grouping
    // Group notes by (start, length, velocity). Within a group the pitches form
    // a chord. Groups must not overlap (each group's [start, start+len) is
    // disjoint from the next) for the flat form to be faithful.
    let mut active: Vec<&Note> = notes.iter().filter(|n| !n.muted).collect();
    active.sort_by(|a, b| {
        a.start_beats
            .partial_cmp(&b.start_beats)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.length_beats.partial_cmp(&b.length_beats).unwrap_or(std::cmp::Ordering::Equal),)
    });
    // Build groups keyed by (q(start), q(length), q(velocity), attributes).
    // Tier 1.2: notes that share a start/length/velocity but carry *different*
    // attributes must NOT be merged into one chord token (a chord emits a single
    // attribute list), so the attribute map is part of the chord-grouping key.
    type AttrMap = std::collections::BTreeMap<String, f64>;
    let mut groups: Vec<(f64, f64, f32, AttrMap, Option<NoteExpression>, Vec<u8>)> = Vec::new();
    for n in &active {
        let key = (
            q(n.start_beats),
            q(n.length_beats),
            (n.velocity * 1000.0).round() as i64,
        );
        if let Some(g) = groups.iter_mut().find(|g| {
            (q(g.0), q(g.1), (g.2 * 1000.0).round() as i64) == key
                && g.3 == n.attributes
                && g.4 == n.expression
        }) {
            g.5.push(n.pitch);
        } else {
            groups.push((
                n.start_beats,
                n.length_beats,
                n.velocity,
                n.attributes.clone(),
                n.expression.clone(),
                vec![n.pitch],
            ));
        }
    }
    groups.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    // Verify non-overlap: each group must start at or after the previous
    // group's end. If two distinct groups overlap, this isn't flat-representable.
    let mut cursor = 0.0_f64;
    let mut parts: Vec<String> = Vec::new();
    for (start, length, velocity, attributes, expression, mut pitches) in groups {
        if start + EPS < cursor {
            return None; // overlap — needs real lane splitting
        }
        if start > cursor + EPS {
            let dur = beats_to_dur_quantized(start - cursor);
            parts.push(format!("r:{}", dur));
        }
        pitches.sort_unstable();
        let dur = beats_to_dur_quantized(length);
        parts.push(note_or_chord_token(
            &pitches,
            &dur,
            velocity,
            &attributes,
            expression.as_ref(),
        ));
        cursor = start + length;
    }
    if parts.is_empty() {
        // No notes — a pure rest pattern of the given length.
        if length_beats <= EPS {
            return None;
        }
        return Some(format!("r:{}", beats_to_dur_quantized(length_beats)));
    }
    if cursor + EPS < length_beats {
        parts.push(format!("r:{}", beats_to_dur_quantized(length_beats - cursor)));
    }
    Some(parts.join(" >> "))
}


const PITCH_CLASSES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

fn midi_to_pitch(midi: u8) -> String {
    let octave = (midi as i32 / 12) - 1;
    let pc = (midi as usize) % 12;
    format!("{}{}", PITCH_CLASSES[pc], octave)
}

/// Format a duration **in beats** as a Lovelace duration literal that reads
/// back as the same number of beats — under the *musical* `:N` convention
/// (Tier 2.3), shared by the runtime scheduler (`duration_value_to_beats`) and
/// the DAW importer (`duration_to_beats`):
///
/// - a bare integer `:N` is a **1/N note** ⇒ **`4/N` beats** (`:4` = 1 beat,
///   a quarter note; `:1` = 4 beats; `:8` = 0.5 beats);
/// - a ratio `:a/b` is **`(a/b) · 4` beats** (so `:1/4` = 1 beat, coinciding
///   with `:4`).
///
/// So to emit `X` beats we prefer the integer note value `N = 4/X` when that is
/// a clean positive integer (`X ∈ {4, 2, 1, 0.5, 0.25, …}` → `:1, :2, :4, :8,
/// :16, …`); otherwise we emit the reduced ratio `a/b` with `a/b = X/4`, so the
/// importer's `·4` recovers `X` exactly. This keeps the import↔emit round trip
/// invariant: `parse(beats_to_dur(X)) == X` for every value on the 1/1024-whole
/// lattice. Values *off* that lattice (legacy free-dragged notes, raw MIDI
/// ticks) are healed to the nearest lattice point — within 1/2048 of a whole
/// note — instead of erroring, so emit is total for positive durations.
fn beats_to_dur(beats: f64) -> Result<String, EmitError> {
    // `beats <= 0.0` alone does NOT reject NaN (every comparison against NaN is
    // false), and the healing tail below would then launder it into a bogus
    // duration: `(NaN * 1024).round().max(1.0)` is 1.0, emitting a silent
    // `1/1024` note. Infinity likewise saturates to a `u32::MAX` numerator.
    // Non-finite input is corrupt data, not lattice jitter — reject it.
    if !beats.is_finite() || beats <= 0.0 {
        return Err(EmitError::UnsupportedDuration(beats));
    }
    // Prefer the integer note form `:N` where N = 4/beats is a clean positive
    // integer (whole / half / quarter / eighth / … notes). Capped at the
    // lattice's finest spelling (a 1/1024 note) — a shorter near-integer value
    // is noise to be healed below, not a `:40000000` note.
    let note_value = 4.0 / beats;
    if (note_value - note_value.round()).abs() < 1e-6
        && note_value.round() >= 1.0
        && note_value.round() <= 1024.0
    {
        return Ok((note_value.round() as u32).to_string());
    }
    // Otherwise emit the ratio form `a/b` where `a/b = beats / 4` so the
    // runtime's `×4` recovers the beat count. Denominators cover powers of two
    // plus triplet (and finer) subdivisions, smallest first. The table runs to
    // 1024 (1/256 of a beat) so the piano roll's fine lattice — ⌥-free moves
    // snap to 16× the visible grid, up to 256 per beat — is exact for every
    // grid choice, triplets included.
    let whole_fraction = beats / 4.0;
    for &den in &[
        2u32, 3, 4, 6, 8, 12, 16, 24, 32, 48, 64, 96, 128, 192, 256, 384, 512, 768, 1024,
    ] {
        let num_f = whole_fraction * den as f64;
        // The `num_f <= u32::MAX` bound is load-bearing, not defensive: a huge
        // f64 is exactly integral, so it passes the fractional test, and
        // `as u32` saturates instead of wrapping. Without it, 1e18 beats
        // matched at den=2 and emitted `4294967295/2` — a plausible-looking
        // ratio wrong by nine orders of magnitude. Out-of-range values now fall
        // through to the tail, which rejects them.
        if (num_f - num_f.round()).abs() < 1e-6 && num_f >= 1.0 && num_f <= u32::MAX as f64 {
            let num = num_f.round() as u32;
            let g = gcd(num, den);
            let n = num / g;
            let d = den / g;
            return Ok(if d == 1 {
                // Multi-whole-note durations (e.g. 8 beats) have note value
                // 4/beats < 1, so they aren't expressible as an integer `:N`.
                // Emit the ratio `n/1`, which the importer reads as
                // `(n/1)·4 = 4n` beats. (`2/1` → 8 beats.) `2/1` lexes as a
                // ratio token, so this round-trips.
                format!("{}/1", n)
            } else {
                format!("{}/{}", n, d)
            });
        }
    }
    // Off-lattice float (legacy free-dragged note, humanize jitter, raw MIDI
    // ticks…): heal to the nearest 1/1024 of a whole note (1/256 beat,
    // ≤ ~2ms at 120 BPM) rather than refusing to emit — one stray note must
    // never brick saving or playback. Positive-but-tiny durations clamp up to
    // one lattice step instead of vanishing.
    let num_f = (whole_fraction * 1024.0).round().max(1.0);
    // `as u32` SATURATES rather than wrapping, so without this guard a nonsense
    // duration silently became a plausible-looking one: 1e18 beats emitted as
    // `4294967295/2`, i.e. ~8.6e9 beats, wrong by nine orders of magnitude and
    // impossible to spot in a `.lace` file. Beyond the lattice's reach is
    // corrupt data, not jitter — refuse it and let the caller decide.
    if num_f > u32::MAX as f64 {
        return Err(EmitError::UnsupportedDuration(beats));
    }
    let num = num_f as u32;
    let g = gcd(num, 1024);
    let (n, d) = (num / g, 1024 / g);
    Ok(if d == 1 { format!("{}/1", n) } else { format!("{}/{}", n, d) })
}

/// The emit **boundary**: turn any `Note.length_beats` (or rest gap) into a
/// duration token without ever failing, so one corrupt value cannot brick
/// saving or playback of a session the model happily stores.
///
/// This is deliberately thin. All the musical work — the 1/1024 lattice and the
/// healing of off-lattice floats — belongs to [`beats_to_dur`], which is total
/// for every duration a note can legally have. What remains here is the one
/// question the strict function refuses to answer: *what should emit do when
/// the value is not a duration at all?* Zero, negative, NaN, ±inf and
/// absurd-magnitude values are corrupt data rather than jitter, so they collapse
/// to the shortest representable note and the emit proceeds.
///
/// Sprint 594 note: this used to carry its own nearest-candidate search over a
/// second denominator table. Once `beats_to_dur` learned to heal (sprint 563),
/// that search became unreachable — verified over 2M positive finite inputs —
/// and the two tables had already drifted apart, the copy here missing
/// `192, 384, 512, 768, 1024`. A duplicate that can no longer run is a lie about
/// how the code works, so it is gone; there is now exactly one lattice.
fn beats_to_dur_quantized(beats: f64) -> String {
    beats_to_dur(beats).unwrap_or_else(|_| {
        // Smallest representable duration: a 1/1024 note = 1/256 beat.
        beats_to_dur(4.0 / 1024.0).expect("min duration is representable")
    })
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lovelace::{prepare_audio_engine,render_to_samples, Parser, RenderConfig};

    /// Write a short mono 16-bit sine WAV so audio-clip emit tests can render
    /// `file("…")` through the real runtime.
    fn write_test_wav(path: &std::path::Path, freq: f64, secs: f64) {
        let sr = 44100.0;
        let n = (sr * secs) as usize;
        let mut data = Vec::with_capacity(n * 2);
        for i in 0..n {
            let t = i as f64 / sr;
            let v = (0.5 * (2.0 * std::f64::consts::PI * freq * t).sin() * 32767.0) as i16;
            data.extend_from_slice(&v.to_le_bytes());
        }
        let data_len = data.len() as u32;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&(sr as u32).to_le_bytes());
        bytes.extend_from_slice(&(sr as u32 * 2).to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        bytes.extend_from_slice(&data);
        std::fs::write(path, bytes).expect("write test wav");
    }

    fn three_note_session() -> Session {
        Session {
            bpm: 120.0,
            time_signature: (4, 4),
            master_volume: 1.0,
            master_pan: 0.0,
            swing: 0.0,
            markers: vec![],
            title: None,
            author: None,
            notes: None,
            metronome_volume: 0.5,
            master_effects: vec![],
            loop_region: None,
            master_automation_view: None,
            master_fx_bypass: false,
            master_muted: false,
            imports: Vec::new(),
            preserved: Default::default(),
            instruments: Vec::new(),
            patterns: Vec::new(),
            tempo_changes: Vec::new(),
            effect_chains: Vec::new(),
            sections: Vec::new(),
            buses: Vec::new(),
            master_mix: Vec::new(),
            ducks: Vec::new(),
            graph_synths: Vec::new(),
            master_automation: std::collections::HashMap::new(),
            tracks: vec![Track {
                id: 1,
                name: "lead".into(),
                instrument: "saw(@pitch) -> lpf(1000, 0.5)".into(),
                source_synth: None,
                muted: false,
                solo: false,
                volume: 1.0,
                pan: 0.0,
                transpose: 0,
                effects: vec![],
                collapsed: false,
                height: None,
                locked: false,
                is_group: false,
                group_id: None,
                automation: Default::default(),
                automation_view: None,
                delay_beats: 0.0,
                solo_defeat: false,
                fx_bypass: false,
                icon: None,
                drum_view: false,
                swing: None,
                effect_chain_id: None,
                sends: Vec::new(),
                macros: Vec::new(),
                notes: None,
                color: None,
                clips: vec![Clip {
                    canvas_y: None,
                    id: 1,
                    start_bars: 0.0,
                    length_bars: 1.0,
                    pattern_id: None,
                    loop_unit_beats: None,
                    name: None,
                    transpose: 0,
                    loop_clip: false,
                    fade_in_beats: 0.0,
                    fade_out_beats: 0.0,
                    gain: 1.0,
                    locked: false,
                    color: None,
                    muted: false,
                    notes: vec![
                        Note {
                            pitch: 60,
                            start_beats: 0.0,
                            length_beats: 1.0,
                            velocity: 0.8,
                            muted: false,
                            attributes: std::collections::BTreeMap::new(),
                        expression: None,
                        },
                        Note {
                            pitch: 64,
                            start_beats: 1.0,
                            length_beats: 1.0,
                            velocity: 0.8,
                            muted: false,
                            attributes: std::collections::BTreeMap::new(),
                        expression: None,
                        },
                        Note {
                            pitch: 67,
                            start_beats: 2.0,
                            length_beats: 2.0,
                            velocity: 0.8,
                            muted: false,
                            attributes: std::collections::BTreeMap::new(),
                        expression: None,
                        },
                    ],
                    comment: None,
                    audio: None,
                }],
            }],
        }
    }

    #[test]
    fn tier31_synthesized_bus_emits_parses_and_renders() {
        // Tier 3.1: a MODEL-authored bus (no verbatim source) emits valid `.lace`
        // via the synthesized path — this is what a future frontend edit uses.
        // It must parse and render. Also exercise the synthesized master
        // mix-matrix.
        let mut s = three_note_session();
        // A bus summing the one track, with its own FX chain, authored in the
        // model (source: None ⇒ always synthesized).
        s.buses = vec![Bus {
            id: 1,
            name: "lead_bus".into(),
            inputs: vec![1], // Track id 1 ("lead")
            effects: vec![
                EffectSpec { kind: "compress".into(), params: vec![2.0, -12.0], ..Default::default() },
                EffectSpec { kind: "reverb".into(), params: vec![0.3, 0.5], ..Default::default() },
            ],
            source: None,
            modified: false,
        }];
        s.master_mix = vec![MasterMixEntry { bus: "lead_bus".into(), gain_db: -3.0, }];

        let lace = s.to_lace().expect("emit synthesized bus");

        // The synthesized bus names its input by the track's human name (not
        // `t_1`) and includes both FX in chain order.
        assert!(lace.contains("bus lead_bus {"), "missing bus block:\n{lace}");
        assert!(lace.contains("inputs: [t_1]"), "missing emitted-ident input:\n{lace}");
        assert!(lace.contains("-> compress(2.0, -12.0)"), "missing bus fx:\n{lace}");
        assert!(lace.contains("-> reverb(0.3, 0.5)"), "missing bus fx:\n{lace}");
        // The synthesized master mix-matrix.
        assert!(lace.contains("master {"), "missing master block:\n{lace}");
        assert!(lace.contains("mix ["), "missing mix matrix:\n{lace}");
        assert!(lace.contains("lead_bus: -3.0db"), "missing master mix row:\n{lace}");

        // It parses cleanly...
        let parse = Parser::parse(&lace);
        assert!(parse.errors.is_empty(), "synthesized lace failed to parse: {:?}\n{lace}", parse.errors);

        // ...and renders to real (non-silent) audio.
        let cfg = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 2.0,
            channels: 2,
            rng_seed: None,
        };
        let samples = render_to_samples(&lace, &cfg)
            .unwrap_or_else(|e| panic!("render synthesized bus: {e}\n--- emitted ---\n{lace}"));
        let max_amp = samples.iter().fold(0.0_f32, |m, &s| m.max(s.abs()));
        assert!(max_amp > 0.001, "synthesized-bus program rendered silent (max {max_amp})");
    }

    // ---- Buses and ducks over chord tracks ----

    /// Turn `session.tracks[0]` into an N-note chord held over the whole bar.
    fn make_chord_pad(session: &mut Session, pitches: &[u8]) {
        session.tracks[0].clips[0].notes = pitches
            .iter()
            .map(|&p| Note {
                pitch: p,
                start_beats: 0.0,
                length_beats: 4.0,
                velocity: 0.8,
                muted: false,
                attributes: std::collections::BTreeMap::new(),
            expression: None,
            })
            .collect();
    }

    #[test]
    fn a_bus_over_a_chord_track_takes_the_one_track_and_renders() {
        let mut s = three_note_session();
        make_chord_pad(&mut s, &[60, 64, 67]); // 3 overlapping notes → 3 lanes
        s.buses = vec![Bus {
            id: 1,
            name: "pad_bus".into(),
            inputs: vec![1],
            effects: vec![EffectSpec { kind: "reverb".into(), params: vec![0.3, 0.5], ..Default::default() }],
            source: None,
            modified: false,
        }];

        let lace = s.to_lace().expect("emit chord-track bus");
        // The chord is one track, and the bus takes that track.
        assert!(lace.contains("track t_1 {"), "the chord track is one track:\n{lace}");
        assert!(!lace.contains("t_1_0"), "the chord track is not split into voices:\n{lace}");
        assert!(lace.contains("inputs: [t_1]"), "the bus takes the chord track:\n{lace}");
        // Every identifier resolves — parse clean AND render non-silent.
        let parse = Parser::parse(&lace);
        assert!(parse.errors.is_empty(), "dangling ident / parse error: {:?}\n{lace}", parse.errors);
        let cfg = RenderConfig { sample_rate: 44100.0, duration_seconds: 2.0, channels: 2, rng_seed: None, };
        let samples = render_to_samples(&lace, &cfg)
            .unwrap_or_else(|e| panic!("render chord-track bus: {e}\n--- emitted ---\n{lace}"));
        assert!(samples.iter().any(|&x| x.abs() > 0.001), "chord-track bus rendered silent:\n{lace}");
    }

    #[test]
    fn monophonic_bus_emit_unchanged() {
        // Regression: a mono (sequential-note) track still emits `t_1` and the
        // bus still references `[t_1]` byte-identically to pre-584b.
        let mut s = three_note_session(); // three_note_session is sequential → 1 lane
        s.buses = vec![Bus {
            id: 1,
            name: "lead_bus".into(),
            inputs: vec![1],
            effects: vec![],
            source: None,
            modified: false,
        }];
        let lace = s.to_lace().expect("emit mono bus");
        assert!(lace.contains("inputs: [t_1]"), "mono bus input changed:\n{lace}");
        assert!(!lace.contains("t_1_0"), "mono track must not split into lanes:\n{lace}");
    }

    #[test]
    fn duck_over_polyphonic_pad_renders() {
        // The canonical sidechain: duck a chord PAD bus from a KICK bus. Before
        // 584b the pad bus dangled over the lane split, failing the whole render.
        let mut s = three_note_session();
        make_chord_pad(&mut s, &[48, 52, 55]); // track 1 = 3-note chord pad

        // Track 2 = a mono kick (single note).
        let mut kick = s.tracks[0].clone();
        kick.id = 2;
        kick.name = "kick".into();
        kick.instrument = "sine(@pitch) -> adsr(0.001, 0.05, 0.0, 0.05)".into();
        kick.clips[0].notes = vec![Note {
            pitch: 36,
            start_beats: 0.0,
            length_beats: 1.0,
            velocity: 1.0,
            muted: false,
            attributes: std::collections::BTreeMap::new(),
        expression: None,
        }];
        s.tracks.push(kick);

        s.buses = vec![
            Bus { id: 1, name: "pad_bus".into(), inputs: vec![1], effects: vec![], source: None, modified: false, },
            Bus { id: 2, name: "kick_bus".into(), inputs: vec![2], effects: vec![], source: None, modified: false, },
        ];
        s.ducks = vec![Duck {
            trigger: "kick_bus".into(), trigger_pad: None,
            target: "pad_bus".into(),
            amount_db: -6.0,
            attack_ms: Some(5.0),
            release_ms: Some(120.0),
            source: None,
            modified: false,
        }];

        let lace = s.to_lace().expect("emit duck over chord pad");
        // The pad bus takes the one pad track. The duck refers to the buses.
        assert!(lace.contains("inputs: [t_1]"), "the pad bus takes the pad:\n{lace}");
        assert!(lace.contains("bus kick_bus"), "kick bus missing:\n{lace}");
        assert!(lace.contains("duck"), "duck block missing:\n{lace}");
        // All identifiers resolve; the program renders without error.
        let parse = Parser::parse(&lace);
        assert!(parse.errors.is_empty(), "duck/bus idents dangle: {:?}\n{lace}", parse.errors);
        let cfg = RenderConfig { sample_rate: 44100.0, duration_seconds: 2.0, channels: 2, rng_seed: None, };
        let samples = render_to_samples(&lace, &cfg)
            .unwrap_or_else(|e| panic!("render duck over chord pad: {e}\n--- emitted ---\n{lace}"));
        assert!(samples.iter().any(|&x| x.abs() > 0.001), "duck program rendered silent:\n{lace}");
    }

    #[test]
    fn a_bus_over_a_chord_track_survives_import() {
        // The bus over a chord track reads back as written, with its input and
        // its effects.
        let mut s = three_note_session();
        make_chord_pad(&mut s, &[60, 64, 67]);
        s.buses = vec![Bus {
            id: 1,
            name: "pad_bus".into(),
            inputs: vec![1],
            effects: vec![EffectSpec { kind: "reverb".into(), params: vec![0.3, 0.5], ..Default::default() }],
            source: None,
            modified: false,
        }];
        let lace = s.to_lace().expect("emit");
        assert!(lace.contains("inputs: [t_1]"), "the bus takes the chord track:\n{lace}");

        let dir = std::env::temp_dir().join(format!("lovelace_poly_bus_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let lace_path = dir.join("session.lace");
        std::fs::write(&lace_path, &lace).unwrap();
        let imported = crate::lace_import::import_lace_file(&lace_path).expect("import poly-bus lace");

        // The bus survived, with its input and its reverb.
        let bus = imported
            .buses
            .iter()
            .find(|b| b.name == "pad_bus")
            .expect("pad_bus lost on import");
        let src = bus.source.as_deref().unwrap_or("");
        assert!(src.contains("inputs: [t_1]"), "import dropped the bus input: {src:?}");
        assert!(src.contains("reverb(0.3, 0.5)"), "import dropped bus FX: {src:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// emit → import → emit is byte for byte the same for a bus over a chord
    /// track.
    #[test]
    fn poly_bus_round_trips_idempotent() {
        let mut s = three_note_session();
        make_chord_pad(&mut s, &[60, 64, 67]);
        // Put the filter in the rack rather than inline in the instrument
        // string, which is the shape the DAW UI actually produces. (The fixture
        // default keeps its fx inline on purpose — a legitimate model shape,
        // covered by `pure_audio_track_*` and `synth_body_emits_instrument`.
        // Since PL-000039 import decomposes that inline tail into the rack, so a
        // fixture using it can only be a fixed point from emit2 onward.)
        s.tracks[0].instrument = "saw(@pitch)".into();
        s.tracks[0].effects =
            vec![EffectSpec { kind: "lpf".into(), params: vec![1000.0, 0.5], ..Default::default() }];
        s.buses = vec![Bus {
            id: 1,
            name: "pad_bus".into(),
            inputs: vec![1],
            effects: vec![EffectSpec { kind: "reverb".into(), params: vec![0.3, 0.5], ..Default::default() }],
            source: None,
            modified: false,
        }];
        let lace1 = s.to_lace().expect("emit1");

        let dir = std::env::temp_dir().join(format!("lovelace_poly_idem_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.lace");
        std::fs::write(&path, &lace1).unwrap();
        let imported = crate::lace_import::import_lace_file(&path).expect("import");
        let lace2 = imported.to_lace().expect("emit2");
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(lace1, lace2, "poly-bus round trip not idempotent:\n=== emit1 ===\n{lace1}\n=== emit2 ===\n{lace2}");
        // PL-000039: the filter comes back in the editable rack, not stranded in
        // the synth body where the UI could not reach it.
        let pad = imported.tracks.iter().find(|t| t.name == "t_1").expect("pad track");
        assert_eq!(
            pad.effects.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(),
            vec!["lpf"],
            "the synth body's filter must be lifted into the track rack",
        );
        assert_eq!(pad.instrument, "saw(@pitch)", "instrument keeps only the generator");
        // Exactly one merged pad track (lanes fused), not three.
        assert_eq!(
            imported.tracks.iter().filter(|t| t.name == "t_1").count(),
            1,
            "expected one merged poly track named t_1",
        );
        assert!(!imported.tracks.iter().any(|t| t.name.starts_with("t_1_")), "lanes not merged");
    }

    /// Sprint 584c: a full sidechain (kick bus → pad bus, chord pad) survives
    /// emit → import → emit idempotently, and every ident in the re-emit
    /// resolves (parses clean).
    #[test]
    fn duck_over_chord_round_trips_idempotent() {
        let mut s = three_note_session();
        make_chord_pad(&mut s, &[48, 52, 55]);
        let mut kick = s.tracks[0].clone();
        kick.id = 2;
        kick.name = "kick".into();
        kick.instrument = "sine(@pitch) -> adsr(0.001, 0.05, 0.0, 0.05)".into();
        kick.clips[0].notes = vec![Note {
            pitch: 36,
            start_beats: 0.0,
            length_beats: 1.0,
            velocity: 1.0,
            muted: false,
            attributes: std::collections::BTreeMap::new(),
        expression: None,
        }];
        s.tracks.push(kick);
        s.buses = vec![
            Bus { id: 1, name: "pad_bus".into(), inputs: vec![1], effects: vec![], source: None, modified: false, },
            Bus { id: 2, name: "kick_bus".into(), inputs: vec![2], effects: vec![], source: None, modified: false, },
        ];
        s.ducks = vec![Duck {
            trigger: "kick_bus".into(), trigger_pad: None,
            target: "pad_bus".into(),
            amount_db: -6.0,
            attack_ms: Some(5.0),
            release_ms: Some(120.0),
            source: None,
            modified: false,
        }];
        let lace1 = s.to_lace().expect("emit1");

        let dir = std::env::temp_dir().join(format!("lovelace_duck_idem_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let write_import = |name: &str, src: &str| {
            let p = dir.join(name);
            std::fs::write(&p, src).unwrap();
            crate::lace_import::import_lace_file(&p).expect("import")
        };
        // emit → import → emit. The first import canonicalises the mono kick onto
        // the reuse path (a hand-built session's mono track has no pattern id and
        // takes the lane path; once imported it gains one and takes reuse) — an
        // asymmetry that predates the voice-lane merge. So the *round-trip fixed
        // point* is emit2 onward: import → emit must be stable, which is exactly
        // what save → load → save needs. We assert lace2 == lace3.
        let imported = write_import("s1.lace", &lace1);
        let lace2 = imported.to_lace().expect("emit2");
        let imported2 = write_import("s2.lace", &lace2);
        let lace3 = imported2.to_lace().expect("emit3");
        let _ = std::fs::remove_dir_all(&dir);

        let parse = Parser::parse(&lace2);
        assert!(parse.errors.is_empty(), "re-emit idents dangle: {:?}\n{lace2}", parse.errors);
        assert_eq!(lace2, lace3, "duck round trip not idempotent:\n=== emit2 ===\n{lace2}\n=== emit3 ===\n{lace3}");
        // The pad bus still takes the pad, and the duck's bus refs resolve.
        assert!(lace3.contains("inputs: [t_1]"), "the pad bus lost its input:\n{lace3}");
        assert!(lace3.contains("duck"), "duck lost:\n{lace3}");
    }

    #[test]
    fn audio_clips_emit_as_deduped_sample_decls_and_at_placements() {
        // A pure-audio track with TWO clips of the SAME source at different bars
        // must emit ONE `sample` decl (deduped) + two `at beat(...)` placements,
        // and NOT emit a synth for the track. It must parse and render.
        let dir = std::env::temp_dir().join(format!("lovelace_emit_clip_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_test_wav(&dir.join("tone.wav"), 330.0, 0.2);

        let mut s = three_note_session();
        s.tracks[0].clips = vec![
            Clip { id: 10, start_bars: 0.0, length_bars: 1.0, audio: Some("file(\"tone.wav\")".into()), ..Default::default() },
            Clip { id: 11, start_bars: 1.0, length_bars: 1.0, audio: Some("file(\"tone.wav\")".into()), ..Default::default() },
        ];

        let lace = s.to_lace().expect("emit audio clips");
        assert_eq!(lace.matches("sample clip_0 =").count(), 1, "expected one deduped sample decl:\n{lace}");
        assert!(!lace.contains("clip_1"), "identical sources must share one decl:\n{lace}");
        assert!(lace.contains("sample clip_0 = file(\"tone.wav\")"), "missing sample decl:\n{lace}");
        // 1 bar = 4 beats, so the two clips land at beat 0 and beat 4.
        assert!(lace.contains("clip_0 at beat(0"), "missing placement at beat 0:\n{lace}");
        assert!(lace.contains("clip_0 at beat(4"), "missing placement at beat 4:\n{lace}");
        // The pure-audio track's instrument must NOT be emitted as a synth.
        assert!(!lace.contains("lpf(1000, 0.5)"), "pure-audio track must not emit its instrument:\n{lace}");

        let parse = Parser::parse(&lace);
        assert!(parse.errors.is_empty(), "emitted lace failed to parse: {:?}\n{lace}", parse.errors);

        let cfg = RenderConfig { sample_rate: 44100.0, duration_seconds: 2.0, channels: 2, rng_seed: None, };
        let samples = lovelace::render_to_samples_with_base(&lace, &dir, &cfg)
            .unwrap_or_else(|e| panic!("render audio clips: {e}\n{lace}"));
        let max_amp = samples.iter().fold(0.0_f32, |m, &x| m.max(x.abs()));
        assert!(max_amp > 0.001, "audio clips rendered silent\n{lace}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn segmented_emit_places_audio_clips_round_trips_and_is_idempotent() {
        // An audio clip after a tempo change is (a) placed at its song-absolute
        // musical beat, (b) routed through the owning track's strip, and (c)
        // round-trips: import → emit reconstructs the clip's position + strip
        // and re-emits idempotently.
        let dir = std::env::temp_dir().join(format!("lovelace_seg_clip_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_test_wav(&dir.join("tone.wav"), 330.0, 0.2);

        let mut s = three_note_session();
        // Pure-audio track: a single clip placed at bar 2, past a tempo change.
        s.tracks[0].instrument = "saw(@pitch)".into();
        s.tracks[0].volume = 0.5;
        s.tracks[0].clips = vec![Clip {
            canvas_y: None,
            id: 20,
            start_bars: 2.0,
            length_bars: 1.0,
            audio: Some("file(\"tone.wav\")".into()),
            ..Default::default()
        }];
        // A mid-song tempo change, 120 → 60 at bar 1.
        s.tempo_changes = vec![TempoChange { bar: 1.0, bpm: 60.0, time_signature: None, }];

        let lace = s.to_lace().expect("emit");
        assert!(lace.contains("\ntempo 60 at bar(1)\n"), "expected the tempo change as one line:\n{lace}");
        assert!(lace.contains("sample clip_0 = file(\"tone.wav\")"), "missing sample decl:\n{lace}");
        // Song-absolute musical beat: bar 2 * 4 beats/bar = beat 8.
        assert!(lace.contains("at beat(8"), "clip not placed at musical beat 8:\n{lace}");
        assert!(lace.contains("clip_0 |> volume(0.5)"), "clip strip missing:\n{lace}");

        let parse = Parser::parse(&lace);
        assert!(parse.errors.is_empty(), "segmented lace failed to parse: {:?}\n{lace}", parse.errors);

        let cfg = RenderConfig { sample_rate: 44100.0, duration_seconds: 8.0, channels: 2, rng_seed: None, };
        let samples = lovelace::render_to_samples_with_base(&lace, &dir, &cfg)
            .unwrap_or_else(|e| panic!("render segmented clip: {e}\n{lace}"));
        assert!(samples.iter().any(|&x| x.abs() > 0.001), "segmented clip rendered silent\n{lace}");

        // Round-trip import (via the public file entry point).
        let lace_path = dir.join("session.lace");
        std::fs::write(&lace_path, &lace).unwrap();
        let imported = crate::lace_import::import_lace_file(&lace_path).expect("import");
        let atrack = imported
            .tracks
            .iter()
            .find(|t| t.clips.iter().any(|c| c.audio.is_some()))
            .expect("audio track reconstructed");
        assert!((atrack.volume - 0.5).abs() < 1e-6, "clip strip volume lost: {}", atrack.volume);
        let clip = atrack.clips.iter().find(|c| c.audio.is_some()).unwrap();
        assert!((clip.start_bars - 2.0).abs() < 1e-6, "clip position lost: {}", clip.start_bars);
        assert!(
            imported.tempo_changes.iter().any(|c| (c.bar - 1.0).abs() < 1e-6 && (c.bpm - 60.0).abs() < 1e-6),
            "tempo change lost across round trip: {:?}",
            imported.tempo_changes
        );

        // Idempotent re-emit.
        let lace2 = imported.to_lace().expect("re-emit");
        assert!(lace2.contains("at beat(8"), "re-emit lost clip placement:\n{lace2}");
        assert!(lace2.contains("clip_0 |> volume(0.5)"), "re-emit lost strip:\n{lace2}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clip_after_tempo_change_starts_at_correct_sample_offset() {
        // Sprint 568: the runtime maps a one-shot's song-absolute beat through
        // the section tempo map. A clip at bar 2, with the tempo halved (120→60)
        // at bar 1, must ONSET at the wall-clock time the tempo map dictates —
        // not at the song base tempo applied to the whole timeline.
        let dir = std::env::temp_dir().join(format!("lovelace_seg_onset_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_test_wav(&dir.join("tone.wav"), 330.0, 0.2);

        let mut s = three_note_session();
        s.tracks[0].instrument = "saw(@pitch)".into();
        s.tracks[0].clips = vec![Clip {
            canvas_y: None,
            id: 21,
            start_bars: 2.0,
            length_bars: 1.0,
            audio: Some("file(\"tone.wav\")".into()),
            ..Default::default()
        }];
        s.tempo_changes = vec![TempoChange { bar: 1.0, bpm: 60.0, time_signature: None, }];

        let lace = s.to_lace().expect("segmented emit");
        let sr = 44100.0;
        let cfg = RenderConfig { sample_rate: sr, duration_seconds: 7.0, channels: 2, rng_seed: None, };
        let samples = lovelace::render_to_samples_with_base(&lace, &dir, &cfg)
            .unwrap_or_else(|e| panic!("render: {e}\n{lace}"));

        // Expected onset from the tempo map:
        //   bars 0..1 @120bpm: 1 bar * 4 beats * (60/120)s = 2.0 s
        //   bars 1..2 @ 60bpm: 1 bar * 4 beats * (60/60 )s = 4.0 s
        //   onset at bar 2               = 6.0 s
        // The buggy song-base-tempo path would place beat 8 @120bpm = 4.0 s.
        let expected_onset_s = 6.0_f64;
        let buggy_onset_s = 4.0_f64;

        let frames = samples.len() / 2;
        let onset_frame = (0..frames)
            .find(|&i| samples[i * 2].abs() > 0.02 || samples[i * 2 + 1].abs() > 0.02)
            .expect("clip never sounded");
        let onset_s = onset_frame as f64 / sr;

        assert!(
            (onset_s - expected_onset_s).abs() < 0.05,
            "clip onset {onset_s:.3}s, expected {expected_onset_s:.3}s from the tempo map \
             (the pre-568 song-base-tempo bug would place it at {buggy_onset_s:.3}s)\n{lace}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn audio_track_fx_rack_serialises_onto_clips_and_changes_the_sound() {
        // Sprint 566: a pure-audio track's FX rack must serialise as `|> fx(..)`
        // inserts on its clip placement — BEFORE the `|> volume/pan` fader
        // (matching the engine's insert→fader one-shot flow) — and must audibly
        // change the rendered clip. Here a bright 4 kHz clip through a 400 Hz LPF
        // insert renders far quieter than the dry clip.
        let dir = std::env::temp_dir().join(format!("lovelace_emit_clipfx_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_test_wav(&dir.join("bright.wav"), 4000.0, 0.4);

        let mut s = three_note_session();
        s.tracks[0].clips = vec![Clip {
            canvas_y: None,
            id: 30,
            start_bars: 0.0,
            length_bars: 1.0,
            audio: Some("file(\"bright.wav\")".into()),
            ..Default::default()
        }];
        s.tracks[0].volume = 0.8;
        s.tracks[0].pan = -0.3;
        s.tracks[0].effects = vec![
            EffectSpec { kind: "lpf".into(), params: vec![400.0, 0.4], ..Default::default() },
            EffectSpec { kind: "reverb".into(), params: vec![0.6, 0.5, 0.3], ..Default::default() },
        ];

        let lace = s.to_lace().expect("emit clip fx");
        // Inserts precede the fader on the placement line.
        let line = lace.lines().find(|l| l.contains("|> lpf")).expect("clip fx line");
        let (ilpf, irev, ivol, ipan) = (
            line.find("|> lpf").unwrap(),
            line.find("|> reverb").unwrap(),
            line.find("|> volume").unwrap(),
            line.find("|> pan").unwrap(),
        );
        assert!(ilpf < irev && irev < ivol && ivol < ipan, "insert→fader order wrong:\n{line}");
        // A pure-audio track must not emit its instrument as a synth.
        assert!(!lace.contains("lpf(1000, 0.5)"), "pure-audio track must not emit its instrument:\n{lace}");

        let parse = Parser::parse(&lace);
        assert!(parse.errors.is_empty(), "emitted lace failed to parse: {:?}\n{lace}", parse.errors);

        // Dry reference: same clip, empty rack (volume/pan kept).
        let mut dry = s.clone();
        dry.tracks[0].effects.clear();
        let dry_lace = dry.to_lace().expect("emit dry");

        let cfg = RenderConfig { sample_rate: 44100.0, duration_seconds: 1.0, channels: 2, rng_seed: None, };
        let wet = lovelace::render_to_samples_with_base(&lace, &dir, &cfg)
            .unwrap_or_else(|e| panic!("render wet: {e}\n{lace}"));
        let dry_s = lovelace::render_to_samples_with_base(&dry_lace, &dir, &cfg)
            .unwrap_or_else(|e| panic!("render dry: {e}\n{dry_lace}"));
        let peak = |v: &[f32]| v.iter().fold(0.0_f32, |m, &x| m.max(x.abs()));
        let (wet_p, dry_p) = (peak(&wet), peak(&dry_s));
        assert!(dry_p > 0.001, "dry clip rendered silent");
        // The 400 Hz LPF must crush a 4 kHz clip well below the dry peak.
        assert!(wet_p < dry_p * 0.5, "FX rack didn't reach the clip: wet {wet_p} vs dry {dry_p}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn audio_clip_coexists_with_a_note_track() {
        // A note track AND a pure-audio track in one session: the note track
        // emits its synth+pattern, the audio track emits a sample decl +
        // placement, the section body `+`-joins the note track then carries the
        // placement on its own line. Parses and renders to non-silent audio.
        let dir = std::env::temp_dir().join(format!("lovelace_emit_mixed_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_test_wav(&dir.join("tone.wav"), 330.0, 0.2);

        let mut s = three_note_session(); // track 1 = note track ("lead")
        let mut audio_track = s.tracks[0].clone();
        audio_track.id = 2;
        audio_track.name = "vox".into();
        audio_track.instrument = String::new();
        audio_track.clips = vec![Clip {
            canvas_y: None,
            id: 20,
            start_bars: 0.0,
            length_bars: 1.0,
            audio: Some("file(\"tone.wav\")".into()),
            ..Default::default()
        }];
        s.tracks.push(audio_track);

        let lace = s.to_lace().expect("emit mixed");
        assert!(lace.contains("sample clip_0 = file(\"tone.wav\")"), "missing audio clip decl:\n{lace}");
        assert!(lace.contains("clip_0 at beat(0"), "missing placement:\n{lace}");
        // The note track still emits its pattern-driven content.
        assert!(lace.contains("lpf(1000, 0.5)"), "note track instrument should still emit:\n{lace}");

        let parse = Parser::parse(&lace);
        assert!(parse.errors.is_empty(), "mixed lace failed to parse: {:?}\n{lace}", parse.errors);

        let cfg = RenderConfig { sample_rate: 44100.0, duration_seconds: 2.0, channels: 2, rng_seed: None, };
        let samples = lovelace::render_to_samples_with_base(&lace, &dir, &cfg)
            .unwrap_or_else(|e| panic!("render mixed: {e}\n{lace}"));
        let max_amp = samples.iter().fold(0.0_f32, |m, &x| m.max(x.abs()));
        assert!(max_amp > 0.001, "mixed program rendered silent\n{lace}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn audio_clip_gesture_outcome_renders_at_its_position() {
        // The end-to-end backend outcome of the DAW "Add audio clip…" gesture:
        // it builds exactly this Session — a pure-audio track holding one clip
        // whose `audio` is `file("<abs path>")` (escaped as the UI escapes it),
        // placed at a bar. Here we assert that Session emits and RENDERS to
        // real audio at the clip's position (silent before, sounding from it).
        // The only parts not exercised are the OS file dialog and the on-screen
        // waveform draw — both verified separately (read_audio_peaks test + live
        // menu check).
        let dir = std::env::temp_dir().join(format!("lovelace_gesture_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("take.wav");
        write_test_wav(&wav, 330.0, 0.3);

        // Mirror handleAddAudioClip: absolute path, escaped, wrapped in file().
        let path = wav.to_string_lossy().to_string();
        let escaped = path.replace('\\', "\\\\").replace('"', "\\\"");
        let audio = format!("file(\"{escaped}\")");

        let mut s = three_note_session();
        // Place the clip at bar 0.5 → beat 2 → t=1.0s at 120 BPM.
        s.tracks[0].clips = vec![Clip {
            canvas_y: None,
            id: 30,
            start_bars: 0.5,
            length_bars: 1.0,
            audio: Some(audio),
            ..Default::default()
        }];

        let lace = s.to_lace().expect("emit gesture session");
        let cfg = RenderConfig { sample_rate: 44100.0, duration_seconds: 2.0, channels: 2, rng_seed: None, };
        let samples = render_to_samples(&lace, &cfg)
            .unwrap_or_else(|e| panic!("render gesture session: {e}\n{lace}"));

        let sr = 44100.0_f64;
        let rms = |from_s: f64, to_s: f64| -> f32 {
            let from = (from_s * sr) as usize * 2;
            let to = ((to_s * sr) as usize * 2).min(samples.len());
            if from >= to { return 0.0; }
            let win = &samples[from..to];
            (win.iter().map(|&x| x * x).sum::<f32>() / win.len() as f32).sqrt()
        };
        // Silent before the clip (t<1.0s), audible right after it starts.
        assert!(rms(0.1, 0.9) < 1e-3, "should be silent before the clip, got {}", rms(0.1, 0.9));
        assert!(rms(1.0, 1.28) > 0.01, "clip should sound from its position, got {}", rms(1.0, 1.28));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tier31_modified_bus_emits_from_model_not_verbatim() {
        // Tier 3.1: a bus that came from import (has a verbatim `source`) but was
        // flagged `modified` must emit from the MODEL fields, not the stale
        // source — the editable surface is real, not cosmetic.
        let mut s = three_note_session();
        s.buses = vec![Bus {
            id: 1,
            name: "lead_bus".into(),
            inputs: vec![1],
            effects: vec![EffectSpec {
                kind: "delay".into(),
                params: vec![0.25, 0.4],
                ..Default::default()
            }],
            // Stale source the emitter must IGNORE because `modified` is set.
            source: Some("bus lead_bus { inputs: [] -> lpf(800, 0.7) }".into()),
            modified: true,
        }];
        // A preserved Bus region marks the position (importer always adds one).
        s.preserved.regions = vec![PreservedRegion {
            kind: PreservedKind::Bus,
            source: "bus lead_bus { inputs: [] -> lpf(800, 0.7) }".into(),
            label: Some("lead_bus".into()),
        }];

        let lace = s.to_lace().expect("emit modified bus");
        assert!(lace.contains("-> delay(0.25, 0.4)"), "modified bus should emit model fx:\n{lace}");
        assert!(!lace.contains("lpf(800, 0.7)"), "modified bus must NOT emit stale source:\n{lace}");
        assert!(lace.contains("inputs: [t_1]"), "modified bus should re-resolve inputs to t_id:\n{lace}");
        let parse = Parser::parse(&lace);
        assert!(parse.errors.is_empty(), "modified-bus lace failed to parse: {:?}", parse.errors);
    }

    #[test]
    fn tier32_synthesized_send_emits_parses_and_renders() {
        // Tier 3.2: a MODEL-authored send (source: None ⇒ always synthesized)
        // emits `send(t_<id>, bus)` — the future-edit path. With its target bus
        // declared (also model-synthesized), the whole program parses + renders.
        let mut s = three_note_session();
        // A bus to receive the send (synthesized; sums the one track + reverb so
        // the send has somewhere audible to go).
        s.buses = vec![Bus {
            id: 1,
            name: "lead_bus".into(),
            inputs: vec![1],
            effects: vec![EffectSpec {
                kind: "reverb".into(),
                params: vec![0.3, 0.5],
                ..Default::default()
            }],
            source: None,
            modified: false,
        }];
        s.master_mix = vec![MasterMixEntry { bus: "lead_bus".into(), gain_db: 0.0, }];
        // The model send: track 1 → lead_bus, no verbatim source.
        s.tracks[0].sends = vec![Send {
            bus: "lead_bus".into(),
            gain_db: None,
            source: None,
            modified: false,
        }];

        let lace = s.to_lace().expect("emit synthesized send");
        // Synthesized form references the emitted track ident `t_1`, not the
        // human name — so the send resolves at render time.
        assert!(lace.contains("send(t_1, lead_bus)"), "missing synthesized send:\n{lace}");

        let parse = Parser::parse(&lace);
        assert!(parse.errors.is_empty(), "synthesized-send lace failed to parse: {:?}\n{lace}", parse.errors);

        let cfg = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 2.0,
            channels: 2,
            rng_seed: None,
        };
        let samples = render_to_samples(&lace, &cfg)
            .unwrap_or_else(|e| panic!("render synthesized send: {e}\n--- emitted ---\n{lace}"));
        let max_amp = samples.iter().fold(0.0_f32, |m, &s| m.max(s.abs()));
        assert!(max_amp > 0.001, "synthesized-send program rendered silent (max {max_amp})");
    }

    #[test]
    fn tier33_synthesized_duck_emits_parses_and_renders() {
        // Tier 3.3: a MODEL-authored duck (source: None ⇒ always synthesized)
        // emits a `duck { trigger: … target: … amount: …db attack: …ms release:
        // …ms }` block — the future-edit path. With its trigger/target buses
        // declared, the program parses + renders.
        let mut s = three_note_session();
        // Two buses for the duck to reference (trigger + target).
        s.buses = vec![
            Bus {
                id: 1,
                name: "drum_bus".into(),
                inputs: vec![1],
                effects: vec![],
                source: None,
                modified: false,
            },
            Bus {
                id: 2,
                name: "music_bus".into(),
                inputs: vec![1],
                effects: vec![],
                source: None,
                modified: false,
            },
        ];
        s.master_mix = vec![
            MasterMixEntry { bus: "drum_bus".into(), gain_db: 0.0, },
            MasterMixEntry { bus: "music_bus".into(), gain_db: 0.0, },
        ];
        s.ducks = vec![Duck {
            trigger: "drum_bus".into(), trigger_pad: None,
            target: "music_bus".into(),
            amount_db: -4.0,
            attack_ms: Some(6.0),
            release_ms: Some(120.0),
            source: None,
            modified: false,
        }];

        let lace = s.to_lace().expect("emit synthesized duck");
        assert!(lace.contains("duck {"), "missing duck block:\n{lace}");
        assert!(lace.contains("trigger: drum_bus"), "missing trigger:\n{lace}");
        assert!(lace.contains("target: music_bus"), "missing target:\n{lace}");
        assert!(lace.contains("amount: -4.0db"), "missing amount:\n{lace}");
        assert!(lace.contains("attack: 6.0ms"), "missing attack:\n{lace}");
        assert!(lace.contains("release: 120.0ms"), "missing release:\n{lace}");

        let parse = Parser::parse(&lace);
        assert!(parse.errors.is_empty(), "synthesized-duck lace failed to parse: {:?}\n{lace}", parse.errors);

        let cfg = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 2.0,
            channels: 2,
            rng_seed: None,
        };
        let samples = render_to_samples(&lace, &cfg)
            .unwrap_or_else(|e| panic!("render synthesized duck: {e}\n--- emitted ---\n{lace}"));
        let max_amp = samples.iter().fold(0.0_f32, |m, &s| m.max(s.abs()));
        assert!(max_amp > 0.001, "synthesized-duck program rendered silent (max {max_amp})");
    }

    #[test]
    fn tier33_modified_duck_emits_from_model_not_verbatim() {
        // Tier 3.3: a duck imported with a verbatim `source` but flagged
        // `modified` must emit from the MODEL fields, not the stale source.
        let mut s = three_note_session();
        s.buses = vec![
            Bus { id: 1, name: "drum_bus".into(), inputs: vec![1], effects: vec![], source: None, modified: false, },
            Bus { id: 2, name: "low_bus".into(), inputs: vec![1], effects: vec![], source: None, modified: false, },
        ];
        s.master_mix = vec![
            MasterMixEntry { bus: "drum_bus".into(), gain_db: 0.0, },
            MasterMixEntry { bus: "low_bus".into(), gain_db: 0.0, },
        ];
        let stale = "duck {\n  trigger: drum_bus\n  target: low_bus\n  amount: -1db\n}";
        s.ducks = vec![Duck {
            trigger: "drum_bus".into(), trigger_pad: None,
            target: "low_bus".into(),
            amount_db: -7.0, // edited away from the stale -1db
            attack_ms: Some(5.0),
            release_ms: None,
            source: Some(stale.into()),
            modified: true,
        }];
        s.preserved.regions = vec![PreservedRegion {
            kind: PreservedKind::Duck,
            source: stale.into(),
            label: None,
        }];

        let lace = s.to_lace().expect("emit modified duck");
        assert!(lace.contains("amount: -7.0db"), "modified duck should emit model amount:\n{lace}");
        assert!(lace.contains("attack: 5.0ms"), "modified duck should emit model attack:\n{lace}");
        assert!(!lace.contains("amount: -1db"), "modified duck must NOT emit stale source:\n{lace}");
        // release omitted (None) — no release line.
        assert!(!lace.contains("release:"), "modified duck with no release emits no release line:\n{lace}");
        let parse = Parser::parse(&lace);
        assert!(parse.errors.is_empty(), "modified-duck lace failed to parse: {:?}", parse.errors);
    }

    #[test]
    fn midi_to_pitch_round_numbers() {
        assert_eq!(midi_to_pitch(60), "C4");
        assert_eq!(midi_to_pitch(69), "A4");
        assert_eq!(midi_to_pitch(61), "C#4");
        assert_eq!(midi_to_pitch(72), "C5");
    }

    #[test]
    fn plugin_import_emits_and_renders() {
        // A track that adopts a plugin instrument: the session records the
        // import, the emitter writes the `from … import …` line, and the whole
        // program renders to real audio against the bundled plugins directory.
        let mut s = three_note_session();
        s.imports = vec![LaceImport {
            path: "bass".into(),
            names: vec!["round_bass".into()],
        }];
        s.tracks[0].instrument = "round_bass(cutoff: 1500)".into();

        let lace = s.to_lace().expect("emit");
        assert!(
            lace.contains("from \"bass\" import { round_bass }"),
            "emitted program should import the plugin package:\n{lace}"
        );

        let cfg = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 2.0,
            channels: 2,
            rng_seed: None,
        };
        let samples =
            lovelace::render_to_samples_with_base(&lace, crate::plugins::plugins_dir(), &cfg)
                .expect("render with plugin import should succeed");
        let peak = samples.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
        assert!(peak > 0.0, "plugin instrument should produce audio, got silence");
    }

    #[test]
    fn no_imports_emits_no_import_line() {
        let lace = three_note_session().to_lace().expect("emit");
        assert!(!lace.contains("import"), "clean session must not emit imports:\n{lace}");
    }

    /// Read a Lovelace duration literal back to beats the same way the runtime
    /// (`duration_value_to_beats`) and the DAW importer do under MUSICAL
    /// notation (Tier 2.3): a bare integer `N` is a 1/N note ⇒ `4/N` beats; a
    /// ratio `a/b` is `(a/b)·4` beats. This is the inverse of [`beats_to_dur`],
    /// used to assert the emitter round-trips.
    /// Read an emitted duration token back to beats **through the real
    /// importer**.
    ///
    /// This used to be a private re-implementation of the `4/N` / `(a/b)·4`
    /// math, which quietly made every "round trip is exact" test below
    /// self-referential: they proved the emitter agreed with this helper, not
    /// with `lace_import`. The importer could drift arbitrarily and the whole
    /// invariant would stay green. Now the token is turned into the same `Expr`
    /// the lexer would produce and handed to
    /// [`crate::lace_import::duration_expr_to_beats`] — the one owner of the
    /// conversion — so the invariant means what it claims.
    fn parse_dur_to_beats(s: &str) -> f64 {
        let expr = match s.split_once('/') {
            Some((n, d)) => lovelace::ast::Expr::Ratio {
                num: n.parse().expect("emitted ratio numerator is an integer"),
                denom: d.parse().expect("emitted ratio denominator is an integer"),
            },
            None => { lovelace::ast::Expr::Integer(
                s.parse().expect("emitted note value is an integer")
            )
            }
        };
        crate::lace_import::duration_expr_to_beats(&expr)
            .unwrap_or_else(|| panic!("importer could not read emitted duration {s:?}"))
    }

    #[test]
    fn beats_to_dur_clean_fractions() {
        // MUSICAL notation (Tier 2.3): a bare integer `:N` is a 1/N note, i.e.
        // 4/N beats. So a 1-beat note (a quarter note) emits `:4`, NOT `:1`.
        // These assertions are updated DELIBERATELY from the old "integer = N
        // beats" convention to the new musical truth — they pin correct
        // behaviour, not a weakened one. The round-trip invariant below proves
        // they are self-consistent with the importer.
        assert_eq!(beats_to_dur(1.0).unwrap(), "4"); // 1 beat = quarter note `:4`
        assert_eq!(beats_to_dur(2.0).unwrap(), "2"); // 2 beats = half note `:2`
        assert_eq!(beats_to_dur(4.0).unwrap(), "1"); // 4 beats = whole note `:1`
        assert_eq!(beats_to_dur(0.5).unwrap(), "8"); // 0.5 beat = eighth note `:8`
        assert_eq!(beats_to_dur(0.25).unwrap(), "16"); // sixteenth note `:16`
        // 8 beats has note value 4/8 = 0.5 (not an integer `:N`) → ratio `2/1`.
        assert_eq!(beats_to_dur(8.0).unwrap(), "2/1"); // (2/1)·4 = 8 beats
        // Dotted / non-power-of-two durations use the ratio form (`a/b`·4 beats).
        assert_eq!(beats_to_dur(1.5).unwrap(), "3/8"); // 3/8·4 = 1.5 beats (dotted quarter)
        assert_eq!(beats_to_dur(3.0).unwrap(), "3/4"); // 3/4·4 = 3 beats (dotted half)
        // Triplets and finer divisions: 1/3 beat is a 1/12 note (note value
        // 4/(1/3) = 12), an exact integer, so the emitter prefers the integer
        // note form `:12` — the canonical musical spelling — over the ratio
        // `1/12`. Both round-trip (4/12 = 1/3 beat); the integer is preferred.
        assert_eq!(beats_to_dur(1.0 / 3.0).unwrap(), "12"); // 1/8-note triplet = a 1/12 note
        assert_eq!(beats_to_dur(2.0 / 3.0).unwrap(), "6"); // two of them = a 1/6 note
        assert_eq!(beats_to_dur(1.0 / 6.0).unwrap(), "24"); // 1/16-note triplet = a 1/24 note

        // The load-bearing invariant: every emitted duration reads back to the
        // exact beat count it was generated from.
        for &b in &[0.25, 0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 1.0 / 3.0, 2.0 / 3.0,] {
            let emitted = beats_to_dur(b).unwrap();
            let round_tripped = parse_dur_to_beats(&emitted);
            assert!(
                (round_tripped - b).abs() < 1e-6,
                "{b} beats emitted as {emitted:?} reads back as {round_tripped} beats",
            );
        }
    }

    // ---- Sprint 584a: emit never fails on legal (off-grid) note durations ----

    #[test]
    fn quantized_matches_strict_for_representable_durations() {
        // Every value the strict emitter accepts must emit BYTE-IDENTICALLY
        // through the quantizing wrapper (regression guard on the fast path).
        for &b in &[
            0.25, 0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 1.0 / 3.0, 2.0 / 3.0, 1.0 / 6.0,
            1.0 / 12.0, 3.0 / 4.0, 4.0 / 256.0,
        ] {
            assert_eq!(
                beats_to_dur(b).unwrap(),
                beats_to_dur_quantized(b),
                "quantized emit diverged from strict for {b} beats",
            );
        }
    }

    #[test]
    fn note_tremolo_modulates_amplitude_without_bending_pitch() {
        let mut session = three_note_session();
        session.tracks[0].instrument = "sine(@pitch)".into();
        session.tracks[0].clips = vec![Clip { id: 1, length_bars: 1.0,
            notes: vec![Note { pitch: 69, length_beats: 4.0, velocity: 0.8,
                ..Default::default() }], ..Default::default() }];
        let config = RenderConfig { sample_rate: 16000.0, duration_seconds: 1.0,
            channels: 2, rng_seed: Some(42) };
        let dry = lovelace::render_to_samples_capped(&session.to_lace().unwrap(), &config).unwrap();
        session.tracks[0].clips[0].notes[0].expression = Some(NoteExpression {
            tremolo: Some(PeriodicNoteExpression { rate: NoteExpressionRate::Hz(5.0),
                depth: NoteExpressionRange { from: 0.8, to: 0.8,
                    curve: NoteExpressionCurve::Linear, points: Vec::new() } }),
            ..Default::default()
        });
        let source = session.to_lace().unwrap();
        let wet = lovelace::render_to_samples_capped(&source, &config).unwrap();
        let crossings = |samples: &[f32]| samples.iter().step_by(2).copied().collect::<Vec<_>>()
            .windows(2).enumerate().filter_map(|(index, pair)| {
                (pair[0] <= 0.0 && pair[1] > 0.0).then_some(index)
            }).collect::<Vec<_>>();
        assert_eq!(crossings(&dry), crossings(&wet), "tremolo changed oscillator pitch: {source}");
        let ratios = dry.iter().zip(&wet).filter_map(|(dry, wet)|
            (dry.abs() > 0.02).then_some((wet / dry).abs())).collect::<Vec<_>>();
        assert!(ratios.iter().copied().fold(f32::INFINITY, f32::min) < 0.25,
            "tremolo did not lower amplitude near its trough");
        assert!(ratios.iter().copied().fold(0.0, f32::max) > 0.95,
            "tremolo did not restore amplitude near its peak");
    }

    #[test]
    fn typed_note_expression_emits_as_grouped_note_local_dsl_pipes() {
        let expression = NoteExpression {
            bend: Some(NoteExpressionRange {
                from: 0.0,
                to: 7.0,
                curve: NoteExpressionCurve::EaseIn,
                points: Vec::new(),
            }),
            vibrato: Some(PeriodicNoteExpression {
                rate: NoteExpressionRate::Beats(0.5),
                depth: NoteExpressionRange {
                    from: 0.0,
                    to: 30.0,
                    curve: NoteExpressionCurve::EaseIn,
                    points: Vec::new(),
                },
            }),
            tremolo: Some(PeriodicNoteExpression {
                rate: NoteExpressionRate::Hz(5.0),
                depth: NoteExpressionRange {
                    from: 0.0,
                    to: 0.65,
                    curve: NoteExpressionCurve::Linear,
                    points: Vec::new(),
                },
            }),
        };
        let emitted = note_or_chord_token(
            &[79],
            "1",
            DEFAULT_VELOCITY,
            &Default::default(),
            Some(&expression),
        );
        assert_eq!(
            emitted,
            "(G5:1 |> bend(semitones: 0..7, curve: \"ease_in\") |> vibrato(rate: 0.5beats, cents: 0..30, curve: \"ease_in\") |> tremolo(rate: 5hz, depth: 0..0.65, curve: \"linear\"))"
        );
    }

    #[test]
    fn quantized_off_grid_duration_emits_nearest() {
        // 0.45 beats lands off the visible grid. Since sprint 563 `beats_to_dur`
        // itself heals off-lattice positives (rather than rejecting them), so the
        // wrapper delegates — but the contract callers rely on is unchanged: an
        // off-grid length emits the nearest representable duration, never fails.
        let s = beats_to_dur_quantized(0.45);
        let got = parse_dur_to_beats(&s);
        // The round trip must land within one quantization step (1/128 beat).
        assert!(
            (got - 0.45).abs() <= 1.0 / 128.0 + 1e-9,
            "0.45 beats emitted as {s:?} → {got} beats, too far",
        );
    }

    #[test]
    fn quantized_never_fails_on_extreme_or_degenerate_values() {
        // Degenerate lengths clamp to the smallest representable duration: a
        // 1/1024 note, the finest point on the lattice `beats_to_dur` heals to.
        let min = beats_to_dur(4.0 / 1024.0).unwrap();
        assert_eq!(beats_to_dur_quantized(0.0), min);
        assert_eq!(beats_to_dur_quantized(-3.0), min);
        assert_eq!(beats_to_dur_quantized(f64::NAN), min);
        assert_eq!(beats_to_dur_quantized(f64::INFINITY), min);

        // Absurd magnitudes are corrupt data, not jitter. This used to be three
        // `let _ = ...` lines asserting nothing, which is exactly where a bug
        // hid: `as u32` SATURATES, so 1e18 beats emitted as `4294967295/2` —
        // a well-formed ratio wrong by nine orders of magnitude. Assert the
        // value, not merely the absence of a panic.
        assert_eq!(beats_to_dur_quantized(1e18), min, "absurd duration must not emit a plausible ratio");
        assert!(beats_to_dur(1e18).is_err(), "1e18 beats is beyond the lattice");

        // Large-but-real durations still emit exactly: 1e6 beats = 250000 whole
        // notes, well inside u32.
        assert_eq!(beats_to_dur_quantized(1e6), "250000/1");
        assert_eq!(parse_dur_to_beats("250000/1"), 1e6);

        // Tiny-but-positive heals up to one lattice step rather than vanishing.
        // Compared as a *duration*, not a string: the integer-note and ratio
        // forms are both legal spellings of the same length, and the healing
        // tail reaches for `1/1024` where the fast path spells it `1024`.
        assert_eq!(
            parse_dur_to_beats(&beats_to_dur_quantized(1e-9)),
            parse_dur_to_beats(&min),
        );
    }

    #[test]
    fn quantized_round_trip_within_one_step() {
        // Sweep arbitrary off-grid durations; each must round-trip to within one
        // quantization step of the original.
        let mut b = 0.07_f64;
        while b < 12.0 {
            let s = beats_to_dur_quantized(b);
            let got = parse_dur_to_beats(&s);
            assert!(
                (got - b).abs() <= 1.0 / 128.0 + 1e-9,
                "{b} beats emitted as {s:?} → {got} beats, beyond one step",
            );
            b += 0.13;
        }
    }

    #[test]
    fn off_grid_note_and_start_emit_without_error() {
        // A note at an off-grid START and with an off-grid LENGTH used to fail
        // the whole emit (rest gap + note both go through beats_to_dur). Now the
        // session must emit successfully.
        let mut session = three_note_session();
        session.tracks[0].clips[0].notes = vec![Note {
            pitch: 60,
            start_beats: 0.45,   // off-grid onset → off-grid leading rest
            length_beats: 0.45,  // off-grid duration
            velocity: 0.8,
            muted: false,
            attributes: std::collections::BTreeMap::new(),
        expression: None,
        }];
        let lace = session.to_lace().expect("off-grid note must emit, not fail");
        // The program must actually render through the real runtime.
        let cfg = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 1.0,
            channels: 2,
            rng_seed: None,
        };
        let samples = render_to_samples(&lace, &cfg)
            .unwrap_or_else(|e| panic!("off-grid render: {e}\n--- emitted ---\n{lace}"));
        assert!(!samples.is_empty(), "off-grid session should render audio");
    }

    /// The piano roll's ⌥-free lattice is 16× the visible grid — up to 256
    /// positions per beat (1024 per whole note), triplet grids included.
    /// Every such position must emit exactly.
    #[test]
    fn fine_lattice_durations_emit_exactly() {
        // subdivisions-per-beat × 16 for each GRID_OPTIONS value, as per-whole
        // denominators: 4×{16, 24, 32, 48, 64, 96, 128, 256}.
        for per_beat in [16u32, 24, 32, 48, 64, 96, 128, 256] {
            for step in [1u32, 3, 5, 7, 11] {
                let b = step as f64 / per_beat as f64;
                let emitted = beats_to_dur(b)
                    .unwrap_or_else(|e| panic!("{step}/{per_beat} beats failed: {e}"));
                let round_tripped = parse_dur_to_beats(&emitted);
                assert!(
                    (round_tripped - b).abs() < 1e-9,
                    "{b} beats emitted as {emitted:?} reads back as {round_tripped}",
                );
            }
        }
    }

    /// Off-lattice floats heal to the nearest 1/1024-whole point instead of
    /// erroring — a free-dragged note must never brick save/play. This is the
    /// user-reported `0.133790…` case.
    #[test]
    fn off_lattice_durations_heal_instead_of_erroring() {
        let raw = 0.13379010989_f64;
        let emitted = beats_to_dur(raw).expect("off-lattice value must emit");
        let healed = parse_dur_to_beats(&emitted);
        // Within half a lattice step (1/2048 whole = 1/512 beat) of the input.
        assert!(
            (healed - raw).abs() <= 4.0 / 2048.0 + 1e-9,
            "{raw} healed to {healed} via {emitted:?} — too far",
        );
        // Tiny-but-positive clamps up to one lattice step rather than erroring
        // or emitting zero.
        let tiny = beats_to_dur(1e-7).expect("tiny duration emits");
        assert!((parse_dur_to_beats(&tiny) - 4.0 / 1024.0).abs() < 1e-9, "got {tiny:?}");
        // Non-positive is still a hard error — that's corrupt data, not jitter.
        assert!(beats_to_dur(0.0).is_err());
        assert!(beats_to_dur(-1.0).is_err());
    }

    #[test]
    fn triplet_durations_emit_parse_and_render() {
        // A clip whose notes land on (and span) eighth-note-triplet positions.
        let mut session = three_note_session();
        let third = 1.0 / 3.0;
        session.tracks[0].clips[0].notes = vec![
            Note { pitch: 60, start_beats: 0.0, length_beats: third, velocity: 0.8, muted: false, attributes: std::collections::BTreeMap::new(), expression: None, },
            Note { pitch: 64, start_beats: third, length_beats: third, velocity: 0.8, muted: false, attributes: std::collections::BTreeMap::new(), expression: None, },
            Note { pitch: 67, start_beats: 2.0 * third, length_beats: third, velocity: 0.8, muted: false, attributes: std::collections::BTreeMap::new(), expression: None, },
        ];
        let lace = session.to_lace().expect("emit");
        // A 1/3-beat note is a 1/12 note → emitted as the integer note `:12`
        // (musical notation, Tier 2.3). Match on `:12` to confirm the triplet
        // duration appears (the colon disambiguates it from any stray "12").
        assert!(lace.contains(":12"), "expected a triplet duration (:12) in the lace:\n{lace}");
        let parsed = Parser::parse(&lace);
        assert!(parsed.errors.is_empty(), "triplet durations should parse: {:#?}", parsed.errors);
        let cfg = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 1.0,
            channels: 2,
            rng_seed: None,
        };
        let out = render_to_samples(&lace, &cfg).unwrap();
        assert!(out.iter().any(|s| s.abs() > 0.01), "triplet render silent");
    }

    #[test]
    fn emits_parseable_lace() {
        let session = three_note_session();
        let lace = session.to_lace().expect("emit must succeed");
        eprintln!("---emitted---\n{}", lace);
        let result = Parser::parse(&lace);
        assert!(
            result.errors.is_empty(),
            "parse errors: {:#?}\nsource:\n{}",
            result.errors,
            lace
        );
        assert!(result.ast.is_some());
    }

    /// `drum_view` is a cosmetic-only flag — it shapes the piano-roll editor's
    /// initial state but has nothing to say to the emitter. Setting it must
    /// not change a byte of the emitted `.lace`. This pins the contract so a
    /// future refactor can't accidentally couple the editor's view to the
    /// program's audible output.
    #[test]
    fn drum_view_does_not_affect_emit() {
        let mut session = three_note_session();
        let plain = session.to_lace().expect("emit must succeed");
        session.tracks[0].drum_view = true;
        let with_drum = session.to_lace().expect("emit must succeed");
        assert_eq!(plain, with_drum, "drum_view leaked into emitted .lace");
    }

    fn phrase_session() -> Session {
        let mut session = three_note_session();
        let track = &mut session.tracks[0];
        let mut second = track.clips[0].clone();
        second.id = 99;
        second.start_bars = 1.0;
        second.pattern_id = Some(2);
        track.clips[0].pattern_id = Some(1);
        track.clips.push(second);
        session.patterns = vec![
            Pattern {
                id: 1,
                name: Some("Phrase one".into()),
                instrument_id: Some(10),
                canvas_position: Some(CanvasPosition { x: 80.0, y: 120.0 }),
                notes: track.clips[0].notes.clone(),
                length_beats: 4.0,
                ..Default::default()
            },
            Pattern {
                id: 2,
                instrument_id: Some(11),
                notes: track.clips[0].notes.clone(),
                length_beats: 4.0,
                ..Default::default()
            },
        ];
        session.instruments = vec![
            InstrumentDefinition {
                id: 10,
                name: "Sine".into(),
                expression: "sine(@pitch)".into(),
                kind: InstrumentKind::Melodic,
                library: false,
            },
            InstrumentDefinition {
                id: 11,
                name: "Saw".into(),
                expression: "saw(@pitch)".into(),
                kind: InstrumentKind::Melodic,
                library: false,
            },
        ];
        session
    }

    #[test]
    fn phrase_shared_instruments_render_and_edits_propagate() {
        let mut session = phrase_session();
        let lace = session.to_lace().unwrap();
        assert!(lace.contains("sine(@pitch)"));
        assert!(lace.contains("saw(@pitch)"));
        let config = RenderConfig {
            sample_rate: 8000.0,
            duration_seconds: 4.0,
            channels: 2,
            rng_seed: Some(42),
        };
        let before = render_to_samples(&lace, &config).unwrap();
        assert!(before.iter().any(|sample| sample.abs() > 0.01));
        session.instruments[0].expression = "triangle(@pitch)".into();
        let changed = session.to_lace().unwrap();
        assert!(!changed.contains("sine(@pitch)"));
        let after = render_to_samples(&changed, &config).unwrap();
        assert_ne!(before, after);
        // All placements of the same definition follow one edit.
        session.patterns[1].instrument_id = Some(10);
        let resolved = session.resolved_phrase_session();
        assert_eq!(resolved.tracks.len(), 1);
        assert_eq!(resolved.tracks[0].clips.len(), 2);
        assert_eq!(resolved.tracks[0].instrument, "triangle(@pitch)");
    }

    #[test]
    fn phrase_instruments_share_one_lane_insert_after_their_sum() {
        let mut session = phrase_session();
        session.tracks[0].clips[1].start_bars = 0.0;
        session.tracks[0].effects = vec![EffectSpec {
            kind: "drive".into(),
            params: vec![0.5],
            ..Default::default()
        }];
        let lace = session.to_lace().unwrap();
        assert_eq!(
            lace.matches("-> drive(0.5)").count(),
            1,
            "lane insert duplicated:\n{lace}"
        );
        assert!(
            lace.contains(" + "),
            "phrase voices were not summed:\n{lace}"
        );
        let parsed = Parser::parse(&lace);
        assert!(
            parsed.errors.is_empty(),
            "grouped lane did not parse: {:?}\n{lace}",
            parsed.errors
        );
        render_to_samples(
            &lace,
            &RenderConfig {
                sample_rate: 8000.0,
                duration_seconds: 1.0,
                channels: 2,
                rng_seed: Some(42),
            },
        )
        .unwrap();

        session.tempo_changes.push(TempoChange {
            bar: 1.0,
            bpm: 90.0,
            time_signature: None,
        });
        let segmented = session.to_lace().unwrap();
        assert_eq!(
            segmented.matches("-> drive(0.5)").count(),
            1,
            "segmented lane insert duplicated:\n{segmented}"
        );
        let parsed = Parser::parse(&segmented);
        assert!(
            parsed.errors.is_empty(),
            "segmented grouped lane did not parse: {:?}\n{segmented}",
            parsed.errors
        );
    }

    #[test]
    fn phrase_lane_bus_and_send_use_the_complete_post_insert_signal() {
        let mut session = phrase_session();
        session.tracks[0].clips[1].start_bars = 0.0;
        session.tracks[0].effects = vec![EffectSpec { kind: "drive".into(), params: vec![0.5], ..Default::default() }];
        session.buses = vec![Bus { id: 1, name: "downstream".into(), inputs: vec![session.tracks[0].id],
            effects: vec![EffectSpec { kind: "lpf".into(), params: vec![1200.0, 0.5], ..Default::default() }], ..Default::default() },
            Bus { id: 2, name: "auxiliary".into(), ..Default::default() }];
        session.tracks[0].sends = vec![Send { bus: "auxiliary".into(), gain_db: Some(-12.0), ..Default::default() }];
        let lace = session.to_lace().unwrap();
        assert!(lace.contains("inputs: [phrase_lane_1]"), "{lace}");
        assert!(lace.contains("send(phrase_lane_1, auxiliary, -12.0db)"), "{lace}");
        assert_eq!(lace.matches("-> drive(0.5)").count(), 1);
        let config = RenderConfig { sample_rate: 8000.0, duration_seconds: 0.5, channels: 2, rng_seed: Some(42) };
        let output = lovelace::render_to_samples_capped(&lace, &config).unwrap();
        assert!(output.iter().any(|sample| sample.abs() > 0.01));
        session.tracks[0].clips[1].start_bars = 1.0;
        session.tempo_changes.push(TempoChange { bar: 1.0, bpm: 90.0, time_signature: None });
        let segmented = session.to_lace().unwrap();
        let output = lovelace::render_to_samples_capped(&segmented, &RenderConfig { duration_seconds: 3.0, ..config }).unwrap();
        assert!(output.iter().skip(2 * 8000 * 2).any(|sample| sample.abs() > 0.01),
            "second section did not activate its routed phrase");
    }

    #[test]
    fn a_duck_from_one_plain_track_to_another_lowers_the_target() {
        // Two tracks whose clips hold their notes directly, the way the demo
        // song's do. The target plays a chord, so it renders as one track per
        // voice. The duck still reaches all of it.
        let mut session = three_note_session();
        session.tracks[0].instrument = "sine(@pitch) -> adsr(0.001, 0.01, 1.0, 0.01)".into();
        session.tracks[0].clips[0].notes = (0..4)
            .map(|beat| Note { pitch: 48, start_beats: beat as f64, length_beats: 0.5, velocity: 1.0, ..Default::default() })
            .collect();
        let mut pad = session.tracks[0].clone();
        pad.id = 2;
        pad.name = "pad".into();
        pad.instrument = "sine(@pitch)".into();
        pad.clips[0].id = 2;
        pad.clips[0].notes = [60, 64, 67]
            .iter()
            .map(|&pitch| Note { pitch, start_beats: 0.0, length_beats: 4.0, velocity: 0.6, ..Default::default() })
            .collect();
        session.tracks.push(pad);
        session.ducks = vec![Duck { trigger: "t_1".into(), trigger_pad: None, target: "t_2".into(), amount_db: 0.0,
            attack_ms: Some(1.0), release_ms: Some(100.0), modified: true, ..Default::default() }];
        let config = RenderConfig { sample_rate: 8000.0, duration_seconds: 2.0, channels: 2, rng_seed: Some(42) };
        let baseline = lovelace::render_to_samples_capped(&session.to_lace().unwrap(), &config).unwrap();

        session.ducks[0].amount_db = -18.0;
        let lace = session.to_lace().unwrap();
        let ducked = lovelace::render_to_samples_capped(&lace, &config).expect("the duck between two tracks renders");
        let energy = |samples: &[f32]| samples.iter().map(|sample| (*sample as f64).powi(2)).sum::<f64>();
        let ratio = energy(&ducked) / energy(&baseline);
        assert!(ratio < 0.8, "the duck did not lower the pad (energy ratio {ratio:.2}):\n{lace}");
    }

    #[test]
    fn phrase_duck_observes_the_second_instrument_when_the_first_is_silent() {
        let mut session = phrase_session();
        session.patterns[0].notes.clear();
        session.tracks[0].clips[1].start_bars = 0.0;
        let mut target = session.tracks[0].clone();
        target.id = 100;
        target.name = "Target".into();
        target.instrument = "sine(@pitch)".into();
        target.clips.truncate(1);
        target.clips[0].id = 100;
        target.clips[0].pattern_id = None;
        target.clips[0].notes = vec![Note { pitch: 72, start_beats: 0.0, length_beats: 4.0,
            velocity: 0.6, ..Default::default() }];
        session.tracks.push(target);
        session.buses = vec![Bus { id: 1, name: "target_output".into(), inputs: vec![100], ..Default::default() }];
        session.master_mix = vec![MasterMixEntry { bus: "target_output".into(), gain_db: 0.0 }];
        let config = RenderConfig { sample_rate: 8000.0, duration_seconds: 0.5, channels: 2, rng_seed: Some(42) };
        session.ducks = vec![Duck { trigger: "t_1".into(), trigger_pad: None, target: "t_100".into(), amount_db: -18.0,
            attack_ms: Some(1.0), release_ms: Some(100.0), ..Default::default() }];
        session.ducks[0].amount_db = 0.0;
        let baseline = lovelace::render_to_samples_capped(&session.to_lace().unwrap(), &config).unwrap();
        session.ducks[0].amount_db = -18.0;
        let lace = session.to_lace().unwrap();
        assert!(lace.contains("trigger: phrase_lane_1"), "{lace}");
        let ducked = lovelace::render_to_samples_capped(&lace, &config).unwrap();
        let energy = |samples: &[f32]| samples.iter().map(|sample| (*sample as f64).powi(2)).sum::<f64>();
        assert!(energy(&ducked) < energy(&baseline) * 0.9, "second sound did not drive the sidechain");
        for channel in 0..2 {
            let before = baseline.iter().skip(channel).step_by(2).copied().collect::<Vec<_>>();
            let after = ducked.iter().skip(channel).step_by(2).copied().collect::<Vec<_>>();
            assert!(energy(&after) < energy(&before) * 0.9, "sidechain did not reach downstream channel {channel}");
        }
    }

    #[test]
    fn phrase_audio_routes_stereo_and_strip_without_duplicate_dry_output() {
        let wav = std::env::temp_dir().join("lovelace_phrase_lane_stereo.wav");
        let samples = (0..8000).flat_map(|index| {
            let sample = (index as f32 * 220.0 * std::f32::consts::TAU / 8000.0).sin() * 0.4;
            [sample, 0.0]
        }).collect::<Vec<_>>();
        lovelace::write_wav(&wav, &samples, 8000, 2).unwrap();
        let expression = format!("file(\"{}\") |> volume(0.25)", wav.display());
        let mut session = phrase_session();
        session.patterns[0].audio = Some(expression.clone());
        session.patterns[0].notes.clear();
        session.tracks[0].clips.truncate(1);
        let mut legacy = session.clone();
        legacy.patterns.clear();
        legacy.tracks[0].clips[0].pattern_id = None;
        legacy.tracks[0].clips[0].audio = Some(expression);
        legacy.tracks[0].clips[0].notes.clear();
        let config = RenderConfig { sample_rate: 8000.0, duration_seconds: 0.5, channels: 2, rng_seed: Some(42) };
        let reference = lovelace::render_to_samples_capped(&legacy.to_lace().unwrap(), &config).unwrap();
        session.buses = vec![Bus { id: 1, name: "audio_output".into(), inputs: vec![1], ..Default::default() }];
        let lace = session.to_lace().unwrap();
        assert!(lace.contains("route_sample("), "{lace}");
        let actual = lovelace::render_to_samples_capped(&lace, &config).unwrap();
        let peak = |samples: &[f32]| samples.iter().fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
        assert!(peak(&actual) > 0.01);
        assert!((peak(&actual) - peak(&reference)).abs() < 0.001,
            "routed peak {} differs from legacy {} (strip lost or dry doubled)", peak(&actual), peak(&reference));
        assert!(actual.iter().skip(1).step_by(2).all(|sample| sample.abs() < 1e-6), "stereo leaked into right channel");
        let mut overlapping = session.tracks[0].clips[0].clone();
        overlapping.id = 99;
        session.tracks[0].clips.push(overlapping);
        let doubled = lovelace::render_to_samples_capped(&session.to_lace().unwrap(), &config).unwrap();
        std::fs::remove_file(&wav).ok();
        assert!((peak(&doubled) - peak(&reference) * 2.0).abs() < 0.002,
            "overlapping routed samples must sum: expected {}, got {}", peak(&reference) * 2.0, peak(&doubled));
    }

    #[test]
    fn phrase_content_is_authoritative_in_transformed_and_segmented_emission() {
        let mut session = phrase_session();
        session.patterns[0].notes[0].pitch = 83;
        session.tracks[0].clips[0].transpose = 2;
        let resolved = session.resolved_phrase_session();
        assert_eq!(resolved.tracks[0].clips[0].notes[0].pitch, 83);
        assert_ne!(session.tracks[0].clips[0].notes[0].pitch, 83);
        let normal = session.to_lace().unwrap();
        assert!(normal.contains("C#6"), "{normal}");
        session.tempo_changes.push(TempoChange {
            bar: 1.0,
            bpm: 100.0,
            time_signature: None,
        });
        let segmented = session.to_lace().unwrap();
        assert!(segmented.contains("C#6"), "{segmented}");
        render_to_samples(
            &segmented,
            &RenderConfig {
                sample_rate: 8000.0,
                duration_seconds: 1.0,
                channels: 2,
                rng_seed: Some(42),
            },
        )
        .unwrap();
    }

    #[test]
    fn phrase_project_round_trip_and_legacy_defaults() {
        let session = phrase_session();
        let json = serde_json::to_value(&session).unwrap();
        let restored: Session = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(restored.patterns, session.patterns);
        assert_eq!(restored.instruments, session.instruments);
        assert_eq!(restored.to_lace().unwrap(), session.to_lace().unwrap());
        let mut legacy = json;
        legacy.as_object_mut().unwrap().remove("instruments");
        for pattern in legacy["patterns"].as_array_mut().unwrap() {
            for key in ["name", "instrument_id", "canvas_position", "audio"] {
                pattern.as_object_mut().unwrap().remove(key);
            }
        }
        let restored: Session = serde_json::from_value(legacy).unwrap();
        assert!(restored.instruments.is_empty());
        assert!(restored.patterns[0].instrument_id.is_none());
        assert!(restored
            .to_lace()
            .unwrap()
            .contains(&restored.tracks[0].instrument));
    }

    #[test]
    fn phrase_audio_replaces_stale_placement_content() {
        let mut session = phrase_session();
        session.patterns[0].audio = Some("file(\"phrase.wav\")".into());
        session.patterns[0].notes.clear();
        let resolved = session.resolved_phrase_session();
        assert_eq!(
            resolved.tracks[0].clips[0].audio.as_deref(),
            Some("file(\"phrase.wav\")")
        );
        assert!(resolved.tracks[0].clips[0].notes.is_empty());
        assert!(session.to_lace().unwrap().contains("file(\"phrase.wav\")"));
    }

    #[test]
    fn renders_audible_output() {
        let session = three_note_session();
        let lace = session.to_lace().expect("emit must succeed");
        let samples = render_to_samples(
            &lace,
            &RenderConfig {
                sample_rate: 44100.0,
                duration_seconds: 2.5,
                channels: 2,
                rng_seed: None,
            },
        )
        .expect("render must succeed");
        assert!(!samples.is_empty(), "samples buffer is empty");
        let max_abs = samples.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        assert!(
            max_abs > 0.01,
            "expected audible output, got peak amplitude {}",
            max_abs
        );
    }

    fn multi_track_session() -> Session {
        Session {
            bpm: 120.0,
            time_signature: (4, 4),
            master_volume: 1.0,
            master_pan: 0.0,
            swing: 0.0,
            markers: vec![],
            title: None,
            author: None,
            notes: None,
            metronome_volume: 0.5,
            master_effects: vec![],
            loop_region: None,
            master_automation_view: None,
            master_fx_bypass: false,
            master_muted: false,
            imports: Vec::new(),
            preserved: Default::default(),
            instruments: Vec::new(),
            patterns: Vec::new(),
            tempo_changes: Vec::new(),
            effect_chains: Vec::new(),
            sections: Vec::new(),
            buses: Vec::new(),
            master_mix: Vec::new(),
            ducks: Vec::new(),
            graph_synths: Vec::new(),
            master_automation: std::collections::HashMap::new(),
            tracks: vec![
                Track {
                    id: 1,
                    name: "lead".into(),
                    instrument: "saw(@pitch) -> lpf(1000, 0.5)".into(),
                    source_synth: None,
                    muted: false,
                    solo: false,
                    volume: 1.0,
                    pan: 0.0,
                    transpose: 0,
                    effects: vec![],
                    collapsed: false,
                    height: None,
                    locked: false,
                    is_group: false,
                    group_id: None,
                    automation: Default::default(),
                    automation_view: None,
                    delay_beats: 0.0,
                    solo_defeat: false,
                    fx_bypass: false,
                    icon: None,
                    drum_view: false,
                    swing: None,
                    effect_chain_id: None,
                    sends: Vec::new(),
                    macros: Vec::new(),
                notes: None,
                    color: None,
                    clips: vec![Clip {
                        canvas_y: None,
                        id: 1,
                        start_bars: 0.0,
                        length_bars: 1.0,
                        pattern_id: None,
                        loop_unit_beats: None,
                        name: None,
                        transpose: 0,
                        loop_clip: false,
                        fade_in_beats: 0.0,
                        fade_out_beats: 0.0,
                        gain: 1.0,
                        locked: false,
                        color: None,
                        muted: false,
                        notes: vec![Note {
                            pitch: 60,
                            start_beats: 0.0,
                            length_beats: 4.0,
                            velocity: 0.7,
                            muted: false,
                            attributes: std::collections::BTreeMap::new(),
                        expression: None,
                        }],
                        comment: None,
                        audio: None,
                    }],
                },
                Track {
                    id: 2,
                    name: "bass".into(),
                    instrument: "sine(@pitch)".into(),
                    source_synth: None,
                    muted: false,
                    solo: false,
                    volume: 1.0,
                    pan: 0.0,
                    transpose: 0,
                    effects: vec![],
                    collapsed: false,
                    height: None,
                    locked: false,
                    is_group: false,
                    group_id: None,
                    automation: Default::default(),
                    automation_view: None,
                    delay_beats: 0.0,
                    solo_defeat: false,
                    fx_bypass: false,
                    icon: None,
                    drum_view: false,
                    swing: None,
                    effect_chain_id: None,
                    sends: Vec::new(),
                    macros: Vec::new(),
                notes: None,
                    color: None,
                    clips: vec![Clip {
                        canvas_y: None,
                        id: 2,
                        start_bars: 0.0,
                        length_bars: 1.0,
                        pattern_id: None,
                        loop_unit_beats: None,
                        name: None,
                        transpose: 0,
                        loop_clip: false,
                        fade_in_beats: 0.0,
                        fade_out_beats: 0.0,
                        gain: 1.0,
                        locked: false,
                        color: None,
                        muted: false,
                        notes: vec![
                            Note {
                                pitch: 36,
                                start_beats: 0.0,
                                length_beats: 2.0,
                                velocity: 0.9,
                                muted: false,
                                attributes: std::collections::BTreeMap::new(),
                            expression: None,
                            },
                            Note {
                                pitch: 38,
                                start_beats: 2.0,
                                length_beats: 2.0,
                                velocity: 0.9,
                                muted: false,
                                attributes: std::collections::BTreeMap::new(),
                            expression: None,
                            },
                        ],
                        comment: None,
                        audio: None,
                    }],
                },
            ],
        }
    }

    #[test]
    fn multi_track_emits_parseable_lace() {
        let session = multi_track_session();
        let lace = session.to_lace().expect("emit must succeed");
        let result = Parser::parse(&lace);
        assert!(
            result.errors.is_empty(),
            "parse errors: {:#?}\nsource:\n{}",
            result.errors,
            lace
        );
        // section main { t_1:1bars + t_2:1bars }
        assert!(lace.contains("t_1:1bars"));
        assert!(lace.contains("t_2:1bars"));
        assert!(lace.contains("synth s_1"));
        assert!(lace.contains("synth s_2"));
        assert!(lace.contains("pattern p_1"));
        assert!(lace.contains("pattern p_2"));
    }

    #[test]
    fn multi_track_renders_audible_output() {
        let session = multi_track_session();
        let lace = session.to_lace().expect("emit must succeed");
        let samples = render_to_samples(
            &lace,
            &RenderConfig {
                sample_rate: 44100.0,
                duration_seconds: 2.5,
                channels: 2,
                rng_seed: None,
            },
        )
        .expect("render must succeed");
        let max_abs = samples.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        assert!(max_abs > 0.01, "multi-track silent: peak {}", max_abs);
    }

    #[test]
    fn muted_track_excluded_from_section() {
        let mut session = multi_track_session();
        session.tracks[0].muted = true;
        let lace = session.to_lace().expect("emit must succeed");
        // section main should reference t_2 but not t_1
        let section_start = lace.find("section main").expect("section");
        let section_end = lace[section_start..].find("\n}").unwrap() + section_start;
        let section = &lace[section_start..section_end];
        assert!(section.contains("t_2:"));
        assert!(!section.contains("t_1:"));
    }

    #[test]
    fn solo_track_only_track_in_section() {
        let mut session = multi_track_session();
        session.tracks[1].solo = true; // only solo bass track
        let lace = session.to_lace().expect("emit must succeed");
        let section_start = lace.find("section main").expect("section");
        let section_end = lace[section_start..].find("\n}").unwrap() + section_start;
        let section = &lace[section_start..section_end];
        assert!(section.contains("t_2:"));
        assert!(!section.contains("t_1:"));
    }

    #[test]
    fn all_muted_emits_silent_placeholder() {
        let mut session = multi_track_session();
        for t in &mut session.tracks {
            t.muted = true;
        }
        let lace = session.to_lace().expect("emit must succeed");
        assert!(lace.contains("t_silent"));
        let result = Parser::parse(&lace);
        assert!(result.errors.is_empty(), "errors: {:#?}", result.errors);
    }

    #[test]
    fn multi_clip_per_track_renders() {
        // One track with two clips: first at bar 0 (with C4 quarter), second at bar 1 (with E4 quarter).
        let session = Session {
            bpm: 120.0,
            time_signature: (4, 4),
            master_volume: 1.0,
            master_pan: 0.0,
            swing: 0.0,
            markers: vec![],
            title: None,
            author: None,
            notes: None,
            metronome_volume: 0.5,
            master_effects: vec![],
            loop_region: None,
            master_automation_view: None,
            master_fx_bypass: false,
            master_muted: false,
            imports: Vec::new(),
            preserved: Default::default(),
            instruments: Vec::new(),
            patterns: Vec::new(),
            tempo_changes: Vec::new(),
            effect_chains: Vec::new(),
            sections: Vec::new(),
            buses: Vec::new(),
            master_mix: Vec::new(),
            ducks: Vec::new(),
            graph_synths: Vec::new(),
            master_automation: std::collections::HashMap::new(),
            tracks: vec![Track {
                id: 1,
                name: "lead".into(),
                instrument: "saw(@pitch) -> lpf(1500, 0.4)".into(),
                source_synth: None,
                muted: false,
                solo: false,
                volume: 1.0,
                pan: 0.0,
                transpose: 0,
                effects: vec![],
                collapsed: false,
                height: None,
                locked: false,
                is_group: false,
                group_id: None,
                automation: Default::default(),
                automation_view: None,
                delay_beats: 0.0,
                solo_defeat: false,
                fx_bypass: false,
                icon: None,
                drum_view: false,
                swing: None,
                effect_chain_id: None,
                sends: Vec::new(),
                macros: Vec::new(),
                notes: None,
                color: None,
                clips: vec![
                    Clip {
                        canvas_y: None,
                        id: 1,
                        start_bars: 0.0,
                        length_bars: 1.0,
                        pattern_id: None,
                        loop_unit_beats: None,
                        name: None,
                        transpose: 0,
                        loop_clip: false,
                        fade_in_beats: 0.0,
                        fade_out_beats: 0.0,
                        gain: 1.0,
                        locked: false,
                        color: None,
                        muted: false,
                        notes: vec![Note {
                            pitch: 60,
                            start_beats: 0.0,
                            length_beats: 1.0,
                            velocity: 0.8,
                            muted: false,
                            attributes: std::collections::BTreeMap::new(),
                        expression: None,
                        }],
                        comment: None,
                        audio: None,
                    },
                    Clip {
                        canvas_y: None,
                        id: 2,
                        start_bars: 1.0,
                        length_bars: 1.0,
                        pattern_id: None,
                        loop_unit_beats: None,
                        name: None,
                        transpose: 0,
                        loop_clip: false,
                        fade_in_beats: 0.0,
                        fade_out_beats: 0.0,
                        gain: 1.0,
                        locked: false,
                        color: None,
                        muted: false,
                        notes: vec![Note {
                            pitch: 64,
                            start_beats: 0.0,
                            length_beats: 1.0,
                            velocity: 0.8,
                            muted: false,
                            attributes: std::collections::BTreeMap::new(),
                        expression: None,
                        }],
                        comment: None,
                        audio: None,
                    },
                ],
            }],
        };
        let lace = session.to_lace().expect("emit must succeed");
        let result = Parser::parse(&lace);
        assert!(
            result.errors.is_empty(),
            "parse errors: {:#?}\nsource:\n{}",
            result.errors,
            lace
        );
        // Expect: rest from 0 (none), C4 1/4, rest 3/4 (gap to bar 2), E4 1/4, rest to end
        assert!(lace.contains("C4"));
        assert!(lace.contains("E4"));
        assert!(lace.contains("r:"));

        let samples = render_to_samples(
            &lace,
            &RenderConfig {
                sample_rate: 44100.0,
                duration_seconds: 4.5,
                channels: 2,
                rng_seed: None,
            },
        )
        .expect("render must succeed");
        let max_abs = samples.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        assert!(max_abs > 0.01, "expected audible output, got {}", max_abs);
    }

    #[test]
    fn overlapping_clips_layer_into_voices() {
        // Two clips that overlap in time, each with a held note. Together they
        // sound two notes at once during the overlap. The track stays one
        // track, and its pattern plays the two notes on two lines.
        let session = Session {
            bpm: 120.0,
            time_signature: (4, 4),
            master_volume: 1.0,
            master_pan: 0.0,
            swing: 0.0,
            markers: vec![],
            title: None,
            author: None,
            notes: None,
            metronome_volume: 0.5,
            master_effects: vec![],
            loop_region: None,
            master_automation_view: None,
            master_fx_bypass: false,
            master_muted: false,
            imports: Vec::new(),
            preserved: Default::default(),
            instruments: Vec::new(),
            patterns: Vec::new(),
            tempo_changes: Vec::new(),
            effect_chains: Vec::new(),
            sections: Vec::new(),
            buses: Vec::new(),
            master_mix: Vec::new(),
            ducks: Vec::new(),
            graph_synths: Vec::new(),
            master_automation: std::collections::HashMap::new(),
            tracks: vec![Track {
                id: 1,
                name: "lead".into(),
                instrument: "saw(@pitch) -> lpf(1500, 0.4) -> adsr(0.01, 0.1, 0.6, 0.2)".into(),
                source_synth: None,
                muted: false,
                solo: false,
                volume: 1.0,
                pan: 0.0,
                transpose: 0,
                effects: vec![],
                collapsed: false,
                height: None,
                locked: false,
                is_group: false,
                group_id: None,
                automation: Default::default(),
                automation_view: None,
                delay_beats: 0.0,
                solo_defeat: false,
                fx_bypass: false,
                icon: None,
                drum_view: false,
                swing: None,
                effect_chain_id: None,
                sends: Vec::new(),
                macros: Vec::new(),
                notes: None,
                color: None,
                clips: vec![
                    Clip {
                        canvas_y: None,
                        id: 1,
                        start_bars: 0.0,
                        length_bars: 2.0,
                        pattern_id: None,
                        loop_unit_beats: None,
                        name: None,
                        transpose: 0,
                        loop_clip: false,
                        fade_in_beats: 0.0,
                        fade_out_beats: 0.0,
                        gain: 1.0,
                        locked: false,
                        color: None,
                        muted: false,
                        notes: vec![Note {
                            pitch: 60,
                            start_beats: 0.0,
                            length_beats: 8.0, // C4 held for both bars
                            velocity: 0.8,
                            muted: false,
                            attributes: std::collections::BTreeMap::new(),
                        expression: None,
                        }],
                        comment: None,
                        audio: None,
                    },
                    Clip {
                        canvas_y: None,
                        id: 2,
                        start_bars: 1.0, // overlaps clip 1 (which ends at bar 2)
                        length_bars: 1.0,
                        pattern_id: None,
                        loop_unit_beats: None,
                        name: None,
                        transpose: 0,
                        loop_clip: false,
                        fade_in_beats: 0.0,
                        fade_out_beats: 0.0,
                        gain: 1.0,
                        locked: false,
                        color: None,
                        muted: false,
                        notes: vec![Note {
                            pitch: 64,
                            start_beats: 0.0,
                            length_beats: 4.0, // E4 over the second bar
                            velocity: 0.8,
                            muted: false,
                            attributes: std::collections::BTreeMap::new(),
                        expression: None,
                        }],
                        comment: None,
                        audio: None,
                    },
                ],
            }],
        };
        let lace = session.to_lace().expect("overlapping clips must layer, not error");
        assert!(lace.contains("t_1:2bars"), "expected the one track: {lace}");
        assert!(lace.contains("\n  + r:"), "expected the second note on a line of its own: {lace}");
        assert!(!lace.contains("t_1_0"), "the track is not split into voices: {lace}");
        let parsed = Parser::parse(&lace);
        assert!(parsed.errors.is_empty(), "parse errors: {:#?}\n{lace}", parsed.errors);
        let samples = render_to_samples(
            &lace,
            &RenderConfig {
                sample_rate: 44100.0,
                duration_seconds: 4.5,
                channels: 2,
                rng_seed: None,
            },
        )
        .expect("render must succeed");
        let peak = samples.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        assert!(peak > 0.01, "layered clips produced silence: peak {peak}");
    }

    #[test]
    fn overlapping_notes_in_a_clip_render_polyphonically() {
        // A 3-note chord (all start at beat 0, all 4 beats long) plus a melody
        // note that overlaps it. The chord is one chord, the melody note is on
        // a second line, and the result renders.
        let mut session = three_note_session();
        session.tracks[0].clips = vec![Clip {
            canvas_y: None,
            id: 1,
            start_bars: 0.0,
            length_bars: 1.0,
            pattern_id: None,
            loop_unit_beats: None,
            name: None,
            transpose: 0,
            loop_clip: false,
            fade_in_beats: 0.0,
            fade_out_beats: 0.0,
            gain: 1.0,
            locked: false,
            color: None,
            muted: false,
            notes: vec![
                Note { pitch: 60, start_beats: 0.0, length_beats: 4.0, velocity: 0.8, muted: false, attributes: std::collections::BTreeMap::new(), expression: None, },
                Note { pitch: 64, start_beats: 0.0, length_beats: 4.0, velocity: 0.8, muted: false, attributes: std::collections::BTreeMap::new(), expression: None, },
                Note { pitch: 67, start_beats: 0.0, length_beats: 4.0, velocity: 0.8, muted: false, attributes: std::collections::BTreeMap::new(), expression: None, },
                Note { pitch: 72, start_beats: 1.0, length_beats: 1.0, velocity: 0.8, muted: false, attributes: std::collections::BTreeMap::new(), expression: None, },
            ],
            comment: None,
            audio: None,
        }];
        let lace = session.to_lace().expect("polyphonic clip must emit");
        assert!(lace.contains("[C4 E4 G4]:1"), "expected one chord: {lace}");
        assert!(lace.contains("\n  + r:4 >> C5:4"), "expected the melody on a second line: {lace}");
        assert!(lace.contains("t_1:1bars"), "expected the one track: {lace}");
        let parsed = Parser::parse(&lace);
        assert!(parsed.errors.is_empty(), "parse errors: {:#?}\n{lace}", parsed.errors);
        let samples = render_to_samples(
            &lace,
            &RenderConfig {
                sample_rate: 44100.0,
                duration_seconds: 2.5,
                channels: 2,
                rng_seed: None,
            },
        )
        .expect("render must succeed");
        let peak = samples.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        assert!(peak > 0.01, "polyphonic clip produced silence: peak {peak}");
    }

    #[test]
    fn monophonic_clip_keeps_unsuffixed_names() {
        // A track whose notes never overlap stays a single lane → `t_1` / `p_1`,
        // no `_0` suffix (keeps the emitted .lace clean for the common case).
        let session = three_note_session();
        let lace = session.to_lace().expect("emit");
        assert!(lace.contains("track t_1 {"), "lace:\n{lace}");
        assert!(lace.contains("pattern p_1 = {"), "lace:\n{lace}");
        assert!(!lace.contains("t_1_0"), "single-lane track must not be suffixed: {lace}");
    }

    #[test]
    fn notes_that_start_and_end_together_are_one_chord_and_overlapping_notes_another_line() {
        let ev = |start: f64, length: f64, pitch: u8| NoteEvent {
            start,
            length,
            pitch,
            velocity: 0.8,
            attributes: std::collections::BTreeMap::new(),
            expression: None,
        };
        let body = notes_pattern_body(vec![ev(0.0, 2.0, 60), ev(0.0, 2.0, 64), ev(1.0, 2.0, 67), ev(3.0, 1.0, 72)], 4.0);
        let lines: Vec<&str> = body.split("\n  + ").collect();
        assert_eq!(lines.len(), 2, "{body}");
        assert!(lines[0].starts_with("[C4 E4]:") && lines[0].contains("C5:"), "{body}");
        assert!(lines[1].starts_with("r:") && lines[1].contains("G4:"), "{body}");
    }

    /// Master FX rack — when the session has `master_effects`, the emitter
    /// must produce a `master { mix -> fx1 -> ... }` block that Lovelace
    /// β.0's PL-000009 fix actually applies to the audible mix. Render
    /// with a 100Hz LPF on master vs no master FX; the LPF-rendered output
    /// must be substantially quieter (the test signal is a 440Hz sine, so
    /// the LPF crushes it).
    #[test]
    fn master_effects_emit_and_audibly_filter_the_mix() {
        let mut with_lpf = three_note_session();
        with_lpf.tracks[0].instrument = "sine(@pitch)".into();
        with_lpf.master_effects = vec![EffectSpec {
            kind: "lpf".into(),
            params: vec![100.0, 0.5],
            ..Default::default()
        }];

        let lace = with_lpf.to_lace().expect("emit");
        assert!(
            lace.contains("master {") && lace.contains("mix -> lpf("),
            "master block missing: {lace}"
        );

        let cfg = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 1.5,
            channels: 2,
            rng_seed: None,
        };
        let with_samples = render_to_samples(&lace, &cfg).expect("render with master");

        let dry = {
            let mut s = with_lpf.clone();
            s.master_effects.clear();
            render_to_samples(&s.to_lace().expect("emit"), &cfg).expect("render dry")
        };

        let rms = |buf: &[f32]| {
            let s2: f64 = buf.iter().map(|x| (*x as f64).powi(2)).sum();
            (s2 / buf.len().max(1) as f64).sqrt()
        };
        let with_rms = rms(&with_samples);
        let dry_rms = rms(&dry);
        assert!(dry_rms > 0.01, "control should be audible: rms={dry_rms}");
        assert!(
            with_rms < dry_rms * 0.5,
            "master LPF should attenuate the mix: with={with_rms:.4} dry={dry_rms:.4}"
        );
    }

    /// PL-000020 regression test: `1bars` time literal inside `line { … }`
    /// must resolve to "1 bar = 2 seconds at 120 BPM", not to time 0.
    /// Before the fix, `MakeLineEnvelope`'s `as_float().unwrap_or(0.0)`
    /// collapsed Duration time values to 0, so a `line { 0: 1.0, 1bars: 0.0 }`
    /// had both breakpoints at time 0 and the curve was constant at the
    /// last value (0.0). We verify the breakpoint *spreads* in time by
    /// asserting a note onset at beat 2 (mid-curve) reads a value
    /// noticeably below the dry signal but above silence — proving the
    /// curve has real geometry.
    #[test]
    fn line_envelope_handles_bars_time_literal() {
        // Pattern: A4 at offset 2 beats (half a bar). With curve
        // `line { 0: 1.0, 1bars: 0.0 }`, the runtime evaluates at
        // offset_seconds = 2 * 60/120 = 1.0s = 0.5 bars → value 0.5.
        // Without the fix, both breakpoints are at time 0 → curve is
        // constant 0.0 → silent output.
        let lace = "synth s { out = sine(@pitch) }\n\
            pattern p = { r:2 >> A4:1/4 }\n\
            track t { s plays p }\n\
            section main { t:1bars |> volume(line { 0: 1.0, 1bars: 0.0 }) }\n\
            song x { ctx tempo = 120\n  ctx time = 4/4\n  structure { main }\n}\n\
            play(x)\n";
        let cfg = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 1.5,
            channels: 2,
            rng_seed: None,
        };
        let with_ramp = render_to_samples(lace, &cfg).expect("render with ramp");
        let dry_lace = lace.replace("line { 0: 1.0, 1bars: 0.0 }", "1.0");
        let dry = render_to_samples(&dry_lace, &cfg).expect("render dry");
        let peak = |b: &[f32]| b.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        let ramp_p = peak(&with_ramp);
        let dry_p = peak(&dry);
        assert!(dry_p > 0.05, "dry should be audible: {dry_p}");
        // At offset 2 beats = 0.5 bars, the curve should read ~0.5, so the
        // attenuated peak should be roughly half of dry. Wider tolerance
        // because synth attack / decay also shape the peak.
        assert!(ramp_p > dry_p * 0.2, "ramp should be audible (curve at 0.5 bars): {ramp_p}");
        assert!(
            ramp_p < dry_p * 0.85,
            "ramp at 0.5 bars should be attenuated below dry: ramp_p={ramp_p}, dry_p={dry_p}"
        );
    }

    /// Sprint 375: a transpose curve in `track.automation.transpose`
    /// emits as `|> transpose(line { … })` (overrides the static
    /// `track.transpose` field). The runtime path from sprint 371
    /// already evaluates the curve per-event.
    #[test]
    fn track_transpose_curve_emits_line_envelope() {
        let mut s = three_note_session();
        s.tracks[0].instrument = "sine(@pitch)".into();
        s.tracks[0].transpose = 5; // should be ignored when curve present
        s.tracks[0]
            .automation
            .insert("transpose".to_string(), vec![
                AutoPoint { beat: 0.0, value: 0.0, curve: CurveKind::Linear, },
                AutoPoint { beat: 8.0, value: 12.0, curve: CurveKind::Linear, },
            ],);
        let lace = s.to_lace().expect("emit");
        assert!(
            lace.contains("|> transpose(line {"),
            "transpose curve should emit a line envelope: {lace}"
        );
        assert!(
            !lace.contains("|> transpose(5)"),
            "static transpose should be overridden: {lace}"
        );
    }

    /// Sprint 371: `|> transpose(line { … })` evaluates the curve at each
    /// note's onset and applies the rounded semitone offset. We verify by
    /// rendering a note at beat 2 with a 0→7 ramp over 1 bar (so the
    /// curve at 2 beats / 4 beats = 0.5bars reads 3.5 → rounds to 4).
    /// The pitch should be ~4 semitones higher than the un-transposed
    /// reference; we check spectral peak frequency.
    #[test]
    fn transpose_curve_shifts_pitch_per_event() {
        // Note at beat 2 (mid-bar) with a 0→7 ramp over 1 bar = 4 beats.
        // At beat 2, the curve evaluates to 0 + 7 * (2/4) = 3.5 → rounds
        // to 4 semitones. So A4 (440Hz, MIDI 69) becomes 73 (C#5 ≈ 554Hz).
        let lace = "synth s { out = sine(@pitch) }\n\
            pattern p = { r:2 >> A4:1/4 }\n\
            track t { s plays p }\n\
            section main { t:1bars |> transpose(line { 0: 0, 1bars: 7 }) }\n\
            song x { ctx tempo = 120\n  ctx time = 4/4\n  structure { main }\n}\n\
            play(x)\n";
        let cfg = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 2.0,
            channels: 2,
            rng_seed: None,
        };
        let with_curve = render_to_samples(lace, &cfg).expect("render");
        let dry_lace = lace.replace("transpose(line { 0: 0, 1bars: 7 })", "transpose(0)");
        let dry = render_to_samples(&dry_lace, &cfg).expect("dry");

        // RMS-based crude check: with_curve is at C#5 (~554 Hz), dry at A4
        // (440 Hz). Both should be audible; we don't directly compare
        // pitches (no FFT in this test), but verify both render audibly
        // and produce *different* time-domain shapes (i.e. the transpose
        // path took a different code path).
        let peak = |b: &[f32]| b.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        assert!(peak(&with_curve) > 0.05, "transpose-curve should be audible");
        assert!(peak(&dry) > 0.05, "dry should be audible");
        // Different pitches → different sample arrays. Compare first 100
        // samples after the note onset; if identical the transpose was
        // a no-op.
        // Find the note onset (first sample > 0.01).
        let onset_idx = with_curve.iter().position(|s| s.abs() > 0.01).unwrap_or(0);
        let differs = (onset_idx..onset_idx + 200)
            .filter(|i| *i < with_curve.len() && *i < dry.len())
            .any(|i| (with_curve[i] - dry[i]).abs() > 0.001);
        assert!(differs, "transpose curve should produce different audio than transpose(0)");
    }

    /// PL-000021 (fixed in sprint 369): `|> pan(line { … })` distributes
    /// audio between L/R channels via per-event pan baked into pattern
    /// events. The `pan()` native extracts the LineEnvelope's points;
    /// the pan pattern transform evaluates per-event at each onset;
    /// MusicalEvent::NoteOn now carries `pan: Option<f32>`; the audio
    /// engine sets the track's per-voice pan from the per-event value.
    #[test]
    fn pan_curve_actually_distributes_channels() {
        let make_lace = |pan_clause: &str| -> String {
            format!(
                "synth s {{ out = sine(@pitch) }}\n\
                 pattern p = {{ A4:1/4 }}\n\
                 track t {{ s plays p }}\n\
                 section main {{ t:1bars |> pan({}) }}\n\
                 song x {{ ctx tempo = 120\n  ctx time = 4/4\n  structure {{ main }}\n}}\n\
                 play(x)\n",
                pan_clause
            )
        };
        let cfg = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 0.5,
            channels: 2,
            rng_seed: None,
        };
        let static_left = render_to_samples(&make_lace("-1.0"), &cfg).expect("render static");
        let curve_left = render_to_samples(
            &make_lace("line { 0: -1.0, 1bars: -1.0 }"),
            &cfg
        )
        .expect("render curve");
        let chan_peaks = |b: &[f32]| {
            let mut l = 0.0_f32;
            let mut r = 0.0_f32;
            for (i, s) in b.iter().enumerate() {
                if i % 2 == 0 {
                    l = l.max(s.abs());
                } else {
                    r = r.max(s.abs());
                }
            }
            (l, r)
        };
        let (sl_l, sl_r) = chan_peaks(&static_left);
        let (cl_l, cl_r) = chan_peaks(&curve_left);
        eprintln!("static -1: L={sl_l}, R={sl_r}");
        eprintln!("curve -1: L={cl_l}, R={cl_r}");
        // Static path: L >> R (pan = -1 means full left).
        assert!(sl_l > 0.1 && sl_r < 0.05, "static pan(-1) should be left-only");
        // If the curve path works, the same shape should hold. If
        // PL-000021 is the issue, curve_left will look like dry (L≈R).
        assert!(
            cl_l > 0.1 && cl_r < 0.05,
            "pan(line {{ -1 }}) should also be left-only — if this fails, PL-000021"
        );
    }

    /// PL-000019 regression test: `|> volume(line { 0: 0.25, 1bars: 0.25 })`
    /// must attenuate audio the same way the static `|> volume(0.25)` does.
    /// Before the fix the curve path was a silent no-op (runtime fell back
    /// to 1.0 because the level was a Signal, not a Float).
    #[test]
    fn volume_curve_attenuates_like_static_volume() {
        let make_lace = |volume_clause: &str| -> String {
            format!(
                "synth s {{ out = sine(@pitch) }}\n\
                 pattern p = {{ A4:1/4 }}\n\
                 track t {{ s plays p }}\n\
                 section main {{ t:1bars |> volume({}) }}\n\
                 song x {{ ctx tempo = 120\n  ctx time = 4/4\n  structure {{ main }}\n}}\n\
                 play(x)\n",
                volume_clause
            )
        };
        let cfg = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 0.5,
            channels: 2,
            rng_seed: None,
        };
        let dry = render_to_samples(&make_lace("1.0"), &cfg).expect("render dry");
        let curve = render_to_samples(
            &make_lace("line { 0: 0.25, 1bars: 0.25 }"),
            &cfg
        )
        .expect("render curve");
        let peak = |b: &[f32]| b.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        let dry_p = peak(&dry);
        let curve_p = peak(&curve);
        assert!(dry_p > 0.05, "dry should be audible: {dry_p}");
        assert!(
            (curve_p / dry_p - 0.25).abs() < 0.05,
            "PL-000019: volume(curve) must attenuate (ratio expected ~0.25, got {})",
            curve_p / dry_p
        );
    }

    /// Master volume automation: a flat 0.25 curve in
    /// `session.master_automation["volume"]` is the master fader's curve, the
    /// last stage of the master chain. It attenuates the bounce by ~4×.
    #[test]
    fn master_volume_automation_attenuates_the_bounce() {
        let mut s = three_note_session();
        s.tracks[0].instrument = "sine(@pitch)".into();
        s.master_automation.insert(
            "volume".to_string(),
            vec![
                AutoPoint { beat: 0.0, value: 0.25, curve: CurveKind::Linear, },
                AutoPoint { beat: 16.0, value: 0.25, curve: CurveKind::Linear, },
            ],
        );

        let lace = s.to_lace().expect("emit");
        assert!(
            lace.contains("master { mix -> fader(line {"),
            "master volume curve should be the master fader's curve: {lace}"
        );

        let cfg = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 0.5,
            channels: 2,
            rng_seed: None,
        };
        let with_curve = render_to_samples(&lace, &cfg).expect("render with curve");

        // Control: drop the curve, render again. With master_volume = 1.0
        // (default), no master fader appears.
        s.master_automation.clear();
        let dry = render_to_samples(&s.to_lace().expect("emit dry"), &cfg).expect("render dry");

        let peak = |b: &[f32]| b.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        let auto_p = peak(&with_curve);
        let dry_p = peak(&dry);
        assert!(dry_p > 0.05, "control should be audible: {dry_p}");
        assert!(
            (auto_p / dry_p - 0.25).abs() < 0.05,
            "master volume curve 0.25 should attenuate to ~0.25× of dry: auto/dry = {}",
            auto_p / dry_p
        );
    }

    /// Master pan automation: with a `master_automation["pan"]` curve, every
    /// track's emitted pan transform becomes a `|> pan(line { … })` whose
    /// breakpoints fold the master curve in. We assert the emit shape and
    /// that the L/R distribution shifts.
    #[test]
    fn master_pan_automation_emits_per_track_pan_curve() {
        let mut s = three_note_session();
        s.tracks[0].instrument = "sine(@pitch)".into();
        s.tracks[0].pan = 0.0;
        s.master_automation.insert(
            "pan".to_string(),
            vec![
                AutoPoint { beat: 0.0, value: -1.0, curve: CurveKind::Linear, },
                AutoPoint { beat: 16.0, value: -1.0, curve: CurveKind::Linear, },
            ],
        );
        let lace = s.to_lace().expect("emit");
        assert!(
            lace.contains("|> pan(line {"),
            "master pan curve should emit a pan line envelope per track: {lace}"
        );
    }

    /// `master_pan` folds into every track's pan transform (additive,
    /// clamped to [-1, 1]). With a centred per-track pan and master_pan
    /// = +0.5, the emit shows `|> pan(0.5)` on each track even though
    /// `t.pan` is unchanged.
    #[test]
    fn master_pan_folds_into_every_track_pan() {
        let mut s = three_note_session();
        s.tracks[0].instrument = "sine(@pitch)".into();
        s.tracks[0].pan = 0.0;
        s.master_pan = 0.5;
        let lace = s.to_lace().expect("emit");
        assert!(
            lace.contains("|> pan(0.5)"),
            "master_pan should produce per-track pan(0.5): {lace}"
        );

        s.master_pan = 0.0;
        let lace0 = s.to_lace().expect("emit");
        assert!(
            !lace0.contains("|> pan("),
            "master_pan=0 + track.pan=0 should not emit pan transform: {lace0}"
        );
    }

    /// `master_muted = true` silences the bounce by folding 0 into every
    /// track's volume scale. The static `master_volume` slider is
    /// preserved (so the toggle is non-destructive).
    #[test]
    fn master_muted_silences_the_bounce() {
        let mut s = three_note_session();
        s.tracks[0].instrument = "sine(@pitch)".into();
        s.master_volume = 0.7;
        s.master_muted = true;

        let lace = s.to_lace().expect("emit");
        let cfg = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 0.5,
            channels: 2,
            rng_seed: None,
        };
        let muted = render_to_samples(&lace, &cfg).expect("render muted");
        let peak = muted.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        assert!(peak < 1e-4, "master_muted should silence the bounce: peak={peak}");
        assert_eq!(s.master_volume, 0.7, "static master_volume should be preserved");
    }

    /// `master_fx_bypass = true` short-circuits the whole master chain at
    /// emit time — the `master { mix -> ... }` block disappears, so a
    /// bypassed chain produces the same audio as no chain at all. Mirrors
    /// per-track `fx_bypass`.
    #[test]
    fn master_fx_bypass_skips_the_chain_at_emit() {
        let mut s = three_note_session();
        s.tracks[0].instrument = "sine(@pitch)".into();
        s.master_effects = vec![EffectSpec {
            kind: "lpf".into(),
            params: vec![100.0, 0.5],
            ..Default::default()
        }];

        let active = s.to_lace().expect("emit active");
        assert!(active.contains("master {"), "active master block expected");

        s.master_fx_bypass = true;
        let bypassed = s.to_lace().expect("emit bypassed");
        assert!(
            !bypassed.contains("master {"),
            "bypassed master should drop the block: {bypassed}"
        );
    }

    /// A track whose instrument is `file("path.wav") -> adsr(...)` (the
    /// shape the DAW's "Load sample…" menu produces) must emit parseable
    /// lace and render audible audio. The piano roll's notes trigger the
    /// sample as one-shot voices, with pitch driven by note pitch — which
    /// makes the existing synth-style emit path work unchanged.
    #[test]
    fn sample_instrument_emits_parseable_lace_and_renders() {
        // Write a tiny mono WAV (440Hz sine, 1s) the test owns.
        let wav_path = std::env::temp_dir().join("lovelace_daw_sample_instrument_test.wav");
        let sample_rate = 44_100u32;
        let samples: Vec<f32> = (0..sample_rate as usize)
            .map(|i| {
                let t = i as f32 / sample_rate as f32;
                (t * 440.0 * std::f32::consts::TAU).sin() * 0.5
            })
            .collect();
        lovelace::write_wav(&wav_path, &samples, sample_rate, 1).expect("write wav");

        let path_str = wav_path.to_string_lossy().to_string();
        // Same shape as App.tsx's handleLoadSampleAsInstrument.
        let escaped = path_str.replace('\\', "\\\\").replace('"', "\\\"");
        let mut session = three_note_session();
        session.tracks[0].instrument = format!(
            "file(\"{}\") -> adsr(0.0, 0.0, 1.0, 0.1)",
            escaped
        );

        let lace = session.to_lace().expect("emit");
        let parsed = Parser::parse(&lace);
        assert!(
            parsed.errors.is_empty(),
            "sample-instrument lace must parse: {:#?}\n{lace}",
            parsed.errors
        );

        let samples_out = render_to_samples(
            &lace,
            &RenderConfig {
                sample_rate: 44100.0,
                duration_seconds: 1.0,
                channels: 2,
                rng_seed: None,
            },
        )
        .expect("render");
        let peak = samples_out.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        assert!(peak > 0.01, "sample instrument rendered silence: peak {peak}");

        let _ = std::fs::remove_file(&wav_path);
    }

    #[test]
    fn non_default_velocity_emits_attribute_and_parses() {
        let mut session = three_note_session();
        // Three notes: leave the first at the default 0.8 (→ no attribute),
        // make the second loud (1.0) and the third quiet (0.25).
        session.tracks[0].clips[0].notes[0].velocity = 0.8;
        session.tracks[0].clips[0].notes[1].velocity = 1.0;
        session.tracks[0].clips[0].notes[2].velocity = 0.25;
        let lace = session.to_lace().expect("emit");
        // C4 (default) has no attribute; E4 and G4 do. Durations use musical
        // notation now (Tier 2.3): a 1-beat note is a quarter note `:4`, a
        // 2-beat note is a half note `:2`. C4/E4 are 1-beat → `:4`, G4 is
        // 2-beat → `:2`.
        assert!(lace.contains("C4:4 "), "default-velocity note must be bare: {lace}");
        assert!(lace.contains("E4:4(velocity: 1.0)"), "loud note attr missing: {lace}");
        assert!(lace.contains("G4:2(velocity: 0.25)"), "quiet note attr missing: {lace}");
        let parsed = Parser::parse(&lace);
        assert!(parsed.errors.is_empty(), "parse errors: {:#?}\n{lace}", parsed.errors);
        let samples = render_to_samples(
            &lace,
            &RenderConfig { sample_rate: 44100.0, duration_seconds: 2.5, channels: 2, rng_seed: None, },
        )
        .expect("render");
        assert!(samples.iter().map(|s| s.abs()).fold(0.0_f32, f32::max) > 0.01);
    }

    #[test]
    fn note_attributes_emit_alongside_velocity_and_parse() {
        // Tier 1.2: a non-velocity per-note attribute (here `dirt`, as used in
        // examples/electronic/track.lace) must be emitted as part of the note's
        // `(…)` attribute list — combined with a non-default velocity in one
        // suffix — and must reparse.
        let mut session = three_note_session();
        session.tracks[0].clips[0].notes[0].attributes.insert("dirt".into(), 0.5);
        // Second note: a non-default velocity AND an attribute → one combined
        // suffix `(velocity: …, dirt: …)`.
        session.tracks[0].clips[0].notes[1].velocity = 1.0;
        session.tracks[0].clips[0].notes[1].attributes.insert("dirt".into(), 0.7);
        let lace = session.to_lace().expect("emit");
        // First note (default velocity 0.8) → only the dirt attribute.
        assert!(lace.contains("C4:4(dirt: 0.5)"), "note attribute missing: {lace}");
        // Second note → velocity first, then dirt, comma-separated.
        assert!(
            lace.contains("E4:4(velocity: 1.0, dirt: 0.7)"),
            "combined velocity+attribute suffix missing: {lace}"
        );
        let parsed = Parser::parse(&lace);
        assert!(parsed.errors.is_empty(), "parse errors: {:#?}\n{lace}", parsed.errors);
    }

    /// Lowering note velocity must actually lower that note's rendered peak —
    /// the whole point of PL-000018 being fixed.
    #[test]
    fn note_velocity_scales_rendered_amplitude() {
        let one_note = |vel: f32| Session {
            bpm: 120.0,
            time_signature: (4, 4),
            master_volume: 1.0,
            master_pan: 0.0,
            swing: 0.0,
            markers: vec![],
            title: None,
            author: None,
            notes: None,
            metronome_volume: 0.5,
            master_effects: vec![],
            loop_region: None,
            master_automation_view: None,
            master_fx_bypass: false,
            master_muted: false,
            imports: Vec::new(),
            preserved: Default::default(),
            instruments: Vec::new(),
            patterns: Vec::new(),
            tempo_changes: Vec::new(),
            effect_chains: Vec::new(),
            sections: Vec::new(),
            buses: Vec::new(),
            master_mix: Vec::new(),
            ducks: Vec::new(),
            graph_synths: Vec::new(),
            master_automation: std::collections::HashMap::new(),
            tracks: vec![Track {
                id: 1,
                name: "t".into(),
                instrument: "sine(@pitch)".into(),
                source_synth: None,
                muted: false,
                solo: false,
                volume: 1.0,
                pan: 0.0,
                transpose: 0,
                effects: vec![],
                collapsed: false,
                height: None,
                locked: false,
                is_group: false,
                group_id: None,
                automation: Default::default(),
                automation_view: None,
                delay_beats: 0.0,
                solo_defeat: false,
                fx_bypass: false,
                icon: None,
                drum_view: false,
                swing: None,
                effect_chain_id: None,
                sends: Vec::new(),
                macros: Vec::new(),
                notes: None,
                color: None,
                clips: vec![Clip {
                    canvas_y: None,
                    id: 1,
                    start_bars: 0.0,
                    length_bars: 1.0,
                    pattern_id: None,
                    loop_unit_beats: None,
                    name: None,
                    transpose: 0,
                    loop_clip: false,
                    fade_in_beats: 0.0,
                    fade_out_beats: 0.0,
                    gain: 1.0,
                    locked: false,
                    color: None,
                    muted: false,
                    notes: vec![Note { pitch: 69, start_beats: 0.0, length_beats: 1.0, velocity: vel, muted: false, attributes: std::collections::BTreeMap::new(), expression: None, }],
                    comment: None,
                    audio: None,
                }],
            }],
        };
        let cfg = RenderConfig { sample_rate: 44100.0, duration_seconds: 0.4, channels: 2, rng_seed: None, };
        let loud = render_to_samples(&one_note(1.0).to_lace().unwrap(), &cfg).expect("render loud");
        let quiet = render_to_samples(&one_note(0.25).to_lace().unwrap(), &cfg).expect("render quiet");
        let peak = |s: &[f32]| s.iter().map(|x| x.abs()).fold(0.0_f32, f32::max);
        let (pl, pq) = (peak(&loud), peak(&quiet));
        eprintln!("velocity peaks: loud(1.0)={pl}  quiet(0.25)={pq}");
        assert!(pl > 0.05, "loud render too quiet: {pl}");
        let ratio = pq / pl;
        assert!(
            (ratio - 0.25).abs() < 0.05,
            "velocity 0.25 vs 1.0 expected ~0.25 peak ratio, got {ratio}"
        );
    }

    fn assert_preset_renders(expr: &str) {
        let session = Session {
            bpm: 120.0,
            time_signature: (4, 4),
            master_volume: 1.0,
            master_pan: 0.0,
            swing: 0.0,
            markers: vec![],
            title: None,
            author: None,
            notes: None,
            metronome_volume: 0.5,
            master_effects: vec![],
            loop_region: None,
            master_automation_view: None,
            master_fx_bypass: false,
            master_muted: false,
            imports: Vec::new(),
            preserved: Default::default(),
            instruments: Vec::new(),
            patterns: Vec::new(),
            tempo_changes: Vec::new(),
            effect_chains: Vec::new(),
            sections: Vec::new(),
            buses: Vec::new(),
            master_mix: Vec::new(),
            ducks: Vec::new(),
            graph_synths: Vec::new(),
            master_automation: std::collections::HashMap::new(),
            tracks: vec![Track {
                id: 1,
                name: "test".into(),
                instrument: expr.to_string(),
                source_synth: None,
                muted: false,
                solo: false,
                volume: 1.0,
                pan: 0.0,
                transpose: 0,
                effects: vec![],
                collapsed: false,
                height: None,
                locked: false,
                is_group: false,
                group_id: None,
                automation: Default::default(),
                automation_view: None,
                delay_beats: 0.0,
                solo_defeat: false,
                fx_bypass: false,
                icon: None,
                drum_view: false,
                swing: None,
                effect_chain_id: None,
                sends: Vec::new(),
                macros: Vec::new(),
                notes: None,
                color: None,
                clips: vec![Clip {
                    canvas_y: None,
                    id: 1,
                    start_bars: 0.0,
                    length_bars: 1.0,
                    pattern_id: None,
                    loop_unit_beats: None,
                    name: None,
                    transpose: 0,
                    loop_clip: false,
                    fade_in_beats: 0.0,
                    fade_out_beats: 0.0,
                    gain: 1.0,
                    locked: false,
                    color: None,
                    muted: false,
                    notes: vec![Note {
                        pitch: 60,
                        start_beats: 0.0,
                        length_beats: 1.0,
                        velocity: 0.7,
                        muted: false,
                        attributes: std::collections::BTreeMap::new(),
                    expression: None,
                    }],
                    comment: None,
                    audio: None,
                }],
            }],
        };
        let lace = session
            .to_lace()
            .unwrap_or_else(|e| panic!("emit failed for `{expr}`: {e}"));
        let parse_result = Parser::parse(&lace);
        if !parse_result.errors.is_empty() {
            panic!(
                "parse failed for `{expr}`:\nerrors: {:#?}\nlace:\n{}",
                parse_result.errors, lace
            );
        }
        let samples = render_to_samples(
            &lace,
            &RenderConfig {
                sample_rate: 44100.0,
                duration_seconds: 1.5,
                channels: 2,
                rng_seed: None,
            },
        )
        .unwrap_or_else(|e| panic!("render failed for `{expr}`: {e}"));
        let max_abs = samples.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        assert!(max_abs > 0.001, "preset `{expr}` produced silence");
    }

    #[test]
    fn preset_bright_saw() {
        assert_preset_renders("saw(@pitch) -> lpf(2500, 0.3) -> adsr(0.005, 0.1, 0.6, 0.2)");
    }

    #[test]
    fn preset_sub_sine() {
        assert_preset_renders("sine(@pitch) -> adsr(0.01, 0.05, 1.0, 0.15)");
    }

    #[test]
    fn preset_soft_pad() {
        assert_preset_renders("sine(@pitch) -> adsr(0.5, 0.5, 0.7, 1.0) -> reverb(0.7, 0.5, 0.3)");
    }

    #[test]
    fn preset_square_pluck() {
        assert_preset_renders("square(@pitch) -> lpf(1500, 0.6) -> adsr(0.001, 0.15, 0.0, 0.1)");
    }

    #[test]
    fn preset_triangle_ep() {
        assert_preset_renders("triangle(@pitch) -> lpf(2000, 0.4) -> adsr(0.005, 0.5, 0.0, 0.4)");
    }

    // ── Sprint 561: the curated library exercises every synthesis family ──

    #[test]
    fn preset_fm_e_piano_ratio_tracked_modulator() {
        assert_preset_renders(
            "fm(sine(@pitch), sine(@pitch * 14), 120) -> adsr(0.002, 0.6, 0.15, 0.4)",
        );
    }

    #[test]
    fn preset_fm_bass() {
        assert_preset_renders(
            "fm(sine(@pitch), sine(@pitch), 350) -> lpf(1400, 0.3) -> adsr(0.005, 0.15, 0.7, 0.18)",
        );
    }

    #[test]
    fn preset_fm_growl_saw_carrier() {
        assert_preset_renders(
            "fm(saw(@pitch), sine(@pitch * 0.5), 800) -> lpf(1800, 0.5) -> adsr(0.01, 0.2, 0.7, 0.2)",
        );
    }

    #[test]
    fn preset_acid_bass_filter_envelope() {
        assert_preset_renders(
            "saw(@pitch) -> lpf_env(300, 2400, 0.8) -> drive(0.4) -> adsr(0.005, 0.18, 0.3, 0.12)",
        );
    }

    #[test]
    fn preset_velocity_tracked_filter() {
        assert_preset_renders(
            "triangle(@pitch) -> lpf_vel(1200, 2600, 0.3) -> adsr(0.01, 0.2, 0.6, 0.3)",
        );
    }

    #[test]
    fn preset_vocal_glottal_formant() {
        assert_preset_renders(
            "glottal(@pitch, 0.2, 0.6) -> formant(0.3, 0.0) -> adsr(0.3, 0.3, 0.8, 0.6) -> reverb(0.6, 0.4, 0.3)",
        );
    }

    #[test]
    fn preset_vocal_vowel_drift_lfo_morph() {
        assert_preset_renders(
            "glottal(@pitch, 0.15, 0.7) -> formant_mod(lfo(0.25hz), 0.35, 0.5) -> adsr(0.2, 0.3, 0.8, 0.5) -> reverb(0.5, 0.4, 0.25)",
        );
    }

    #[test]
    fn preset_noise_snare() {
        assert_preset_renders(
            "noise() -> bpf(1800, 0.5) -> drive(0.3) -> adsr(0.001, 0.14, 0.0, 0.03)",
        );
    }

    #[test]
    fn preset_noise_hat() {
        assert_preset_renders("noise() -> hpf(8000, 0.4) -> adsr(0.0005, 0.04, 0.0, 0.01)");
    }

    #[test]
    fn preset_supersaw_explicit_voices() {
        assert_preset_renders(
            "supersaw(@pitch, 7, 25, 0.7) -> lpf(3500, 0.3) -> adsr(0.01, 0.2, 0.6, 0.3) -> reverb(0.3, 0.3, 0.2)",
        );
    }

    #[test]
    fn preset_chime_pad_ms_depth_chorus() {
        assert_preset_renders("sine(@pitch) -> chorus(1.2, 6, 0.4) -> adsr(0.05, 0.8, 0.6, 1.0)");
    }

    /// Verify `|> volume(N)` track-level transform actually scales amplitude.
    #[test]
    fn track_volume_transform_scales_amplitude() {
        let make_lace = |gain_factor: f64| -> String {
            format!(
                "synth s {{ out = sine(@pitch) }}\n\
                 pattern p = {{ A4:1/4 }}\n\
                 track t {{ s plays p }}\n\
                 section main {{ t:1bars |> volume({}) }}\n\
                 song x {{ ctx tempo = 120\n  ctx time = 4/4\n  structure {{ main }}\n}}\n\
                 play(x)\n",
                gain_factor
            )
        };
        let cfg = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 0.5,
            channels: 2,
            rng_seed: None,
        };
        let full = render_to_samples(&make_lace(1.0), &cfg).expect("render full");
        let half = render_to_samples(&make_lace(0.5), &cfg).expect("render half");
        let peak_full = full.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        let peak_half = half.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        eprintln!("track volume: full peak {} vs half peak {}", peak_full, peak_half);
        assert!(peak_full > 0.05);
        let ratio = peak_half / peak_full;
        assert!(
            (ratio - 0.5).abs() < 0.05,
            "track volume expected ~0.5 ratio, got {}",
            ratio
        );
    }

    /// Verify `|> pan(p)` puts the signal in the L/R channels.
    /// p = -1.0 → fully left, p = +1.0 → fully right, 0 = center.
    #[test]
    fn track_pan_transform_distributes_channels() {
        let make_lace = |pan: f64| -> String {
            format!(
                "synth s {{ out = sine(@pitch) }}\n\
                 pattern p = {{ A4:1/4 }}\n\
                 track t {{ s plays p }}\n\
                 section main {{ t:1bars |> pan({}) }}\n\
                 song x {{ ctx tempo = 120\n  ctx time = 4/4\n  structure {{ main }}\n}}\n\
                 play(x)\n",
                pan
            )
        };
        let cfg = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 0.5,
            channels: 2,
            rng_seed: None,
        };
        let centre = render_to_samples(&make_lace(0.0), &cfg).expect("render center");
        let left = render_to_samples(&make_lace(-1.0), &cfg).expect("render left");

        // Stereo interleaved: even index = L, odd = R
        let (peak_l_left, peak_r_left) = left
            .chunks_exact(2)
            .fold((0.0_f32, 0.0_f32), |(l, r), c| {
                (l.max(c[0].abs()), r.max(c[1].abs()))
            });
        eprintln!("pan -1: L peak {}, R peak {}", peak_l_left, peak_r_left);
        assert!(centre.iter().any(|s| s.abs() > 0.01), "centre is silent");
        // When fully panned left, R should be substantially quieter than L
        assert!(
            peak_l_left > peak_r_left * 4.0 && peak_l_left > 0.05,
            "expected pan(-1) to favour L: L={} R={}",
            peak_l_left,
            peak_r_left
        );
    }

    #[test]
    fn track_effects_emit_after_the_voice_sum() {
        let mut session = three_note_session();
        session.tracks[0].instrument = "saw(@pitch)".into();
        session.tracks[0].effects = vec![
            EffectSpec { kind: "lpf".into(), params: vec![1200.0, 0.4], ..Default::default() },
            EffectSpec { kind: "drive".into(), params: vec![0.5], ..Default::default() },
        ];
        let lace = session.to_lace().expect("emit must succeed");
        assert!(
            lace.contains("out = saw(@pitch)\n"),
            "instrument-local chain changed:\n{lace}"
        );
        assert!(
            lace.contains("plays p_1 -> lpf(1200.0, 0.4) -> drive(0.5)"),
            "lace:\n{lace}"
        );
        let result = Parser::parse(&lace);
        assert!(result.errors.is_empty(), "parse errors: {:#?}", result.errors);
        let samples = render_to_samples(
            &lace,
            &RenderConfig {
                sample_rate: 44100.0,
                duration_seconds: 2.0,
                channels: 2,
                rng_seed: None,
            },
        )
        .expect("render must succeed");
        let max_abs = samples.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        assert!(max_abs > 0.01, "effect chain produced silence: peak {max_abs}");
    }

    #[test]
    fn shared_effect_chain_emits_inline_on_every_referencing_track() {
        // Tier 1.3: two tracks reference ONE shared EffectChain. The emitter
        // resolves the reference and emits the chain inline on each runtime
        // track (Lovelace has no shared-chain syntax — inline is the
        // lossless emission). The model holds one chain + two refs
        // (edit-once-update-all); the `.lace` text has the chain twice.
        let mut session = three_note_session();
        session.tracks[0].instrument = "saw(@pitch)".into();
        session.tracks[0].effects = vec![]; // own effects empty
        session.tracks[0].effect_chain_id = Some(7);
        // Second track: a clone of the first, different id/name, same chain ref.
        let mut t2 = session.tracks[0].clone();
        t2.id = 2;
        t2.name = "lead2".into();
        t2.instrument = "square(@pitch)".into();
        session.tracks.push(t2);
        session.effect_chains = vec![EffectChain {
            id: 7,
            source_name: Some("Reverb Bus".into()),
            effects: vec![
                EffectSpec { kind: "reverb".into(), params: vec![0.3, 0.5], ..Default::default() },
                EffectSpec { kind: "lpf".into(), params: vec![2000.0, 0.4], ..Default::default() },
            ],
        }];

        let lace = session.to_lace().expect("emit");
        // The synth bodies stay voice-local; the chain follows `plays`.
        assert!(
            lace.contains("out = saw(@pitch)\n"),
            "track 1 instrument changed:\n{lace}"
        );
        assert!(
            lace.contains("out = square(@pitch)\n"),
            "track 2 instrument changed:\n{lace}"
        );
        assert_eq!(
            lace.matches("plays p_1 -> reverb(0.3, 0.5) -> lpf(2000.0, 0.4)").count(),
            1,
            "chain not inline on track 1:\n{lace}"
        );
        assert_eq!(
            lace.matches("plays p_2 -> reverb(0.3, 0.5) -> lpf(2000.0, 0.4)").count(),
            1,
            "chain not inline on track 2:\n{lace}"
        );
        // The chain decl appears once in the MODEL (one EffectChain, two refs).
        assert_eq!(session.effect_chains.len(), 1, "one shared chain in the model");
        assert_eq!(
            session.tracks.iter().filter(|t| t.effect_chain_id == Some(7)).count(),
            2,
            "two tracks reference the shared chain"
        );
        let parsed = Parser::parse(&lace);
        assert!(parsed.errors.is_empty(), "emitted lace must parse: {:#?}\n{lace}", parsed.errors);
    }

    #[test]
    fn effect_chain_ref_takes_precedence_over_own_effects_and_dangling_falls_back() {
        // A track that references a chain ignores its own `effects`; a dangling
        // ref (no matching chain) falls back to the track's own effects so we
        // never silently drop the whole chain.
        let mut session = three_note_session();
        session.tracks[0].instrument = "saw(@pitch)".into();
        session.tracks[0].effects =
            vec![EffectSpec { kind: "drive".into(), params: vec![0.9], ..Default::default() }];
        session.tracks[0].effect_chain_id = Some(3);
        session.effect_chains = vec![EffectChain {
            id: 3,
            source_name: None,
            effects: vec![EffectSpec { kind: "lpf".into(), params: vec![800.0, 0.5], ..Default::default() }],
        }];
        let lace = session.to_lace().expect("emit");
        assert!(lace.contains("-> lpf(800.0, 0.5)"), "chain ref should win: {lace}");
        assert!(!lace.contains("drive("), "own effects must be ignored when a chain is referenced: {lace}");

        // Dangling reference → fall back to own effects.
        session.tracks[0].effect_chain_id = Some(999);
        let lace2 = session.to_lace().expect("emit");
        assert!(lace2.contains("-> drive(0.9)"), "dangling ref should fall back to own effects: {lace2}");
    }

    #[test]
    fn effect_param_automation_emits_a_line_envelope() {
        let mut session = three_note_session();
        session.tracks[0].instrument = "saw(@pitch)".into();
        // lpf(cutoff, resonance) with the cutoff (param 0) automated 8000→200
        // over two bars (8 beats @ 4/4).
        let mut pa = std::collections::HashMap::new();
        pa.insert(
            0usize,
            vec![AutoPoint { beat: 0.0, value: 8000.0, curve: CurveKind::Linear, }, AutoPoint { beat: 8.0, value: 200.0, curve: CurveKind::Linear, },],
        );
        session.tracks[0].effects = vec![EffectSpec {
            kind: "lpf".into(),
            params: vec![8000.0, 0.4],
            param_automation: pa,
            ..Default::default()
        }];
        let lace = session.to_lace().expect("emit");
        assert!(
            lace.contains("-> lpf(line { ") && lace.contains("8000") && lace.contains("200") && lace.contains("}, 0.4)"),
            "automated cutoff should emit a `line {{ … }}` envelope as the first arg:\n{lace}",
        );
        let parsed = Parser::parse(&lace);
        assert!(parsed.errors.is_empty(), "parse errors: {:#?}\n{lace}", parsed.errors);
        let samples = render_to_samples(
            &lace,
            &RenderConfig { sample_rate: 44100.0, duration_seconds: 2.0, channels: 2, rng_seed: None, },
        )
        .expect("render");
        assert!(samples.iter().map(|s| s.abs()).fold(0.0_f32, f32::max) > 0.01, "produced silence");
        // A curve with <2 points is ignored — the static value stays.
        session.tracks[0].effects[0].param_automation.insert(0, vec![AutoPoint { beat: 0.0, value: 8000.0, curve: CurveKind::Linear, }],);
        let lace2 = session.to_lace().expect("emit");
        assert!(lace2.contains("lpf(8000.0, 0.4)") && !lace2.contains("line {"), "single-point curve must not emit a line:\n{lace2}");
    }

    #[test]
    fn vibrato_automation_roundtrips_and_plays_at_session_tempo_and_meter() {
        let mut session = three_note_session();
        session.bpm = 60.0;
        session.time_signature = (3, 4);
        let track = &mut session.tracks[0];
        track.instrument = "sine(@pitch)".into();
        track.clips[0].length_bars = 2.0;
        track.clips[0].notes.truncate(1);
        track.clips[0].notes[0].pitch = 69;
        track.clips[0].notes[0].length_beats = 6.0;
        let mut param_automation = std::collections::HashMap::new();
        for (index, from, to) in [(0, 2.0, 8.0), (1, 0.0, 0.004), (2, 0.0, 1.0)] {
            param_automation.insert(index, vec![
                AutoPoint { beat: 0.0, value: from, curve: CurveKind::Step },
                AutoPoint { beat: 3.0, value: to, curve: CurveKind::Step },
            ]);
        }
        track.effects = vec![EffectSpec {
            kind: "vibrato".into(), params: vec![2.0, 0.004, 0.0],
            param_automation, ..Default::default()
        }];

        // The .lvld Session payload retains the editable curves and shape.
        let saved = serde_json::to_string(&session).unwrap();
        let restored: Session = serde_json::from_str(&saved).unwrap();
        assert_eq!(serde_json::to_value(&restored.tracks[0].effects).unwrap(),
            serde_json::to_value(&session.tracks[0].effects).unwrap());
        let lace = restored.to_lace().unwrap();
        let dir = std::env::temp_dir().join(format!("lovelace_vibrato_rt_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("vibrato.lace");
        std::fs::write(&path, &lace).unwrap();
        let imported = crate::lace_import::import_lace_file(&path).unwrap();
        assert_eq!(imported.bpm, 60.0);
        assert_eq!(imported.time_signature, (3, 4));
        assert_eq!(serde_json::to_value(&imported.tracks[0].effects[0].param_automation).unwrap(),
            serde_json::to_value(&session.tracks[0].effects[0].param_automation).unwrap());

        let config = RenderConfig { sample_rate: 44100.0, duration_seconds: 4.5, channels: 1, rng_seed: None };
        let mut dry_session = session.clone();
        dry_session.tracks[0].effects[0].param_automation.clear();
        let dry = render_to_samples(&dry_session.to_lace().unwrap(), &config).unwrap();
        for source in [lace, imported.to_lace().unwrap()] {
            let automated = render_to_samples(&source, &config).unwrap();
            for (start, end, wet) in [(2.2, 2.8, false), (3.2, 3.8, true)] {
                let start = (start * config.sample_rate) as usize;
                let end = (end * config.sample_rate) as usize;
                let difference = dry[start..end].iter().zip(&automated[start..end])
                    .map(|(a, b)| (a - b).abs() as f64).sum::<f64>() / (end - start) as f64;
                assert!(if wet { difference > 0.01 } else { difference < 0.00001 },
                    "one 3/4 bar at 60 BPM must switch at three seconds; wet={wet}, difference={difference}\n{source}");
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn motion_device_curves_survive_project_save_and_lace_roundtrip() {
        let mut session = three_note_session();
        session.tracks[0].instrument = "sine(@pitch)".into();
        session.tracks[0].effects = [
            ("vibrato", vec![2.0, 0.002, 0.3], vec![7.0, 0.005, 0.7]),
            ("tremolo", vec![2.0, 0.2, 0.3], vec![7.0, 0.6, 0.7]),
            ("lpf", vec![600.0, 0.2], vec![3000.0, 0.6]),
            ("drive", vec![0.2, 0.3], vec![0.7, 0.7]),
            ("delay", vec![0.053, 0.1, 0.3], vec![0.087, 0.4, 0.7]),
        ].into_iter().map(|(kind, from, to)| {
            let param_automation = from.iter().zip(&to).enumerate().map(|(index, (&from, &to))| {
                (index, vec![
                    AutoPoint { beat: 0.0, value: from, curve: CurveKind::Linear },
                    AutoPoint { beat: 4.0, value: to, curve: CurveKind::Linear },
                ])
            }).collect();
            EffectSpec { kind: kind.into(), params: from, param_automation, ..Default::default() }
        }).collect();

        let saved = serde_json::to_string(&session).unwrap();
        let restored: Session = serde_json::from_str(&saved).unwrap();
        let lace = restored.to_lace().unwrap();
        let dir = std::env::temp_dir().join(format!("lovelace_motion_rt_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("motion.lace");
        std::fs::write(&path, &lace).unwrap();
        let imported = crate::lace_import::import_lace_file(&path).unwrap();
        assert_eq!(serde_json::to_value(&imported.tracks[0].effects).unwrap(),
            serde_json::to_value(&session.tracks[0].effects).unwrap(),
            "every slot and breakpoint must survive save/load and Lace import");

        let config = RenderConfig { sample_rate: 44100.0, duration_seconds: 2.0, channels: 2, rng_seed: None };
        let original = render_to_samples(&lace, &config).unwrap();
        let roundtrip = render_to_samples(&imported.to_lace().unwrap(), &config).unwrap();
        assert!(original.iter().any(|sample| sample.abs() > 0.01));
        assert!(original.iter().zip(&roundtrip).all(|(a, b)| (a - b).abs() < 0.00001),
            "restored automation must produce the same audio");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// PL-000039: a track's FX rack must survive the DAW's own save → load. The
    /// emitter writes the rack as the tail of the synth body
    /// (`synth s_1 { out = saw(@pitch) -> lpf(…) -> drive(…) }`), and import used
    /// to read a rack only from a `track` decl's own chain — so a node-less graph
    /// body was preserved verbatim and `Track.effects` came back EMPTY. The sound
    /// still had the filter, the rack UI did not, and the next edit re-emitted
    /// without it. Both halves are asserted: the rack is back, and the instrument
    /// keeps only the generator (so nothing is emitted twice).
    #[test]
    fn track_fx_rack_survives_emit_import_emit() {
        let mut session = three_note_session();
        session.tracks[0].instrument = "saw(@pitch)".into();
        session.tracks[0].effects = vec![
            EffectSpec { kind: "lpf".into(), params: vec![1200.0, 0.4], ..Default::default() },
            EffectSpec { kind: "drive".into(), params: vec![0.5], ..Default::default() },
        ];
        let lace1 = session.to_lace().expect("emit1");

        let dir = std::env::temp_dir().join(format!("lovelace_rack_rt_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rack.lace");
        std::fs::write(&path, &lace1).unwrap();
        let back = crate::lace_import::import_lace_file(&path).expect("import");

        let t = &back.tracks[0];
        assert_eq!(
            t.effects.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(),
            vec!["lpf", "drive"],
            "the rack must come back in chain order, not vanish into the synth body:\n{lace1}",
        );
        assert_eq!(t.effects[0].params, vec![1200.0, 0.4]);
        assert_eq!(t.effects[1].params, vec![0.5]);
        assert_eq!(t.instrument, "saw(@pitch)", "instrument must keep only the generator");

        // Re-emit is unchanged — the rack is emitted from the model exactly once.
        let lace2 = back.to_lace().expect("emit2");
        assert_eq!(lace1, lace2, "rack must re-emit identically:\n=== 1 ===\n{lace1}\n=== 2 ===\n{lace2}");
        assert_eq!(
            lace2.matches("lpf(").count(),
            1,
            "the lifted rack must not be emitted twice:\n{lace2}",
        );

        // And the audio still has the filter after the round trip.
        let samples = render_to_samples(
            &lace2,
            &RenderConfig { sample_rate: 44100.0, duration_seconds: 2.0, channels: 2, rng_seed: None, },
        )
        .expect("render");
        assert!(samples.iter().map(|s| s.abs()).fold(0.0_f32, f32::max) > 0.01, "produced silence");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// PL-000035 + PL-000039 together: an *automated* rack param makes the whole
    /// DAW round trip — the case that originally proved the rack was being lost.
    #[test]
    fn automated_track_fx_rack_survives_emit_import_emit() {
        let mut session = three_note_session();
        session.tracks[0].instrument = "saw(@pitch)".into();
        let mut pa = std::collections::HashMap::new();
        pa.insert(
            0usize,
            vec![
                AutoPoint { beat: 0.0, value: 8000.0, curve: CurveKind::Linear, },
                AutoPoint { beat: 8.0, value: 200.0, curve: CurveKind::Linear, },
            ],
        );
        session.tracks[0].effects = vec![EffectSpec {
            kind: "lpf".into(),
            params: vec![8000.0, 0.4],
            param_automation: pa,
            ..Default::default()
        }];
        let lace1 = session.to_lace().expect("emit1");

        let dir = std::env::temp_dir().join(format!("lovelace_auto_rack_rt_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("auto_rack.lace");
        std::fs::write(&path, &lace1).unwrap();
        let back = crate::lace_import::import_lace_file(&path).expect("import");

        let fx = &back.tracks[0].effects[0];
        assert_eq!(fx.kind, "lpf");
        assert!((fx.params[1] - 0.4).abs() < 1e-9, "resonance must stay at index 1: {:?}", fx.params);
        let curve = fx.param_automation.get(&0).expect("cutoff automation must survive");
        assert_eq!(curve.len(), 2, "{curve:?}");
        // 8 beats @ 4/4 emits as `2.0bars` and must read back as 8 beats.
        assert!((curve[1].beat - 8.0).abs() < 1e-6 && (curve[1].value - 200.0).abs() < 1e-3, "{curve:?}");

        let lace2 = back.to_lace().expect("emit2");
        assert_eq!(lace1, lace2, "automated rack must re-emit identically:\n=== 1 ===\n{lace1}\n=== 2 ===\n{lace2}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// PL-000037: a send gain set in the DAW must survive emit → import, in the
    /// model and not just in the verbatim text. The emit → EDIT → emit leg is the
    /// one that used to lose it: while `modified` is false the send re-emits from
    /// its verbatim `source`, which masked the dropped field entirely; the moment
    /// the send was edited, emit switched to synthesizing from fields and the
    /// gain — still `None` in the model — vanished for real.
    #[test]
    fn the_omitted_velocity_is_the_one_the_importer_assumes() {
        // The emitter drops `(velocity: …)` when a note sits at the default;
        // the importer fills it back in. If those two defaults ever disagree,
        // every note in every song shifts velocity on a round trip.
        let mut s = three_note_session();
        for n in s.tracks[0].clips[0].notes.iter_mut() {
            n.velocity = DEFAULT_VELOCITY;
        }
        let lace = s.to_lace().expect("emit");
        assert!(!lace.contains("velocity:"), "default velocity must be omitted:\n{lace}");

        let dir = std::env::temp_dir().join(format!("lovelace_default_vel_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("vel.lace");
        std::fs::write(&path, &lace).unwrap();
        let back = crate::lace_import::import_lace_file(&path).expect("import");

        for n in &back.tracks[0].clips[0].notes {
            assert_eq!(n.velocity, DEFAULT_VELOCITY, "omitted velocity must import as the default");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sub_bass_notes_round_trip_through_octave_minus_one() {
        // MIDI 0–11 emit as `C-1` … `B-1`. The lexer used to require a single
        // digit octave, so a piano roll note down here produced source the
        // importer could not read back at all.
        let mut s = three_note_session();
        s.tracks[0].clips[0].notes = (0u8..12)
            .map(|pitch| Note {
                pitch,
                start_beats: pitch as f64 * 0.25,
                length_beats: 0.25,
                velocity: 0.8,
                muted: false,
                attributes: std::collections::BTreeMap::new(),
            expression: None,
            })
            .collect();
        s.tracks[0].clips[0].length_bars = 1.0;

        let lace = s.to_lace().expect("emit");
        assert!(lace.contains("C-1"), "MIDI 0 must emit as C-1:\n{lace}");

        let dir = std::env::temp_dir().join(format!("lovelace_octave_neg1_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sub.lace");
        std::fs::write(&path, &lace).unwrap();
        let back = crate::lace_import::import_lace_file(&path).expect("import");

        let pitches: Vec<u8> = back.tracks[0].clips[0].notes.iter().map(|n| n.pitch).collect();
        assert_eq!(pitches, (0u8..12).collect::<Vec<_>>(), "every sub-bass pitch must survive");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn send_gain_survives_emit_import_and_a_later_edit() {
        let mut s = three_note_session();
        s.buses = vec![Bus {
            id: 1,
            name: "fx_bus".into(),
            inputs: vec![1],
            effects: vec![EffectSpec { kind: "reverb".into(), params: vec![0.6, 0.5], ..Default::default() }],
            source: None,
            modified: false,
        }];
        s.tracks[0].sends = vec![Send {
            bus: "fx_bus".into(),
            gain_db: Some(-3.0),
            source: None,
            modified: false,
        }];
        let lace1 = s.to_lace().expect("emit1");
        assert!(lace1.contains("-3.0db"), "gain must be emitted:\n{lace1}");

        let dir = std::env::temp_dir().join(format!("lovelace_send_gain_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("send.lace");
        std::fs::write(&path, &lace1).unwrap();
        let mut back = crate::lace_import::import_lace_file(&path).expect("import");

        let send = back
            .tracks
            .iter()
            .flat_map(|t| t.sends.iter())
            .find(|s| s.bus == "fx_bus")
            .expect("send must survive");
        assert_eq!(send.gain_db, Some(-3.0), "gain must be in the MODEL, not just the text");

        // Now edit the send so emit synthesizes from fields instead of replaying
        // the verbatim source — the leg that used to silently drop the gain.
        for t in back.tracks.iter_mut() {
            for snd in t.sends.iter_mut() {
                snd.modified = true;
            }
        }
        let lace2 = back.to_lace().expect("emit2");
        assert!(
            lace2.contains("-3.0db"),
            "an edited send must keep its gain when synthesized from fields:\n{lace2}",
        );
        assert!(Parser::parse(&lace2).errors.is_empty(), "must reparse:\n{lace2}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn disabled_effects_are_skipped_in_the_chain() {
        let mut session = three_note_session();
        session.tracks[0].instrument = "saw(@pitch)".into();
        session.tracks[0].effects = vec![
            EffectSpec { kind: "lpf".into(), params: vec![1200.0, 0.4], ..Default::default() },
            EffectSpec { kind: "drive".into(), params: vec![0.5], enabled: false, ..Default::default() }, // bypassed
            EffectSpec { kind: "reverb".into(), params: vec![0.6, 0.5, 0.3], ..Default::default() },
        ];
        let lace = session.to_lace().expect("emit must succeed");
        assert!(
            lace.contains("plays p_1 -> lpf(1200.0, 0.4) -> reverb(0.6, 0.5, 0.3)"),
            "bypassed effect must not appear in the chain:\n{lace}"
        );
        assert!(!lace.contains("drive("), "drive was bypassed but still emitted:\n{lace}");
        let parsed = Parser::parse(&lace);
        assert!(parsed.errors.is_empty(), "parse errors: {:#?}", parsed.errors);
    }

    #[test]
    fn effect_spec_enabled_defaults_true_for_old_projects() {
        // A project file written before the `enabled` field existed.
        let fx: EffectSpec = serde_json::from_str(r#"{"kind":"lpf","params":[800.0,0.4]}"#)
            .expect("deserialize");
        assert!(fx.enabled, "missing `enabled` should default to true");
    }

    /// Every effect kind the frontend catalog offers must actually render when
    /// appended to a synth body. If this fails, drop the offending kind from
    /// `daw/src/effects.ts`.
    #[test]
    fn catalog_effect_kinds_render_in_a_chain() {
        let fx = |kind: &str, params: Vec<f64>| EffectSpec {
            kind: kind.into(),
            params,
            ..Default::default()
        };
        // One entry per `EFFECT_CATALOG` kind in `daw/src/effects.ts` (with its
        // default params) — keep these two lists in sync.
        let chain = vec![
            fx("lpf", vec![2000.0, 0.4, 12.0]),
            fx("hpf", vec![150.0, 0.3, 12.0]),
            fx("bpf", vec![1000.0, 0.5]),
            fx("ladder", vec![1200.0, 0.5]),
            fx("compress", vec![-20.0, 4.0, 0.01, 0.1, 0.0, 6.0, 0.0, 0.0, 1.0]),
            fx("multiband", vec![120.0, 1000.0, 6000.0, -20.0, -20.0, -22.0, -26.0, 1.5, 0.02, 0.2, 0.0, 6.0]),
            fx("limit", vec![-1.0, 0.05]),
            fx("clip", vec![-1.0, 0.2]),
            fx("width", vec![1.0]),
            fx("mono_below", vec![120.0]),
            fx("gain", vec![0.0]),
            fx("gate", vec![-36.0, 0.004, 0.08]),
            fx("transient", vec![0.5, 0.0, 1.0]),
            fx("eq", vec![120.0, 0.0, 8000.0, 0.0]),
            fx("eq_peak", vec![1000.0, 0.0, 1.0]),
            fx("equalizer", crate::equalizer::default_params()),
            fx("tilt", vec![0.0, 1200.0, 1.0]),
            fx("drive", vec![0.3]),
            fx("saturate", vec![0.4]),
            fx("exciter", vec![0.5, 4500.0, 1.0]),
            fx("wavefold", vec![2.0, 0.0, 1.0]),
            fx("bitcrush", vec![8.0, 4.0]),
            fx("chorus", vec![1.5, 0.5, 0.4]),
            fx("doubler", vec![0.022, 0.0035, 0.35, 0.5]),
            fx("tremolo", vec![4.0, 0.5, 1.0]),
            fx("vibrato", vec![5.0, 0.004, 1.0]),
            fx("flanger", vec![0.5, 0.7, 0.5]),
            fx("phaser", vec![0.5, 0.7, 4.0]),
            fx("delay", vec![0.25, 0.35, 0.3]),
            fx("reverb", vec![0.6, 0.5, 0.3]),
        ];
        for fx in &chain {
            let mut session = three_note_session();
            session.tracks[0].instrument = "saw(@pitch)".into();
            session.tracks[0].effects = vec![fx.clone()];
            let lace = session
                .to_lace()
                .unwrap_or_else(|e| panic!("emit failed for `{}`: {e}", fx.kind));
            let parsed = Parser::parse(&lace);
            assert!(
                parsed.errors.is_empty(),
                "parse failed for `{}`:\n{:#?}\n{lace}",
                fx.kind,
                parsed.errors
            );
            let samples = render_to_samples(
                &lace,
                &RenderConfig {
                    sample_rate: 44100.0,
                    duration_seconds: 1.5,
                    channels: 2,
                    rng_seed: None,
                },
            )
            .unwrap_or_else(|e| panic!("render failed for `{}`: {e}", fx.kind));
            let peak = samples.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
            assert!(peak > 0.001, "effect `{}` produced silence", fx.kind);
        }
    }

    fn effect(kind: &str, params: Vec<f64>) -> EffectSpec {
        EffectSpec { kind: kind.into(), params, ..Default::default() }
    }

    #[test]
    fn an_effect_saved_before_the_named_arguments_existed_emits_as_before() {
        assert_eq!(effect("compress", vec![-20.0, 4.0, 0.01, 0.1]).to_call(4.0), "compress(-20.0, 4.0, 0.01, 0.1)");
        assert_eq!(effect("lpf", vec![2000.0, 0.4]).to_call(4.0), "lpf(2000.0, 0.4)");
        assert_eq!(effect("limit", vec![-0.3, 0.05]).to_call(4.0), "limit(-0.3, 0.05)");
    }

    #[test]
    fn the_new_settings_emit_as_named_arguments() {
        let compress = effect("compress", vec![-18.0, 2.0, 0.03, 0.2, 1.5, 6.0, 1.0, 100.0, 0.8]);
        assert_eq!(
            compress.to_call(4.0),
            "compress(-18.0, 2.0, 0.03, 0.2, 1.5, knee: 6.0, detector: \"rms\", detector_hpf: 100.0, mix: 0.8)"
        );
        assert_eq!(effect("hpf", vec![180.0, 0.1, 24.0]).to_call(4.0), "hpf(180.0, 0.1, slope: 24.0)");
        assert_eq!(effect("gain", vec![-3.5]).to_call(4.0), "fader(-3.5db)");
        let multiband = effect("multiband", vec![150.0, 1200.0, 7000.0, -22.0, -21.0, -24.0, -26.0, 1.8, 0.02, 0.2, 1.0, 6.0]);
        assert_eq!(
            multiband.to_call(4.0),
            "multiband([150.0, 1200.0, 7000.0], threshold: [-22.0, -21.0, -24.0, -26.0], ratio: 1.8, attack: 0.02, release: 0.2, makeup: 1.0, knee: 6.0)"
        );
    }

    #[test]
    fn a_gain_curve_in_db_emits_as_a_curve_of_levels() {
        let mut gain = effect("gain", vec![0.0]);
        gain.param_automation.insert(0, vec![
            AutoPoint { beat: 0.0, value: 0.0, curve: CurveKind::Linear },
            AutoPoint { beat: 4.0, value: -6.0206, curve: CurveKind::Linear },
        ]);
        let call = gain.to_call(4.0);
        assert!(call.starts_with("fader(line {") && call.contains("1.0") && call.contains("0.5"), "{call}");
    }

    #[test]
    fn mastering_effects_survive_emit_and_import() {
        // The settings the demo song uses: a clipper on a track, a 24 dB
        // high-pass, and a master chain with a detector high-pass and a
        // true-peak limiter.
        let mut session = three_note_session();
        session.tracks[0].instrument = "saw(@pitch)".into();
        let chain = vec![
            effect("hpf", vec![180.0, 0.1, 24.0]),
            effect("clip", vec![-3.0, 0.3]),
            effect("compress", vec![-18.0, 2.0, 0.03, 0.2, 0.0, 6.0, 0.0, 100.0, 1.0]),
            effect("multiband", vec![150.0, 1200.0, 7000.0, -22.0, -21.0, -24.0, -26.0, 1.8, 0.02, 0.2, 1.0, 6.0]),
            effect("width", vec![0.8]),
            effect("mono_below", vec![100.0]),
            effect("gain", vec![-2.0]),
            effect("limit", vec![-1.0, 0.1]),
        ];
        session.tracks[0].effects = chain.clone();
        session.master_effects = vec![
            effect("compress", vec![-18.0, 2.0, 0.03, 0.2, 0.0, 6.0, 0.0, 100.0, 1.0]),
            effect("limit", vec![-1.0, 0.1]),
        ];
        let lace = session.to_lace().unwrap();
        assert!(lace.contains("detector_hpf: 100.0"), "{lace}");
        let samples = render_to_samples(&lace, &RenderConfig { sample_rate: 44100.0, duration_seconds: 1.0, channels: 2, rng_seed: None })
            .unwrap_or_else(|e| panic!("render failed: {e}\n{lace}"));
        assert!(samples.iter().any(|s| s.abs() > 0.001), "the chain is silent");

        let imported = crate::lace_import::import_lace_source(&lace, None).unwrap();
        let track = imported.tracks.iter().find(|t| !t.effects.is_empty()).expect("a track with effects");
        let got: Vec<(String, Vec<f64>)> = track.effects.iter().map(|e| (e.kind.clone(), e.params.clone())).collect();
        let want: Vec<(String, Vec<f64>)> = chain.iter().map(|e| (e.kind.clone(), e.params.clone())).collect();
        assert_eq!(got, want);
    }

    #[test]
    fn an_equalizer_survives_emit_and_import_with_every_band_and_curve() {
        let mut params = crate::equalizer::default_params();
        let mut set = |band: &str, field: &str, v: f64| params[crate::equalizer::param_of(band, field).unwrap()] = v;
        set("low_cut", "on", 1.0);
        set("low_cut", "freq", 38.5);
        set("low_cut", "slope", 48.0);
        set("low_cut", "res", 0.15);
        set("bell1", "freq", 350.0);
        set("bell1", "gain", -3.0);
        set("bell1", "q", 0.8);
        set("bell3", "on", 0.0);
        set("high_shelf", "gain", 2.5);
        set("high_shelf", "q", 0.5);
        set("high_cut", "freq", 15000.0);
        let mut eq = effect("equalizer", params);
        let gain = crate::equalizer::param_of("bell2", "gain").unwrap();
        eq.param_automation.insert(gain, vec![
            AutoPoint { beat: 0.0, value: 0.0, curve: CurveKind::Linear },
            AutoPoint { beat: 4.0, value: -6.0, curve: CurveKind::Linear },
        ]);
        let mut session = three_note_session();
        session.tracks[0].instrument = "saw(@pitch)".into();
        session.tracks[0].effects = vec![eq.clone()];
        session.master_effects = vec![eq.clone()];
        let lace = session.to_lace().unwrap();
        assert!(
            lace.contains("equalizer(low_cut: { freq: 38.5hz, res: 0.15, slope: 48 }, bell1: { freq: 350hz, gain: -3db, q: 0.8 }, bell2: { freq: 1000hz, gain: line {"),
            "{lace}"
        );
        let samples = render_to_samples(&lace, &RenderConfig { sample_rate: 44100.0, duration_seconds: 1.0, channels: 2, rng_seed: None })
            .unwrap_or_else(|e| panic!("render failed: {e}\n{lace}"));
        assert!(samples.iter().any(|s| s.abs() > 0.001), "the equalizer is silent");

        let imported = crate::lace_import::import_lace_source(&lace, None).unwrap();
        let track = imported.tracks.iter().find(|t| !t.effects.is_empty()).expect("a track with effects");
        let got = &track.effects[0];
        assert_eq!(got.kind, "equalizer");
        assert_eq!(got.params, eq.params);
        assert_eq!(serde_json::to_value(&got.param_automation).unwrap(), serde_json::to_value(&eq.param_automation).unwrap());
        // The importer keeps the master chain as written, so a second emit
        // writes the same master.
        assert_eq!(imported.to_lace().unwrap(), lace, "a second emit writes the same song");
    }

    #[test]
    fn a_named_argument_fills_the_settings_before_it_with_the_engine_defaults() {
        let mut session = three_note_session();
        session.tracks[0].instrument = "saw(@pitch)".into();
        session.tracks[0].effects = vec![effect("compress", vec![-20.0, 4.0]), effect("lpf", vec![800.0])];
        let lace = session
            .to_lace()
            .unwrap()
            .replace("compress(-20.0, 4.0)", "compress(ratio: 3, threshold: -12db, detector: \"rms\")")
            .replace("lpf(800.0)", "lpf(800, slope: 48)");
        assert!(lace.contains("detector: \"rms\""), "{lace}");
        let imported = crate::lace_import::import_lace_source(&lace, None).unwrap();
        let effects = &imported.tracks.iter().find(|t| !t.effects.is_empty()).expect("a track with effects").effects;
        assert_eq!(effects[0].kind, "compress");
        assert_eq!(effects[0].params, vec![-12.0, 3.0, 0.01, 0.1, 0.0, 6.0, 1.0]);
        assert_eq!(effects[1].params, vec![800.0, 0.0, 48.0]);
    }

    #[test]
    fn an_old_project_effect_loads_with_its_own_numbers() {
        let json = serde_json::json!({ "kind": "compress", "params": [-20.0, 4.0, 0.01, 0.1] });
        let loaded: EffectSpec = serde_json::from_value(json).unwrap();
        assert_eq!(loaded.params.len(), 4);
        assert_eq!(loaded.to_call(4.0), "compress(-20.0, 4.0, 0.01, 0.1)");
    }

    #[test]
    fn muted_clip_emits_a_rest_for_its_span() {
        // Two clips: bar 0 has a C4 quarter, bar 1 has an E4 quarter.
        let mut session = three_note_session();
        session.tracks[0].clips = vec![
            Clip {
                canvas_y: None,
                id: 1,
                start_bars: 0.0,
                length_bars: 1.0,
                pattern_id: None,
                loop_unit_beats: None,
                notes: vec![Note {
                    pitch: 60,
                    start_beats: 0.0,
                    length_beats: 1.0,
                    velocity: 0.8,
                    muted: false,
                    attributes: std::collections::BTreeMap::new(),
                    expression: None,
                }],
                name: None,
                transpose: 0,
                loop_clip: false,
                fade_in_beats: 0.0,
                fade_out_beats: 0.0,
                gain: 1.0,
                locked: false,
                color: None,
                muted: false,
                comment: None,
                audio: None,
            },
            Clip {
                canvas_y: None,
                id: 2,
                start_bars: 1.0,
                length_bars: 1.0,
                pattern_id: None,
                loop_unit_beats: None,
                notes: vec![Note {
                    pitch: 64,
                    start_beats: 0.0,
                    length_beats: 1.0,
                    velocity: 0.8,
                    muted: false,
                    attributes: std::collections::BTreeMap::new(),
                    expression: None,
                }],
                name: None,
                transpose: 0,
                loop_clip: false,
                fade_in_beats: 0.0,
                fade_out_beats: 0.0,
                gain: 1.0,
                locked: false,
                color: None,
                muted: true,
                comment: None,
                audio: None,
            },
        ];
        let lace = session.to_lace().expect("emit");
        assert!(lace.contains("C4"), "expected the unmuted clip's note: {lace}");
        assert!(!lace.contains("E4"), "muted clip's note must be skipped: {lace}");
        assert!(lace.contains("r:"), "muted span should be a rest: {lace}");
        let parsed = Parser::parse(&lace);
        assert!(parsed.errors.is_empty(), "parse errors: {:#?}", parsed.errors);
        // It must still render (the unmuted clip is audible).
        let samples = render_to_samples(
            &lace,
            &RenderConfig { sample_rate: 44100.0, duration_seconds: 4.5, channels: 2, rng_seed: None, },
        )
        .expect("render");
        assert!(samples.iter().map(|s| s.abs()).fold(0.0_f32, f32::max) > 0.01);
    }

    #[test]
    fn clip_name_round_trips_and_does_not_affect_emit() {
        let mut a = three_note_session();
        a.tracks[0].clips[0].name = Some("verse".into());
        let mut b = three_note_session(); // name = None
        assert_eq!(a.to_lace().unwrap(), b.to_lace().unwrap(), "name is metadata only");
        // serde round-trip via the project file path
        let json = serde_json::to_string(&a).unwrap();
        let back: Session = serde_json::from_str(&json).unwrap();
        assert_eq!(back.tracks[0].clips[0].name.as_deref(), Some("verse"));
        b.tracks[0].clips[0].name = None;
        let _ = &b;
    }

    #[test]
    fn metronome_emits_a_parseable_click_track() {
        let session = three_note_session(); // 1 bar, 4/4
        let plain = session.to_lace().expect("emit");
        let with_metro = session.to_lace_with_metronome().expect("emit metro");
        assert!(!plain.contains("t_metro"), "plain emit must not have a metronome");
        assert!(with_metro.contains("synth s_metro"), "metro synth missing");
        assert!(with_metro.contains("pattern p_metro"), "metro pattern missing");
        assert!(with_metro.contains("t_metro:1bars"), "metro not in section");
        // Accent on the downbeat, plain click on the others.
        assert!(with_metro.contains("C6:1/16"), "no accent click: {with_metro}");
        assert!(with_metro.contains("C5:1/16"), "no regular click: {with_metro}");
        let parsed = Parser::parse(&with_metro);
        assert!(parsed.errors.is_empty(), "parse errors: {:#?}\n{with_metro}", parsed.errors);
    }

    #[test]
    fn metronome_renders_audible() {
        let session = three_note_session();
        let lace = session.to_lace_with_metronome().expect("emit metro");
        let samples = render_to_samples(
            &lace,
            &RenderConfig {
                sample_rate: 44100.0,
                duration_seconds: 2.0,
                channels: 2,
                rng_seed: None,
            },
        )
        .expect("render must succeed");
        let peak = samples.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        assert!(peak > 0.01, "metronome render silent: peak {peak}");
    }

    #[test]
    fn metronome_pattern_body_accents_each_downbeat() {
        // 2 bars of 3/4 → 6 beats, accent at beats 0 and 3.
        let body = metronome_pattern_body(6, 3);
        let clicks: Vec<&str> = body.split(" >> ").filter(|s| s.starts_with('C')).collect();
        assert_eq!(clicks, vec!["C6:1/16", "C5:1/16", "C5:1/16", "C6:1/16", "C5:1/16", "C5:1/16"]);
    }

    #[test]
    fn no_effects_emits_bare_instrument() {
        let session = three_note_session(); // effects defaults to empty
        let lace = session.to_lace().expect("emit must succeed");
        assert!(lace.contains("out = saw(@pitch) -> lpf(1000, 0.5)"), "lace:\n{lace}");
        assert!(!lace.contains("-> lpf(1000, 0.5) ->"), "no trailing chain expected: {lace}");
    }

    #[test]
    fn master_volume_is_a_fader_after_the_mix() {
        let mut session = multi_track_session();
        session.master_volume = 0.5; // both tracks default to volume 1.0
        let lace = session.to_lace().expect("emit must succeed");
        // The master fader is one stage after the mix; the tracks stay at unity.
        assert!(lace.contains("master { mix -> fader(0.5) }"), "lace:\n{lace}");
        assert!(!lace.contains("t_1:1bars |>"), "lace:\n{lace}");
        let result = Parser::parse(&lace);
        assert!(result.errors.is_empty(), "parse errors: {:#?}", result.errors);

        // Render half vs unity and compare peaks.
        let cfg = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 0.5,
            channels: 2,
            rng_seed: None,
        };
        let mut unity = multi_track_session();
        unity.master_volume = 1.0;
        let full = render_to_samples(&unity.to_lace().unwrap(), &cfg).expect("render unity");
        let half = render_to_samples(&lace, &cfg).expect("render half");
        let peak_full = full.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        let peak_half = half.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        assert!(peak_full > 0.05, "unity render too quiet: {peak_full}");
        let ratio = peak_half / peak_full;
        assert!(
            (ratio - 0.5).abs() < 0.05,
            "master 0.5 expected ~half peak, got ratio {ratio}"
        );
    }

    #[test]
    fn track_transpose_emits_transform_and_shifts_pitch() {
        let mut session = three_note_session();
        session.tracks[0].transpose = 12; // up an octave
        let lace = session.to_lace().expect("emit");
        assert!(lace.contains("t_1:1bars |> transpose(12)"), "lace:\n{lace}");
        let parsed = Parser::parse(&lace);
        assert!(parsed.errors.is_empty(), "parse errors: {:#?}", parsed.errors);
        let cfg = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 1.0,
            channels: 2,
            rng_seed: None,
        };
        let plain = render_to_samples(&three_note_session().to_lace().unwrap(), &cfg).unwrap();
        let up = render_to_samples(&lace, &cfg).unwrap();
        // Both audible, and the transposed render has more high-frequency energy
        // (cheap proxy: average |sample[i] - sample[i-1]| rises when content is higher).
        let edge = |s: &[f32]| {
            s.windows(2).map(|w| (w[1] - w[0]).abs() as f64).sum::<f64>() / s.len() as f64
        };
        assert!(up.iter().any(|s| s.abs() > 0.01), "transposed render silent");
        assert!(
            edge(&up) > edge(&plain),
            "transpose(+12) should add high-frequency content: {} vs {}",
            edge(&up),
            edge(&plain)
        );
    }

    #[test]
    fn track_transpose_zero_emits_no_transform() {
        let session = three_note_session(); // transpose defaults to 0
        let lace = session.to_lace().expect("emit");
        assert!(!lace.contains("transpose("), "transpose(0) should emit nothing: {lace}");
    }

    #[test]
    fn clip_transpose_bakes_into_note_pitches() {
        // three_note_session's clip has C4/E4/G4 (60/64/67); +5 -> F4/A4/C5.
        let mut session = three_note_session();
        session.tracks[0].clips[0].transpose = 5;
        let lace = session.to_lace().expect("emit");
        assert!(lace.contains("F4") && lace.contains("A4") && lace.contains("C5"), "lace:\n{lace}");
        assert!(!lace.contains("C4"), "original pitch leaked through: {lace}");
        // Per-clip transpose is note data, not a runtime transform.
        assert!(!lace.contains("transpose("), "clip transpose must not emit |> transpose: {lace}");
        let parsed = Parser::parse(&lace);
        assert!(parsed.errors.is_empty(), "parse errors: {:#?}", parsed.errors);
        let cfg = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 1.0,
            channels: 2,
            rng_seed: None,
        };
        let out = render_to_samples(&lace, &cfg).unwrap();
        assert!(out.iter().any(|s| s.abs() > 0.01), "transposed clip render silent");
    }

    #[test]
    fn clip_transpose_clamps_to_midi_range() {
        // A note near the top, transposed past 127, should clamp rather than wrap.
        let mut session = three_note_session();
        session.tracks[0].clips[0].notes = vec![Note {
            pitch: 120,
            start_beats: 0.0,
            length_beats: 1.0,
            velocity: 0.8,
            muted: false,
            attributes: std::collections::BTreeMap::new(),
        expression: None,
        }];
        session.tracks[0].clips[0].transpose = 24;
        let lace = session.to_lace().expect("emit");
        // 120 + 24 = 144 -> clamped to 127 = G9.
        assert!(lace.contains("G9"), "expected clamped pitch G9: {lace}");
        let parsed = Parser::parse(&lace);
        assert!(parsed.errors.is_empty(), "parse errors: {:#?}", parsed.errors);
    }

    #[test]
    fn loop_clip_tiles_content_across_the_slot() {
        // three_note_session's clip has C4/E4/G4 over exactly one 4/4 bar.
        let mut session = three_note_session();
        session.tracks[0].clips[0].length_bars = 4.0;
        session.tracks[0].clips[0].loop_clip = true;
        let lace = session.to_lace().expect("emit");
        assert_eq!(
            lace.matches("C4").count(),
            4,
            "1-bar content in a 4-bar looped clip should repeat 4×: {lace}"
        );
        let parsed = Parser::parse(&lace);
        assert!(parsed.errors.is_empty(), "parse errors: {:#?}", parsed.errors);

        // Without the loop, the same 4-bar clip has the content once + a rest.
        let mut plain = session.clone();
        plain.tracks[0].clips[0].loop_clip = false;
        let plain_lace = plain.to_lace().expect("emit");
        assert_eq!(plain_lace.matches("C4").count(), 1, "no-loop should not repeat: {plain_lace}");

        // The looped render has audio in the second half of the song; the
        // plain one (1 bar of content, 3 of silence) does not.
        let cfg = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 8.0, // 4 bars at 120bpm
            channels: 2,
            rng_seed: None,
        };
        let energy_tail = |s: &[f32]| -> f64 {
            let half = s.len() / 2;
            s[half..].iter().map(|x| (*x as f64).abs()).sum()
        };
        let looped = render_to_samples(&lace, &cfg).unwrap();
        let plainr = render_to_samples(&plain_lace, &cfg).unwrap();
        assert!(
            energy_tail(&looped) > 10.0 * energy_tail(&plainr).max(1e-6),
            "looped clip should keep playing in the song's second half: {} vs {}",
            energy_tail(&looped),
            energy_tail(&plainr)
        );
    }

    #[test]
    fn swing_emits_transform_and_parses() {
        let mut session = three_note_session();
        session.swing = 0.5;
        let lace = session.to_lace().expect("emit");
        assert!(lace.contains("|> swing(0.5)"), "lace:\n{lace}");
        let parsed = Parser::parse(&lace);
        assert!(parsed.errors.is_empty(), "swing transform should parse: {:#?}", parsed.errors);
        let cfg = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 1.0,
            channels: 2,
            rng_seed: None,
        };
        let out = render_to_samples(&lace, &cfg).unwrap();
        assert!(out.iter().any(|s| s.abs() > 0.01), "swung render silent");
    }

    #[test]
    fn no_swing_emits_no_transform() {
        let session = three_note_session(); // swing defaults to 0
        let lace = session.to_lace().expect("emit");
        assert!(!lace.contains("swing("), "swing 0 should emit nothing: {lace}");
    }

    #[test]
    fn per_track_swing_overrides_global() {
        // Tier 1.4: `Track.swing = Some(n)` overrides the session global; `None`
        // inherits it. A track set to Some(0.0) explicitly emits no swing.
        let mut session = three_note_session();
        session.swing = 0.3; // global default
        session.tracks[0].swing = Some(0.6); // override
        let lace = session.to_lace().expect("emit");
        // The single track here should carry its own 0.6, not the global 0.3.
        assert!(lace.contains("|> swing(0.6)"), "per-track override missing: {lace}");
        assert!(!lace.contains("swing(0.3)"), "global should not leak when overridden: {lace}");
        assert!(Parser::parse(&lace).errors.is_empty(), "must parse");

        // None → inherit the global.
        session.tracks[0].swing = None;
        let lace2 = session.to_lace().expect("emit");
        assert!(lace2.contains("|> swing(0.3)"), "None should inherit global: {lace2}");

        // Some(0.0) → explicit straight, no transform.
        session.tracks[0].swing = Some(0.0);
        let lace3 = session.to_lace().expect("emit");
        assert!(!lace3.contains("swing("), "explicit Some(0.0) should emit nothing: {lace3}");
    }

    #[test]
    fn track_delay_shifts_note_starts() {
        // A track with `delay_beats = 0.5` should push every event 0.5 beats
        // later. A track with `delay_beats = -0.25` should pull events earlier
        // and clamp them at 0 if they'd go negative.
        let mut s = three_note_session();
        s.tracks[0].delay_beats = 0.5;
        let evs = track_note_events(&s.tracks[0], 4.0);
        // Each clip starts at bar 0 → original first note at beat 0; with
        // +0.5 delay it should now be at 0.5.
        assert!(evs.iter().any(|e| (e.start - 0.5).abs() < 1e-6), "events:\n{evs:?}");

        let mut s = three_note_session();
        s.tracks[0].delay_beats = -0.25;
        let evs = track_note_events(&s.tracks[0], 4.0);
        assert!(evs.iter().all(|e| e.start >= 0.0), "negative delay must clamp to 0: {evs:?}");
        // The first event should now be at 0 (was at 0; -0.25 clamps to 0).
        assert!(evs.iter().any(|e| e.start < 1e-6), "events:\n{evs:?}");
    }

    #[test]
    fn track_delay_zero_is_a_no_op_round_trip() {
        let s = three_note_session();
        let lace_before = s.to_lace().expect("emit");
        let mut s2 = three_note_session();
        s2.tracks[0].delay_beats = 0.0;
        assert_eq!(lace_before, s2.to_lace().expect("emit"));
    }

    #[test]
    fn fx_bypass_skips_the_whole_chain_at_emit() {
        let mut s = three_note_session();
        s.tracks[0].effects = vec![EffectSpec {
            kind: "reverb".into(),
            params: vec![0.5, 0.3, 0.5],
            ..Default::default()
        }];
        let with_fx = s.to_lace().expect("emit");
        assert!(with_fx.contains("reverb(0.5"), "expected reverb in chain: {with_fx}");
        s.tracks[0].fx_bypass = true;
        let bypassed = s.to_lace().expect("emit");
        assert!(!bypassed.contains("reverb("), "fx_bypass should skip the chain: {bypassed}");
    }

    #[test]
    fn solo_defeat_keeps_track_audible_when_others_soloed() {
        // multi_track_session emits both tracks in the section line (e.g.
        // 't_1:1bars + t_2:1bars'). Without a solo, both are present. When
        // track 1 is soloed and track 2 isn't, t_2 disappears. solo_defeat
        // on track 2 brings it back.
        let mut s = multi_track_session();
        s.tracks[0].solo = true;
        s.tracks[1].solo_defeat = false;
        let lace = s.to_lace().expect("emit");
        // Section participants are introduced as "tN:Mbars".
        let in_section = |lace: &str, prefix: &str| lace.contains(&format!("{prefix}:")) ;
        assert!(in_section(&lace, "t_1"), "t_1 should be present: {lace}");
        assert!(!in_section(&lace, "t_2"), "t_2 expected silenced: {lace}");

        s.tracks[1].solo_defeat = true;
        let lace2 = s.to_lace().expect("emit");
        assert!(in_section(&lace2, "t_1"), "t_1 still present: {lace2}");
        assert!(in_section(&lace2, "t_2"), "solo_defeat should keep t_2 audible: {lace2}");
    }

    #[test]
    fn clip_gain_scales_note_velocity() {
        let mut session = three_note_session();
        session.tracks[0].clips[0].gain = 0.5;
        let lace = session.to_lace().expect("emit");
        assert!(lace.contains("velocity: 0.4"), "expected scaled velocity:\n{lace}");
        let parsed = Parser::parse(&lace);
        assert!(parsed.errors.is_empty(), "parse errors: {:#?}", parsed.errors);
        let cfg = RenderConfig {
            sample_rate: 44100.0,
            duration_seconds: 1.0,
            channels: 2,
            rng_seed: None,
        };
        let peak = |s: &[f32]| s.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
        let full = render_to_samples(&three_note_session().to_lace().unwrap(), &cfg).unwrap();
        let half = render_to_samples(&lace, &cfg).unwrap();
        let ratio = peak(&half) / peak(&full).max(1e-6);
        assert!((ratio - 0.5).abs() < 0.08, "gain 0.5 should ~halve the peak, got {ratio}");
    }

    #[test]
    fn clip_gain_unity_emits_default_velocity() {
        let session = three_note_session(); // gain defaults to 1.0
        let lace = session.to_lace().expect("emit");
        assert!(!lace.contains("velocity:"), "unity gain should not emit velocity attrs: {lace}");
    }

    #[test]
    fn clip_fades_scale_note_velocities_at_onset() {
        // 8-beat clip (2 bars @ 4/4), a note every beat at velocity 0.8.
        let mut clip = Clip {
            canvas_y: None,
            id: 1,
            start_bars: 0.0,
            length_bars: 2.0,
            pattern_id: None,
            fade_in_beats: 2.0,
            fade_out_beats: 2.0,
            notes: (0..8)
                .map(|i| Note { pitch: 60, start_beats: i as f64, length_beats: 0.5, velocity: 0.8, muted: false, attributes: std::collections::BTreeMap::new(), expression: None, })
                .collect(),
            ..Default::default()
        };
        let vel: Vec<f32> = clip_note_events(&clip, 4.0).iter().map(|e| e.3).collect();
        assert_eq!(vel.len(), 8);
        assert!((vel[0] - 0.0).abs() < 1e-4, "onset at 0 should be silenced by the fade-in: {vel:?}");
        assert!((vel[1] - 0.4).abs() < 1e-4, "onset at 1 (half through a 2-beat fade-in): {vel:?}");
        assert!((vel[2] - 0.8).abs() < 1e-4, "onset at 2 is past the fade-in: {vel:?}");
        assert!((vel[6] - 0.8).abs() < 1e-4, "onset at 6 is just before the fade-out: {vel:?}");
        assert!((vel[7] - 0.4).abs() < 1e-4, "onset at 7 (1 beat from the end, 2-beat fade-out): {vel:?}");
        // Clearing the fades restores full velocity everywhere.
        clip.fade_in_beats = 0.0;
        clip.fade_out_beats = 0.0;
        assert!(
            clip_note_events(&clip, 4.0).iter().all(|e| (e.3 - 0.8).abs() < 1e-4),
            "no fades → all notes at their stored velocity",
        );
    }

    #[test]
    fn phrase_loop_unit_preserves_trailing_silence() {
        let clip = Clip {
            canvas_y: None,
            id: 1,
            length_bars: 4.0,
            loop_clip: true,
            loop_unit_beats: Some(8.0),
            notes: vec![Note {
                pitch: 60,
                start_beats: 0.0,
                length_beats: 1.0,
                velocity: 0.8,
                ..Default::default()
            }],
            ..Default::default()
        };
        let starts: Vec<f64> = clip_note_events(&clip, 4.0)
            .iter()
            .map(|event| event.0)
            .collect();
        assert_eq!(starts, vec![0.0, 8.0]);
        let attr_starts: Vec<f64> = clip_note_events_attr(&clip, 4.0)
            .iter()
            .map(|event| event.0)
            .collect();
        assert_eq!(attr_starts, vec![0.0, 8.0]);

        let legacy = Clip {
            loop_unit_beats: None,
            ..clip
        };
        let legacy_starts: Vec<f64> = clip_note_events(&legacy, 4.0)
            .iter()
            .map(|event| event.0)
            .collect();
        assert_eq!(legacy_starts, vec![0.0, 4.0, 8.0, 12.0]);
    }

    #[test]
    fn muted_notes_are_skipped_at_emit() {
        // three_note_session's clip is C4 / E4 / G4 (pitches 60 / 64 / 67).
        let mut session = three_note_session();
        session.tracks[0].clips[0].notes[1].muted = true; // mute the E4
        let lace = session.to_lace().expect("emit");
        assert!(lace.contains("C4") && lace.contains("G4"), "kept notes missing: {lace}");
        assert!(!lace.contains("E4"), "muted note leaked into the emitted pattern: {lace}");
        let parsed = Parser::parse(&lace);
        assert!(parsed.errors.is_empty(), "parse errors: {:#?}", parsed.errors);

        // Muting the only note leaves a valid (silent) pattern, not an emit error.
        let mut all_muted = three_note_session();
        for n in &mut all_muted.tracks[0].clips[0].notes {
            n.muted = true;
        }
        let lace = all_muted.to_lace().expect("a clip of muted notes should still emit");
        assert!(Parser::parse(&lace).errors.is_empty(), "all-muted clip should parse: {lace}");

        // `clip_note_events` (used by both the emitter and the MIDI exporter)
        // drops muted notes.
        let mut clip = three_note_session().tracks[0].clips[0].clone();
        clip.notes[0].muted = true;
        let events = clip_note_events(&clip, 4.0);
        assert_eq!(events.len(), 2, "expected 2 events after muting one of three notes");
        assert!(events.iter().all(|&(_, _, pitch, _)| pitch != 60), "muted C4 still present");
    }

    #[test]
    fn loop_clip_with_no_notes_is_harmless() {
        let mut session = three_note_session();
        session.tracks[0].clips[0].notes.clear();
        session.tracks[0].clips[0].length_bars = 4.0;
        session.tracks[0].clips[0].loop_clip = true;
        let lace = session.to_lace().expect("emit");
        let parsed = Parser::parse(&lace);
        assert!(parsed.errors.is_empty(), "parse errors: {:#?}", parsed.errors);
    }

    #[test]
    fn master_volume_unity_emits_no_extra_transform() {
        let session = multi_track_session(); // master_volume defaults to 1.0
        let lace = session.to_lace().expect("emit must succeed");
        assert!(!lace.contains("volume("), "unity master should not emit volume(): {lace}");
    }

    #[test]
    fn track_with_no_clips_emits_silent_rest() {
        let session = Session {
            bpm: 120.0,
            time_signature: (4, 4),
            master_volume: 1.0,
            master_pan: 0.0,
            swing: 0.0,
            markers: vec![],
            title: None,
            author: None,
            notes: None,
            metronome_volume: 0.5,
            master_effects: vec![],
            loop_region: None,
            master_automation_view: None,
            master_fx_bypass: false,
            master_muted: false,
            imports: Vec::new(),
            preserved: Default::default(),
            instruments: Vec::new(),
            patterns: Vec::new(),
            tempo_changes: Vec::new(),
            effect_chains: Vec::new(),
            sections: Vec::new(),
            buses: Vec::new(),
            master_mix: Vec::new(),
            ducks: Vec::new(),
            graph_synths: Vec::new(),
            master_automation: std::collections::HashMap::new(),
            tracks: vec![Track {
                id: 1,
                name: "empty".into(),
                instrument: "sine(@pitch)".into(),
                source_synth: None,
                muted: false,
                solo: false,
                volume: 1.0,
                pan: 0.0,
                transpose: 0,
                effects: vec![],
                collapsed: false,
                height: None,
                locked: false,
                is_group: false,
                group_id: None,
                automation: Default::default(),
                automation_view: None,
                delay_beats: 0.0,
                solo_defeat: false,
                fx_bypass: false,
                icon: None,
                drum_view: false,
                swing: None,
                effect_chain_id: None,
                sends: Vec::new(),
                macros: Vec::new(),
                notes: None,
                color: None,
                clips: vec![],
            }],
        };
        let lace = session.to_lace().expect("emit must succeed");
        let result = Parser::parse(&lace);
        assert!(result.errors.is_empty(), "parse errors: {:#?}", result.errors);
        assert!(lace.contains("pattern p_1"));
        // Rest spanning the 1-bar default song = 4 beats. Under musical
        // notation (Tier 2.3) a 4-beat rest is a whole-note rest `r:1`
        // (`:1` = a 1/1 note = 4 beats). The runtime reads it back as 4 beats.
        assert!(lace.contains("r:1"), "expected full-bar rest (r:1 = 4 beats), got: {lace}");
    }

    #[test]
    fn empty_clip_emits_rest() {
        let mut session = three_note_session();
        session.tracks[0].clips[0].notes.clear();
        let lace = session.to_lace().expect("emit must succeed");
        // 1-bar clip = 4 beats → a whole-note rest `r:1` under musical notation
        // (Tier 2.3): `:1` = a 1/1 note = 4 beats. The importer reads it back
        // as 4 beats, so the round trip preserves the full-bar silence.
        assert!(lace.contains("r:1"), "expected full-bar rest (r:1 = 4 beats), got: {}", lace);
        let result = Parser::parse(&lace);
        assert!(result.errors.is_empty(), "errors: {:#?}", result.errors);
    }

    /// `multi_track_session()` with track 1 wrapped in a new folder track
    /// (id 10), inserted ahead of it. Track 2 stays top-level.
    fn grouped_session() -> Session {
        let mut s = multi_track_session();
        s.tracks[0].group_id = Some(10);
        let mut g = s.tracks[0].clone();
        g.id = 10;
        g.name = "Group".into();
        g.instrument = String::new();
        g.clips = vec![];
        g.is_group = true;
        g.group_id = None;
        s.tracks.insert(0, g);
        s
    }

    #[test]
    fn folder_track_emits_no_audio_but_parses() {
        let lace = grouped_session().to_lace().expect("emit must succeed");
        assert!(!lace.contains("s_10"), "folder track must not emit a synth: {lace}");
        assert!(!lace.contains("t_10"), "folder track must not emit a track: {lace}");
        assert!(lace.contains("synth s_1"));
        assert!(lace.contains("synth s_2"));
        let result = Parser::parse(&lace);
        assert!(result.errors.is_empty(), "parse errors: {:#?}\n{lace}", result.errors);
    }

    #[test]
    fn muted_folder_silences_its_members_only() {
        let mut s = grouped_session();
        s.tracks[0].muted = true; // the folder
        let lace = s.to_lace().expect("emit must succeed");
        assert!(!lace.contains("t_1:"), "member of a muted folder should be silent: {lace}");
        assert!(lace.contains("t_2:"), "an ungrouped track should still play: {lace}");
        assert!(Parser::parse(&lace).errors.is_empty());
    }

    #[test]
    fn soloed_folder_plays_only_its_members() {
        let mut s = grouped_session();
        s.tracks[0].solo = true; // the folder
        let lace = s.to_lace().expect("emit must succeed");
        assert!(lace.contains("t_1:"), "member of a soloed folder should play: {lace}");
        assert!(!lace.contains("t_2:"), "ungrouped track should be muted by the folder solo: {lace}");
        assert!(Parser::parse(&lace).errors.is_empty());
    }

    #[test]
    fn folder_volume_multiplies_member_volume() {
        let mut s = grouped_session();
        s.tracks[0].volume = 0.5; // the folder
        s.tracks[1].volume = 0.5; // track 1, the member
        let lace = s.to_lace().expect("emit must succeed");
        assert!(lace.contains("fader(0.25)"), "0.5 * 0.5 should fold to 0.25: {lace}");
        assert!(Parser::parse(&lace).errors.is_empty());
    }

    #[test]
    fn volume_automation_emits_a_line_envelope() {
        let mut s = three_note_session();
        s.tracks[0].automation.insert(
            "volume".into(),
            vec![
                AutoPoint { beat: 0.0, value: 0.0, curve: CurveKind::Linear, },
                AutoPoint { beat: 4.0, value: 1.0, curve: CurveKind::Linear, },
                AutoPoint { beat: 8.0, value: 0.5, curve: CurveKind::Linear, },
            ],
        );
        let lace = s.to_lace().expect("emit must succeed");
        assert!(lace.contains("|> fader(line {"), "expected a line envelope: {lace}");
        assert!(lace.contains("1bars"), "expected a 1-bar breakpoint (4 beats / 4): {lace}");
        let result = Parser::parse(&lace);
        assert!(result.errors.is_empty(), "parse errors: {:#?}\n{lace}", result.errors);
    }

    #[test]
    fn pan_automation_overrides_static_pan() {
        let mut s = three_note_session();
        s.tracks[0].pan = -0.7; // should be ignored once a curve exists
        s.tracks[0].automation.insert(
            "pan".into(),
            vec![AutoPoint { beat: 0.0, value: -1.0, curve: CurveKind::Linear, }, AutoPoint { beat: 16.0, value: 1.0, curve: CurveKind::Linear, },],
        );
        let lace = s.to_lace().expect("emit must succeed");
        assert!(lace.contains("|> pan(line {"), "expected a pan line envelope: {lace}");
        assert!(!lace.contains("pan(-0.7)"), "static pan should be overridden: {lace}");
        assert!(Parser::parse(&lace).errors.is_empty());
    }

    #[test]
    fn one_point_automation_falls_back_to_static() {
        let mut s = three_note_session();
        s.tracks[0].volume = 0.5;
        s.tracks[0].automation.insert("volume".into(), vec![AutoPoint { beat: 2.0, value: 0.9, curve: CurveKind::Linear, }],);
        let lace = s.to_lace().expect("emit must succeed");
        assert!(!lace.contains("line {"), "a single point can't be interpolated: {lace}");
        assert!(lace.contains("fader(0.5)"), "should use the static value: {lace}");
    }

    // ---- Tier 2.4: curve shapes -------------------------------------------

    /// Default `CurveKind::Linear` on every point must emit the bare
    /// `line { … }` form, character-for-character what pre-Tier-2.4 code did.
    /// (`automation_curve_lace` is the single emit path; if this drifts, every
    /// golden/line test downstream breaks too.)
    #[test]
    fn all_linear_points_emit_identical_line_form() {
        let pts = vec![
            AutoPoint { beat: 0.0, value: 0.0, curve: CurveKind::Linear, },
            AutoPoint { beat: 4.0, value: 1.0, curve: CurveKind::Linear, },
            AutoPoint { beat: 8.0, value: 0.5, curve: CurveKind::Linear, },
        ];
        let env = automation_curve_lace(Some(&pts), 1.0, 4.0).unwrap();
        assert_eq!(env, "line { 0: 0.0, 1.0bars: 1.0, 2.0bars: 0.5 }", "Linear must stay byte-identical to the historic line form: {env}");
    }

    /// A non-linear segment must emit `curve(exponential) { … }` — the surface
    /// form the runtime honors (`EnvCurve::from_str("exponential")`) — parse
    /// cleanly, and render non-silent.
    #[test]
    fn exponential_curve_emits_and_renders() {
        let mut s = three_note_session();
        s.tracks[0].automation.insert(
            "volume".into(),
            vec![
                AutoPoint { beat: 0.0, value: 0.0, curve: CurveKind::Exponential, },
                AutoPoint { beat: 8.0, value: 1.0, curve: CurveKind::Exponential, },
            ],
        );
        let lace = s.to_lace().expect("emit must succeed");
        assert!(
            lace.contains("|> fader(curve(\"exponential\") {"),
            "non-linear volume automation must emit a curve(exponential) envelope:\n{lace}"
        );
        assert!(!lace.contains("fader(line {"), "exponential must NOT degrade to line: {lace}");
        let parsed = Parser::parse(&lace);
        assert!(parsed.errors.is_empty(), "curve(exponential) must parse: {:#?}\n{lace}", parsed.errors);
        let cfg = RenderConfig { sample_rate: 44100.0, duration_seconds: 1.0, channels: 2, rng_seed: None, };
        let out = render_to_samples(&lace, &cfg).unwrap();
        assert!(out.iter().any(|x| x.abs() > 0.01), "exponential-curve render silent:\n{lace}");
    }

    /// Same for a logarithmic curve (`EnvCurve::from_str("logarithmic")`).
    #[test]
    fn logarithmic_curve_emits_and_renders() {
        let mut s = three_note_session();
        s.tracks[0].automation.insert(
            "pan".into(),
            vec![
                AutoPoint { beat: 0.0, value: -1.0, curve: CurveKind::Logarithmic, },
                AutoPoint { beat: 8.0, value: 1.0, curve: CurveKind::Logarithmic, },
            ],
        );
        let lace = s.to_lace().expect("emit must succeed");
        assert!(
            lace.contains("|> pan(curve(\"logarithmic\") {"),
            "non-linear pan automation must emit a curve(logarithmic) envelope:\n{lace}"
        );
        let parsed = Parser::parse(&lace);
        assert!(parsed.errors.is_empty(), "curve(logarithmic) must parse: {:#?}\n{lace}", parsed.errors);
        let cfg = RenderConfig { sample_rate: 44100.0, duration_seconds: 1.0, channels: 2, rng_seed: None, };
        let out = render_to_samples(&lace, &cfg).unwrap();
        assert!(out.iter().any(|x| x.abs() > 0.01), "logarithmic-curve render silent:\n{lace}");
    }

    /// An effect-param curve carries its kind too (`EffectSpec::to_call`
    /// shares `automation_curve_lace`).
    #[test]
    fn effect_param_curve_emits_curve_form() {
        let mut s = three_note_session();
        let mut fx = EffectSpec { kind: "lpf".into(), params: vec![8000.0, 0.4], ..Default::default() };
        fx.param_automation.insert(
            0,
            vec![
                AutoPoint { beat: 0.0, value: 8000.0, curve: CurveKind::Exponential, },
                AutoPoint { beat: 8.0, value: 200.0, curve: CurveKind::Exponential, },
            ],
        );
        s.tracks[0].effects.push(fx);
        let lace = s.to_lace().expect("emit must succeed");
        assert!(
            lace.contains("lpf(curve(\"exponential\") {"),
            "effect-param curve must emit curve(exponential) as the first arg:\n{lace}"
        );
        assert!(Parser::parse(&lace).errors.is_empty(), "must parse: {lace}");
    }

    /// `.lvld` round-trip: a `CurveKind` survives serde, and an older blob with
    /// no `curve` field defaults to `Linear` (no serialization break).
    #[test]
    fn curve_kind_survives_lvld_serde_and_defaults_linear() {
        let p = AutoPoint { beat: 1.0, value: 0.5, curve: CurveKind::Exponential, };
        let json = serde_json::to_string(&p).unwrap();
        assert!(json.contains("\"curve\":\"exponential\""), "curve must serialize: {json}");
        let back: AutoPoint = serde_json::from_str(&json).unwrap();
        assert_eq!(back.curve, CurveKind::Exponential, "curve kind must round-trip through serde");

        // Legacy blob without the `curve` field → defaults to Linear.
        let legacy: AutoPoint = serde_json::from_str(r#"{"beat":2.0,"value":0.9}"#).unwrap();
        assert_eq!(legacy.curve, CurveKind::Linear, "older .lvld points must default to Linear");
    }

    /// Mixed point kinds: the runtime carries ONE easing per envelope, so the
    /// emitter picks the first non-Linear segment shape for the whole envelope.
    #[test]
    fn mixed_kinds_pick_first_non_linear_easing() {
        let pts = vec![
            AutoPoint { beat: 0.0, value: 0.0, curve: CurveKind::Linear, },
            AutoPoint { beat: 4.0, value: 1.0, curve: CurveKind::Logarithmic, },
            AutoPoint { beat: 8.0, value: 0.5, curve: CurveKind::Linear, },
        ];
        let env = automation_curve_lace(Some(&pts), 1.0, 4.0).unwrap();
        assert!(env.starts_with("curve(\"logarithmic\") {"), "first non-linear segment wins: {env}");
    }

    /// Step automation (Tier 2.4, sample-and-hold): must emit `curve("step")`,
    /// parse under the lovelace parser, and render non-silent. The runtime's
    /// `EnvCurve::from_str("step")` holds each value until the next breakpoint.
    #[test]
    fn step_curve_emits_and_renders() {
        let mut s = three_note_session();
        s.tracks[0].automation.insert(
            "volume".into(),
            vec![
                AutoPoint { beat: 0.0, value: 0.3, curve: CurveKind::Step, },
                AutoPoint { beat: 4.0, value: 0.9, curve: CurveKind::Step, },
                AutoPoint { beat: 8.0, value: 0.6, curve: CurveKind::Step, },
            ],
        );
        let lace = s.to_lace().expect("emit must succeed");
        assert!(
            lace.contains("|> fader(curve(\"step\") {"),
            "step automation must emit a curve(step) envelope:\n{lace}"
        );
        assert!(!lace.contains("fader(line {"), "step must NOT degrade to line: {lace}");
        let parsed = Parser::parse(&lace);
        assert!(parsed.errors.is_empty(), "curve(step) must parse: {:#?}\n{lace}", parsed.errors);
        let cfg = RenderConfig { sample_rate: 44100.0, duration_seconds: 1.0, channels: 2, rng_seed: None, };
        let out = render_to_samples(&lace, &cfg).unwrap();
        assert!(out.iter().any(|x| x.abs() > 0.01), "step-curve render silent:\n{lace}");
    }

    /// `.lvld` round-trip for Step: serde emits `"curve":"step"`, re-imports
    /// back to `CurveKind::Step`, and a legacy blob (no `curve` field) still
    /// defaults to `Linear` — no `.lvld` break.
    #[test]
    fn step_curve_kind_survives_lvld_serde() {
        let p = AutoPoint { beat: 1.0, value: 0.5, curve: CurveKind::Step, };
        let json = serde_json::to_string(&p).unwrap();
        assert!(json.contains("\"curve\":\"step\""), "step must serialize snake_case: {json}");
        let back: AutoPoint = serde_json::from_str(&json).unwrap();
        assert_eq!(back.curve, CurveKind::Step, "step kind must round-trip through serde");

        // Legacy blob without the `curve` field → defaults to Linear (no break).
        let legacy: AutoPoint = serde_json::from_str(r#"{"beat":2.0,"value":0.9}"#).unwrap();
        assert_eq!(legacy.curve, CurveKind::Linear, "older .lvld points must default to Linear");
    }

    #[test]
    fn an_audio_track_saved_with_the_volume_spelling_still_renders_silence() {
        let mut session = three_note_session();
        session.tracks.truncate(1);
        session.tracks[0].name = "Audio 1".into();
        session.tracks[0].instrument = "sine(@pitch) -> volume(0)".into();
        session.tracks[0].clips.clear();

        let lace = session.to_lace().expect("the track emits");
        let cfg = RenderConfig { sample_rate: 44_100.0, duration_seconds: 1.0, channels: 2, rng_seed: Some(23) };
        let output = render_to_samples(&lace, &cfg).expect("a project from an earlier version renders");
        assert!(output.iter().all(|sample| sample.abs() < 1e-8), "the empty audio track is silent");
    }

    #[test]
    fn empty_audio_capture_destination_emits_valid_silence() {
        let mut session = three_note_session();
        session.tracks.truncate(1);
        session.tracks[0].name = "Audio 1".into();
        session.tracks[0].instrument = SILENT_SOUND.into();
        session.tracks[0].clips.clear();

        let lace = session.to_lace().expect("empty capture track must emit");
        let parsed = Parser::parse(&lace);
        assert!(
            parsed.errors.is_empty(),
            "empty capture track must parse: {:#?}\n{lace}",
            parsed.errors
        );
        let cfg = RenderConfig {
            sample_rate: 44_100.0,
            duration_seconds: 1.0,
            channels: 2,
            rng_seed: Some(23),
        };
        let output = render_to_samples(&lace, &cfg).expect("empty capture track must render");
        assert!(
            output.iter().all(|sample| sample.abs() < 1e-8),
            "an empty armed destination must remain silent before a take"
        );
    }

    #[test]
    fn note_preview_session_uses_real_graph_synth_and_rack() {
        let mut session = three_note_session();
        let track_id = session.tracks[0].id;
        session.tracks[0].instrument = "sine(@pitch)".into();
        session.tracks[0].source_synth = Some("lead_graph".into());
        session.tracks[0].effects = vec![EffectSpec {
            kind: "drive".into(),
            params: vec![0.65],
            ..EffectSpec::default()
}];
        session.graph_synths.push(GraphSynth {
            name: "lead_graph".into(),
            nodes: vec![GraphNode {
                name: "osc".into(),
                value: "saw(@pitch)".into(),
            }],
            out: "osc -> lpf(1400hz, 0.45)".into(),
            modified: true,
            ..GraphSynth::default()
        });

        let preview = session
            .for_note_preview(track_id)
            .expect("isolate preview track");
        assert_eq!(
            preview
                .tracks
                .iter()
                .filter(|track| !track.is_group)
                .count(),
            1
        );
        assert_eq!(
            preview
                .tracks
                .iter()
                .find(|track| track.id == track_id)
                .unwrap()
                .clips[0]
                .notes
                .len(),
            1
        );
        let lace = preview.to_lace().expect("emit preview session");
        assert!(
            lace.contains("node osc = saw(@pitch)"),
            "real graph source missing:\n{lace}"
        );
        assert!(lace.contains("drive(0.65)"), "track rack missing:\n{lace}");

        let cfg = RenderConfig {
            sample_rate: 44_100.0,
            duration_seconds: 1.0,
            channels: 2,
            rng_seed: Some(19),
        };
        let mut engine = prepare_audio_engine(&lace, &cfg).expect("prepare exact preview graph");
        let templates = engine.capture_note_templates();
        assert_eq!(
            templates.len(),
            1,
            "preview must expose one unambiguous live target"
        );
        assert!(
            templates[0].track_id.is_some(),
            "preview target must retain runtime track identity"
        );
        engine.clear_timeline();
        let _handle = engine.note_on_now(62, 0.8, 0.0, templates[0]);
        let mut block = vec![0.0; 512];
        engine.process(&mut block);
        assert!(
            block.iter().any(|sample| sample.abs() > 1e-4),
            "live graph preview was silent"
        );
    }

    #[test]
    fn drum_kit_preview_prepares_every_visible_row_voice() {
        let mut session = three_note_session();
        session.tracks.truncate(1);
        let track_id = session.tracks[0].id;
        session.tracks[0].instrument = "drum_kit()".into();
        session.tracks[0].source_synth = None;
        session.tracks[0].effects.clear();
        session.tracks[0].drum_view = true;

        let preview = session
            .for_note_preview(track_id)
            .expect("isolate kit preview track");
        let pitches: Vec<u8> = preview.tracks[0].clips[0]
            .notes
            .iter()
            .map(|note| note.pitch)
            .collect();
        assert_eq!(pitches, [36, 38, 39, 42, 44, 45, 46, 47, 49, 50, 51]);

        let lace = preview.to_lace().expect("emit kit preview session");
        let cfg = RenderConfig {
            sample_rate: 44_100.0,
            duration_seconds: 1.0,
            channels: 2,
            rng_seed: Some(29),
        };
        let engine = prepare_audio_engine(&lace, &cfg).expect("prepare exact kit preview graph");
        let templates = engine.capture_note_templates();
        assert_eq!(templates.len(), pitches.len());
        for pitch in pitches {
            assert!(
                templates
                    .iter()
                    .any(|template| template.source_pitch == pitch),
                "kit row {pitch} must retain its live-preview recipe"
            );
        }
        assert_ne!(
            templates
                .iter()
                .find(|template| template.source_pitch == 36)
                .unwrap()
                .waveform,
            templates
                .iter()
                .find(|template| template.source_pitch == 38)
                .unwrap()
                .waveform,
            "kick and snare preview recipes must be audibly distinct"
        );
    }

    #[test]
    fn audio_preview_moves_one_real_region_to_zero_and_keeps_candidate_fx() {
        let dir = std::env::temp_dir().join(format!(
            "lovelace_audio_preview_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        write_test_wav(&dir.join("take.wav"), 440.0, 0.4);

        let mut session = three_note_session();
        session.tracks.truncate(1);
        let track_id = session.tracks[0].id;
        session.tracks[0].clips = vec![
            Clip {
                canvas_y: None,
                id: 30,
                start_bars: 5.0,
                length_bars: 3.0,
                audio: Some("file(\"take.wav\")".into()),
                ..Clip::default()
            },
            Clip {
                canvas_y: None,
                id: 31,
                start_bars: 9.0,
                length_bars: 1.0,
                audio: Some("file(\"take.wav\")".into()),
                ..Clip::default()
            },
        ];
        session.tracks[0].effects = vec![EffectSpec {
            kind: "drive".into(),
            params: vec![0.4],
            ..EffectSpec::default()
        }];

        let (preview, max_beats) = session
            .for_audio_preview(track_id)
            .expect("isolate audio preview");
        let clips = &preview.tracks[0].clips;
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0].id, 30);
        assert_eq!(clips[0].start_bars, 0.0);
        assert_eq!(max_beats, 8.0);
        assert_eq!(preview.tracks[0].effects[0].kind, "drive");
        assert_eq!(session.tracks[0].clips[0].start_bars, 5.0);

        let lace = preview.to_lace().expect("emit audio preview");
        assert!(lace.contains("|> drive(0.4)"), "candidate rack missing:\n{lace}");
        let cfg = RenderConfig {
            sample_rate: 44_100.0,
            duration_seconds: 1.0,
            channels: 2,
            rng_seed: Some(31),
        };
        let mut engine = lovelace::prepare_audio_engine_with_base(&lace, &dir, &cfg)
            .expect("prepare audio-region graph");
        assert_eq!(engine.prepared_oneshot_count(), 1);
        let mut output = vec![0.0; 1024];
        engine.process(&mut output);
        assert!(output.iter().any(|sample| sample.abs() > 1e-5));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn phrase_preview_resolves_sound_and_stale_audio_before_isolation() {
        let mut session = phrase_session();
        session.tracks[0].instrument = "saw(@pitch)".into();
        session.tracks[0].clips[0].audio = Some("file(\"missing-stale-cache.wav\")".into());
        session.tracks[0].clips[0].notes.clear();
        let (preview, _) = session.for_phrase_preview(session.tracks[0].id).unwrap();
        assert_eq!(preview.tracks[0].instrument, "sine(@pitch)");
        assert!(preview.tracks[0].clips[0].audio.is_none());
        assert_eq!(preview.tracks[0].clips[0].notes.len(), session.patterns[0].notes.len());
        let rendered = session.resolved_phrase_session();
        assert_eq!(preview.tracks[0].instrument, rendered.tracks[0].instrument);
        // Reverse the stale cache: canonical audio must choose audio isolation,
        // even if every placement's cache still looks like MIDI.
        session.tracks[0].clips[0].audio = None;
        session.patterns[0].audio = Some("file(\"canonical.wav\")".into());
        session.patterns[0].notes.clear();
        let (preview, _) = session.for_phrase_preview(session.tracks[0].id).unwrap();
        assert_eq!(preview.tracks[0].clips[0].audio.as_deref(), Some("file(\"canonical.wav\")"));
        assert!(preview.tracks[0].clips[0].notes.is_empty());
    }

    #[test]
    fn phrase_lowering_preserves_imported_nested_bus_and_bus_send_audio() {
        let source = r#"
            synth Lead { out = sine(@pitch) }
            pattern melody = { C4:1/1 }
            track t_1 { Lead plays melody }
            bus lane { inputs: [t_1] -> drive(0.5) }
            bus nested { inputs: [lane] -> lpf(900, 0.5) }
            bus auxiliary { inputs: [] -> hpf(300, 0.5) }
            send(lane, auxiliary, -6db)
            master { mix [nested: 0db, auxiliary: -3db] }
            section verse { t_1:1bars }
            song test_song { verse }
            play(test_song)
        "#;
        let mut session = crate::lace_import::import_lace_source(source, None).unwrap();
        let config = RenderConfig { sample_rate: 8000.0, duration_seconds: 0.5, channels: 2, rng_seed: Some(42) };
        let before = lovelace::render_to_samples_capped(&session.to_lace().unwrap(), &config).unwrap();
        assert!(before.iter().any(|value| value.abs() > 0.01));
        let mut unrelated = phrase_session();
        unrelated.tracks[0].id = 100;
        unrelated.tracks[0].muted = true;
        for pattern in &mut unrelated.patterns { pattern.id += 1000; }
        for clip in &mut unrelated.tracks[0].clips { clip.pattern_id = clip.pattern_id.map(|id| id + 1000); }
        session.tracks.push(unrelated.tracks.remove(0));
        session.patterns.extend(unrelated.patterns);
        session.instruments = unrelated.instruments;
        let emitted = session.to_lace().unwrap();
        let after = lovelace::render_to_samples_capped(&emitted, &config).unwrap();
        assert!(before.iter().zip(&after).all(|(a, b)| (a - b).abs() < 1e-6),
            "phrase lowering changed imported nested routing: {emitted}");
        // Route the original lane itself through a shared instrument sum. Its
        // original nested buses and bus-source send must still hear that sum.
        let clip = session.tracks[0].clips[0].clone();
        session.patterns.push(Pattern { id: 77, notes: clip.notes.clone(), length_beats: 4.0,
            instrument_id: Some(10), ..Default::default() });
        session.tracks[0].clips[0].pattern_id = Some(77);
        let mut silent = clip;
        silent.id = 999;
        silent.pattern_id = Some(1002);
        silent.muted = true;
        session.tracks[0].clips.push(silent);
        let emitted = session.to_lace().unwrap();
        let affected = lovelace::render_to_samples_capped(&emitted, &config).unwrap();
        assert!(before.iter().zip(&affected).all(|(a, b)| (a - b).abs() < 1e-6),
            "imported bus did not use the complete phrase lane: {emitted}");
        session.tempo_changes.push(TempoChange { bar: 1.0, bpm: 90.0, time_signature: None });
        let segmented = session.to_lace().unwrap();
        let samples = lovelace::render_to_samples_capped(&segmented, &config).unwrap();
        assert!(before.iter().zip(&samples).all(|(a, b)| (a - b).abs() < 1e-6),
            "segmented routing changed imported signal: {segmented}");
    }

    #[test]
    fn unrelated_phrase_preserves_unlinked_audio_strip_order() {
        let wav = std::env::temp_dir().join("lovelace_unlinked_strip_order.wav");
        let samples = (0..8000).flat_map(|index| {
            let sample = (index as f32 * 220.0 * std::f32::consts::TAU / 8000.0).sin() * 0.4;
            [sample, sample]
        }).collect::<Vec<_>>();
        lovelace::write_wav(&wav, &samples, 8000, 2).unwrap();
        let mut session = three_note_session();
        session.tracks[0].clips.truncate(1);
        session.tracks[0].clips[0].notes.clear();
        session.tracks[0].clips[0].audio = Some(format!("file(\"{}\")", wav.display()));
        session.tracks[0].volume = 0.25;
        session.tracks[0].effects = vec![EffectSpec { kind: "drive".into(), params: vec![0.5], ..Default::default() }];
        let config = RenderConfig { sample_rate: 8000.0, duration_seconds: 0.5, channels: 2, rng_seed: Some(42) };
        let before = lovelace::render_to_samples_capped(&session.to_lace().unwrap(), &config).unwrap();
        let mut other = phrase_session();
        other.tracks[0].id = 100;
        other.tracks[0].muted = true;
        session.tracks.push(other.tracks.remove(0));
        session.patterns = other.patterns;
        session.instruments = other.instruments;
        let after = lovelace::render_to_samples_capped(&session.to_lace().unwrap(), &config).unwrap();
        std::fs::remove_file(wav).ok();
        assert_eq!(before, after, "unrelated linked content must not move audio fader before inserts");
    }

    #[test]
    fn phrase_preview_preserves_rests_expression_and_long_phrase_content() {
        let mut session = three_note_session();
        let track_id = session.tracks[0].id;
        session.tracks[0].clips[0].length_bars = 6.0;
        session.tracks[0].clips[0].notes = (0..80)
            .map(|index| Note {
                pitch: 60,
                start_beats: 2.0 + index as f64 * 0.25,
                length_beats: 0.125,
                velocity: 0.7,
                attributes: [("vibrato_depth".into(), 0.4)].into_iter().collect(),
                ..Note::default()
            })
            .collect();
        let (preview, length) = session.for_phrase_preview(track_id).unwrap();
        let clip = &preview
            .tracks
            .iter()
            .find(|track| track.id == track_id)
            .unwrap()
            .clips[0];
        assert_eq!(length, 24.0);
        assert_eq!(clip.notes.len(), 80);
        assert_eq!(clip.notes[0].start_beats, 2.0);
        assert_eq!(clip.notes[0].attributes.get("vibrato_depth"), Some(&0.4));
        let source = preview.to_lace().unwrap();
        assert!(source.contains("vibrato_depth"));
        let config = lovelace::RenderConfig {
            sample_rate: 44_100.0,
            duration_seconds: 1.0,
            channels: 2,
            rng_seed: Some(7),
        };
        lovelace::prepare_audio_engine(&source, &config).unwrap();
    }

    #[test]
    fn note_preview_session_rejects_missing_group_and_audio_only_tracks() {
        let mut session = three_note_session();
        assert!(session.for_note_preview(u32::MAX).is_err());

        session.tracks[0].is_group = true;
        assert!(session.for_note_preview(session.tracks[0].id).is_err());

        session.tracks[0].is_group = false;
        session.tracks[0].clips[0].audio = Some("file(\"voice.wav\")".into());
        assert!(session.for_note_preview(session.tracks[0].id).is_err());
    }

    #[test]
    fn note_preview_keeps_named_chain_synths_on_the_generated_path() {
        let mut session = three_note_session();
        let track_id = session.tracks[0].id;
        session.tracks[0].source_synth = Some("named_lead".into());
        session.tracks[0].instrument = "square(@pitch)".into();
        session.tracks[0].effects = vec![EffectSpec {
            kind: "drive".into(),
            params: vec![0.4],
            ..EffectSpec::default()
        }];

        let preview = session
            .for_note_preview(track_id)
            .expect("named chain synth preview");
        let lace = preview.to_lace().expect("emit named chain synth preview");
        assert!(
            lace.contains("synth named_lead"),
            "named synth was not retained:\n{lace}"
        );
        assert!(
            lace.contains("named_lead plays p_1 -> drive(0.4)"),
            "rack was not retained:\n{lace}"
        );
    }
}
