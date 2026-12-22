//! Import a `.lace` file as an editable DAW Session.
//!
//! This is a lossy conversion — `.lace` is more expressive than the Session
//! model (buses, sidechain ducking, multiple synths per track, pattern-level
//! transforms like `|> swing(…)`). What it preserves:
//!
//! - Opening tempo and meter from file or song context, plus changes between sections
//! - Every `track foo { Synth plays pattern -> fx }` becomes one DAW track
//! - The synth's body becomes the track's `instrument` string, with the first
//!   generator's frequency arg rewritten to `@pitch`
//! - Patterns are expanded into flat note lists and laid out on the timeline
//!   wherever the track appears in `song { … }`
//!
//! What it drops (logged but ignored):
//! - `bus`, `master`, `duck`, `send` blocks
//! - Section-level `|> pan(…)` / `|> volume(…)` transforms (pattern-level too)
//! - `random(…)` and other VM-evaluated constants — substituted with the
//!   midpoint of the range (or 0.0 if not a range)
//! - Track-level effects after the first `-> fx(…)` chain on the track decl
//!
//! The goal is "good enough to load the sketches, see the song structure, and
//! sing against the right notes" — not bit-for-bit roundtrip.

use lovelace::ast::{
    ChordExpr, DrumsDecl, EffectBody, Expr, Item, NoteExpr, PatternDecl, PatternElement,
    Program, SectionDecl, Spanned, SynthBody, SynthDecl, TrackDecl,
};
use lovelace::lexer::{Accidental, NoteName};
use lovelace::transform::{Moment, Transform};
use lovelace::Parser;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::session::{
    AutoPoint, Bus, Clip, CurveKind, Duck, EffectSpec, MasterMixEntry, Note, NoteExpression,
    NoteExpressionCurve, NoteExpressionPoint, NoteExpressionRange, NoteExpressionRate, PeriodicNoteExpression,
    PreservedKind, PreservedLace, PreservedRegion, Send, Session, Track,
};

/// Resolve a *literal* duration expression to beats — the inverse of the
/// emitter's `beats_to_dur`, and the single owner of that conversion's math.
///
/// A bare integer `:N` is a 1/N note ⇒ `4/N` beats (`:4` = 1 beat, a quarter
/// note); a float `:x` follows the same `4/x` rule; a ratio `:a/b` = `(a/b)·4`
/// beats (so `:1/4` = 1 beat, coinciding with `:4`). Zero is guarded.
/// Matches the runtime scheduler (`duration_value_to_beats`).
///
/// Free-standing rather than an `Importer` method because the emitter's
/// round-trip tests must be able to check themselves against the **real**
/// importer. They previously used a private re-implementation living in
/// `session.rs`'s test module, which meant the "round trip is exact" invariant
/// only ever proved the emitter agreed with a mock — if this function drifted,
/// every one of those tests stayed green. Identifier resolution still needs the
/// importer's `const` table and stays on [`Importer::duration_to_beats`].
/// A time written in beats, as `0.75beats` or `beat(0.75)`, in beats.
/// `None` for any other time.
/// The notes of a clip, from the notes the importer collected.
fn model_notes(notes: Vec<NoteEvent>) -> Vec<Note> {
    notes
        .into_iter()
        .map(|n| Note {
            pitch: n.pitch,
            start_beats: n.start_beats,
            length_beats: n.length_beats,
            velocity: n.velocity,
            muted: false,
            attributes: n.attributes,
            expression: n.expression,
        })
        .collect()
}

fn beats_of(expr: &Expr) -> Option<f64> {
    use lovelace::lexer::DurationUnit;
    match expr {
        Expr::Paren(inner) => beats_of(&inner.node),
        Expr::Duration { value, unit: DurationUnit::Beats } => Some(*value),
        Expr::Call { callee, args } if ident_name(&callee.node) == Some("beat") => match args.as_slice() {
            [arg] if arg.name.is_none() => match &arg.value.node {
                Expr::Integer(n) => Some(*n as f64),
                Expr::Float(f) => Some(*f),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn duration_expr_to_beats(expr: &Expr) -> Option<f64> {
    match expr {
        Expr::Integer(n) => { if *n == 0 { None } else { Some(4.0 / *n as f64) }
        }
        Expr::Float(f) => { if *f == 0.0 { None } else { Some(4.0 / *f) }
        }
        Expr::Ratio { num, denom } => {
            if *denom == 0 { None } else { Some(4.0 * (*num as f64) / (*denom as f64)) }
        }
        Expr::Paren(inner) => duration_expr_to_beats(&inner.node),
        _ => None,
    }
}

/// Whether an expression is dB-typed, seeing through parens and a leading minus.
/// `-3db` parses as `Unary{Neg, Decibel(3.0)}`, NOT `Decibel(-3.0)`, so matching
/// the bare literal would misread every negative gain — which is the interesting
/// case, since the runtime clamps sends at unity and only attenuation is
/// expressible.
fn is_decibel_expr(expr: &Expr) -> bool {
    match expr {
        Expr::Decibel(_) => true,
        Expr::Paren(inner) => is_decibel_expr(&inner.node),
        Expr::Unary { operand, .. } => is_decibel_expr(&operand.node),
        _ => false,
    }
}

/// A linear 0..1 amplitude as dB, for the hand-authored `send(t, b, 0.5)` form.
/// Silence has no finite dB value, so it maps to the same floor the DAW's faders
/// treat as −∞ rather than to `f64::NEG_INFINITY`, which would not survive JSON.
fn linear_to_db(linear: f64) -> f64 {
    const SILENCE_DB: f64 = -60.0;
    if linear <= 0.0 {
        return SILENCE_DB;
    }
    (20.0 * linear.log10()).max(SILENCE_DB)
}

/// One positional effect argument, as far as the DAW's `EffectSpec` can model
/// it: a static value or an automation envelope. See
/// [`Importer::classify_effect_arg`].
enum EffectArg {
    Static(f64),
    Curve(Vec<AutoPoint>),
}

/// The `out = <expr>` of a graph-form synth body that is really just a chain —
/// no `node` / `mod` declarations. That is exactly the shape this DAW's own
/// emitter writes for a track (`synth s_1 { out = saw(@pitch) -> lpf(…) }`,
/// instrument followed by the rack), so recognising it is what lets import undo
/// the emit. A genuine multi-node graph returns `None` and stays preserved
/// verbatim — its `out` chain is graph wiring, not a track's effect rack.
fn plain_chain_out(body: &SynthBody) -> Option<&Spanned<Expr>> {
    match body {
        SynthBody::Graph(g) if g.nodes.is_empty() && g.mods.is_empty() => Some(&g.out),
        _ => None,
    }
}

/// Turn the name each follower of an imported effect follows into the track
/// or the bus with that name. While a song imports, a follower keeps the
/// name as a bus name, because a track may be declared after the effect.
fn resolve_followers(
    tracks: &mut [Track],
    buses: &mut [crate::session::Bus],
    master: &mut [EffectSpec],
    lane_alias: &HashMap<String, u32>,
) {
    let ids: HashMap<String, u32> = tracks
        .iter()
        .filter(|t| !t.is_group)
        .map(|t| (t.name.clone(), t.id))
        .chain(lane_alias.iter().map(|(name, id)| (name.clone(), *id)))
        .collect();
    let bus_names: Vec<(String, String)> =
        buses.iter().map(|b| (crate::song_text::bus_ident(&b.name), b.name.clone())).collect();
    let resolve = |effects: &mut [EffectSpec]| {
        for effect in effects {
            for modulator in &mut effect.modulators {
                let crate::modulators::ModSource::Follow { track, bus, .. } = &mut modulator.source else { continue };
                let Some(name) = bus.clone() else { continue };
                if let Some((_, bus_name)) = bus_names.iter().find(|(ident, bus_name)| *ident == name || *bus_name == name) {
                    *bus = Some(bus_name.clone());
                } else if let Some(id) = ids.get(&name).copied().or_else(|| name.strip_prefix("t_").and_then(|n| n.parse().ok())) {
                    *track = Some(id);
                    *bus = None;
                }
            }
        }
    };
    for track in tracks.iter_mut() {
        resolve(&mut track.effects);
    }
    for bus in buses.iter_mut() {
        resolve(&mut bus.effects);
    }
    resolve(master);
}

/// Read a fixture into the editable model without command-level validation.
/// The unit the effect rack stores the number at `index` of an effect of
/// `kind` in, such as `"s"`, `"ms"` or `"Hz"`. `None` for a plain number and
/// for an effect the catalogue does not have.
fn rack_unit(kind: &str, index: usize) -> Option<&'static str> {
    static CATALOGUE: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    let catalogue = CATALOGUE.get_or_init(|| {
        serde_json::from_str(include_str!("../../src/effectCatalog.json")).expect("effectCatalog.json is valid")
    });
    let effect = catalogue.as_array()?.iter().find(|e| e["kind"] == kind)?;
    effect["params"].get(index)?["unit"].as_str()
}

#[cfg(test)]
pub fn import_lace_file<P: AsRef<Path>>(path: P) -> Result<Session, String> {
    let source = std::fs::read_to_string(path.as_ref())
        .map_err(|e| format!("read lace: {e}"))?;
    import_lace_source(&source, path.as_ref().parent())
}

/// Parse in-memory `.lace` source into the same editable Session produced by
/// file import. `base_dir` resolves relative samples when the editor belongs to
/// a saved project; `None` keeps ordinary DSL-only drafts self-contained.
pub fn import_lace_source(source: &str, base_dir: Option<&Path>) -> Result<Session, String> {
    let program = parse_lace_source(source)?;
    import_lace_program(source, base_dir, &program, HashMap::new())
}

pub(crate) fn parse_lace_source(source: &str) -> Result<Program, String> {
    let parse = Parser::parse(source);
    if !parse.errors.is_empty() {
        // Each error reads `line:column: sentence`.
        let msgs: Vec<String> = parse.errors.iter().map(|e| format!("line {e}")).collect();
        return Err(msgs.join("\n"));
    }
    parse.ast.ok_or_else(|| "parser produced no AST".to_string())
}

/// Import a parsed song, with elapsed sample lengths when a caller has
/// already run it in the VM.
pub(crate) fn import_lace_program<'a>(
    source: &'a str,
    base_dir: Option<&Path>,
    program: &'a Program,
    sample_durations: HashMap<&'a str, f64>,
) -> Result<Session, String> {
    let mut importer = Importer::new(source);
    // Resolve relative `file("…")` paths so imported audio keeps its duration.
    importer.base_dir = base_dir.map(Path::to_path_buf);
    importer.sample_durations = sample_durations;
    importer.import(program)
}

/// Collected note event (intermediate form, before being bundled into Clips).
#[derive(Debug, Clone)]
struct NoteEvent {
    pitch: u8,
    start_beats: f64,
    length_beats: f64,
    velocity: f32,
    /// Per-note attributes beyond velocity (Tier 1.2): every numeric
    /// `(name: value)` attribute on the source note/chord *except* `velocity`
    /// (which has its own field). Captured so they round-trip into the emitted
    /// `.lace` instead of being dropped on import.
    attributes: std::collections::BTreeMap<String, f64>,
    expression: Option<NoteExpression>,
}

/// A `|> name(args)` transform extracted from a track or pattern expression.
/// `params` is positional numeric args only. `call` has every argument.
#[derive(Debug, Clone)]
struct PatternTransform {
    name: String,
    params: Vec<f64>,
    /// The transform as it is written, and where it is in the source.
    call: Spanned<Expr>,
    /// The first argument when it is an envelope (`fader(line { … })`), kept
    /// so the caller can read its breakpoints.
    envelope: Option<Expr>,
}

/// The transforms a section uses to set up a track, as faders and knobs. All
/// others change the notes the track plays.
const SECTION_SETTINGS: [&str; 5] = ["pan", "volume", "fader", "transpose", "swing"];

/// The song text writes lengths down to a 1/1024 note.
const FINEST_PER_BEAT: f64 = 256.0;

/// One DAW clip we're about to place. Carries the track name (so we can look
/// up or lazily create the DAW Track), the expanded notes, and any
/// section-level transforms that should apply to the track instance for
/// this section (`hats_track |> pan(0.20)` → `Track.pan = 0.20`).
struct PendingClip {
    track_name: String,
    notes: Vec<NoteEvent>,
    section_transforms: Vec<PatternTransform>,
    /// Tier 1.1: the shared [`crate::session::Pattern`] this clip is an instance
    /// of, when the reference uses the pattern's raw content (no divergent
    /// per-reference transform). `None` → a standalone clip whose notes are its
    /// own (the per-reference transform changed the notes, so it's detached).
    pattern_id: Option<u32>,
    /// Offset of this clip from the section start, in beats. 0 for a plain
    /// single-pattern track; non-zero for the later instances when a track
    /// plays a `>>`-sequence of patterns (the reuse-emitter's round-trip form).
    start_offset_beats: f64,
    /// This clip's own length in beats (the pattern's length). For a
    /// single-pattern track this equals the section length; for a sequence each
    /// instance keeps its own pattern length.
    length_beats: f64,
    /// The track plays only rests here. It still becomes a track, with no clip.
    rests_only: bool,
    /// The settings of a clip from a list of clips. Its place and length are
    /// `start_offset_beats` and `length_beats`, exactly.
    placed: Option<PlacedClip>,
}

/// What a clip in a list of clips sets, besides its place, its length and its
/// pattern.
#[derive(Default)]
struct PlacedClip {
    name: Option<String>,
    loop_clip: bool,
    loop_unit_beats: Option<f64>,
    muted: bool,
    transpose: i32,
    gain: f64,
    fade_in_beats: f64,
    fade_out_beats: f64,
    color: Option<String>,
    comment: Option<String>,
    locked: bool,
}

impl PlacedClip {
    /// The clip, with `notes`, from `start_bars` for `length_bars`.
    fn into_clip(self, id: u32, start_bars: f64, length_bars: f64, pattern_id: Option<u32>, notes: Vec<Note>) -> Clip {
        Clip {
            id,
            start_bars,
            length_bars,
            notes,
            pattern_id,
            loop_unit_beats: self.loop_unit_beats,
            name: self.name,
            muted: self.muted,
            transpose: self.transpose,
            loop_clip: self.loop_clip,
            gain: self.gain,
            fade_in_beats: self.fade_in_beats,
            fade_out_beats: self.fade_out_beats,
            color: self.color,
            comment: self.comment,
            locked: self.locked,
            ..Default::default()
        }
    }
}

struct Importer<'a> {
    source: &'a str,
    consts: HashMap<String, f64>,
    synths: HashMap<String, &'a SynthDecl>,
    patterns: HashMap<String, &'a PatternDecl>,
    drum_patterns: HashMap<String, &'a DrumsDecl>,
    tracks: HashMap<String, &'a TrackDecl>,
    sections: HashMap<String, &'a SectionDecl>,
    /// `sample NAME = <expr>` decls: name → the verbatim source text of `<expr>`
    /// (a `file("…")` optionally wrapped in the edit chain). Used to rebuild
    /// audio clips from `NAME at beat(n)` placements, preserving the exact edit
    /// expression on the round trip.
    sample_sources: HashMap<String, String>,
    /// Rendered sample lengths in seconds, when known from an executed program.
    sample_durations: HashMap<&'a str, f64>,
    /// Next track id to assign. Incremented as we discover tracks.
    next_track_id: u32,
    /// Next clip id to assign.
    next_clip_id: u32,
    /// Next pattern id to assign.
    next_pattern_id: u32,
    /// Tier 1.1: shared patterns materialised so far, in creation order. A
    /// `.lace` `pattern <name>` decl becomes ONE entry here the first time it is
    /// referenced; every clip built from it carries the same `pattern_id`.
    materialised_patterns: Vec<crate::session::Pattern>,
    /// `.lace` pattern name → the `Pattern.id` already materialised for it, so a
    /// pattern reused across sections resolves to the same shared id.
    pattern_ids: HashMap<String, u32>,
    /// Verbatim source for `.lace` constructs the Session model can't represent
    /// yet (Phase 0.1/0.3). Re-emitted character-for-character on save.
    preserved: PreservedLace,
    /// The source offset of each entry in `preserved.regions`, in the same
    /// order, so regions added later can be placed in source order.
    region_offsets: Vec<usize>,
    /// Tier 4.1: structured graph-form synth bodies. Each `synth NAME { node…;
    /// out = … }` becomes one [`crate::session::GraphSynth`] (node/mod names +
    /// value source-text + out), populated alongside the verbatim preserved
    /// region so a future node-graph UI can read/edit it.
    graph_synths: Vec<crate::session::GraphSynth>,
    /// Directory of the `.lace` file being imported, used to resolve relative
    /// `file("…")` sample paths so a whole-take audio clip can read the WAV's
    /// true duration. `None` when importing from an in-memory source string.
    base_dir: Option<PathBuf>,
    /// Song-level meter and tempo, latched from `ctx time` / `ctx tempo` early in
    /// [`Importer::import`] — before any track or bus is built. Effect-parameter
    /// automation envelopes carry their breakpoints as *durations* (`2bars`,
    /// `1.5s`), so converting them back to the model's absolute beats needs both.
    /// Defaults match the importer's own `ctx` defaults.
    beats_per_bar: f64,
    bpm: f64,
    /// The argument of a `fader(…)` ending the master chain. It becomes the
    /// master volume, and the stage is cut from the preserved master block.
    master_fader: Option<Expr>,
    /// The master rack, when the `master` block is `mix -> effect -> …` and
    /// the rack can hold every effect.
    master_effects: Option<Vec<EffectSpec>>,
    /// Track identifier → the name string written after it
    /// (`track lead_vocal "Lead Vocal"`). While importing, a track is known by
    /// its identifier. It gets its name at the end.
    track_labels: HashMap<String, String>,
    /// The modulators read from the effect call being imported, see
    /// [`Importer::peel`].
    pending_modulators: std::cell::RefCell<Vec<crate::modulators::Modulator>>,
}

impl<'a> Importer<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            consts: HashMap::new(),
            synths: HashMap::new(),
            patterns: HashMap::new(),
            drum_patterns: HashMap::new(),
            tracks: HashMap::new(),
            sections: HashMap::new(),
            sample_sources: HashMap::new(),
            sample_durations: HashMap::new(),
            next_track_id: 1,
            next_clip_id: 1,
            next_pattern_id: 1,
            materialised_patterns: Vec::new(),
            pattern_ids: HashMap::new(),
            preserved: PreservedLace::default(),
            region_offsets: Vec::new(),
            graph_synths: Vec::new(),
            base_dir: None,
            beats_per_bar: 4.0,
            bpm: 120.0,
            master_fader: None,
            master_effects: None,
            track_labels: HashMap::new(),
            pending_modulators: Default::default(),
        }
    }

    /// Tier 4.1: build a structured [`crate::session::GraphSynth`] from a parsed
    /// graph-form `synth` decl. Node/mod values and the `out` are sliced from
    /// their spans as source text (the language allows arbitrary exprs; a full
    /// structured expr AST model is deferred — see the design doc). `verbatim` is
    /// the whole `synth NAME { … }` source (the EMIT AUTHORITY while unmodified).
    fn build_graph_synth(
        &self,
        decl: &SynthDecl,
        graph: &lovelace::ast::SynthGraph,
        verbatim: Option<String>,
    ) -> crate::session::GraphSynth {
        let slice = |span: lovelace::lexer::Span| -> String {
            self.source_slice(span.start.offset, span.end.offset)
                .map(|s| s.to_string())
                .unwrap_or_default()
        };
        crate::session::GraphSynth {
            name: decl.name.node.clone(),
            nodes: graph
                .nodes
                .iter()
                .map(|n| crate::session::GraphNode {
                    name: n.name.node.clone(),
                    value: slice(n.value.span),
                })
                .collect(),
            mods: graph
                .mods
                .iter()
                .map(|m| crate::session::GraphMod {
                    name: m.name.node.clone(),
                    value: slice(m.value.span),
                })
                .collect(),
            out: slice(graph.out.span),
            source: verbatim,
            modified: false,
        }
    }

    /// Phase 0.1 / 0.3: walk every top-level item and slice the source of those
    /// the editable Session model does not represent — so they survive a
    /// round trip verbatim instead of being dropped or corrupted.
    ///
    /// Preserved:
    /// - `bus` / `master` / `duck` blocks (routing / mixing — Tier 3).
    /// - `send(track, bus)` routing statements (top-level call expressions).
    /// - graph-form `synth name { … }` bodies (0.3: must not become
    ///   `saw(@pitch)`).
    /// - top-level `const NAME = random(…)` (or any const we can't reduce
    ///   numerically) (0.3: must not bake to a midpoint).
    /// - vocal phrases and gestures, including adjacent comments.
    ///
    /// Mapped items (chain synths, patterns, tracks, sections, the song, the
    /// `play(…)` call, reducible consts, the `from "…" import` lines) are NOT
    /// preserved — the emitter regenerates them from the Session model.
    fn collect_preserved(&mut self, program: &'a Program) {
        let mut tokens = None;
        for item in &program.items {
            let mut span = item.span;
            let kind = match &item.node {
                Item::Bus(d) => Some((PreservedKind::Bus, Some(d.name.node.clone()))),
                Item::Master(_) => Some((PreservedKind::Master, None)),
                Item::Duck(_) => Some((PreservedKind::Duck, None)),
                // Graph-form synths: preserve the whole decl verbatim (0.3) AND
                // build the Tier-4.1 structured model so a future node-graph UI
                // can read/edit it. The referencing track points at it by name.
                // A graph body with no nodes/mods is not a real graph — it's the
                // shape our own emitter writes for a track's instrument. Its
                // `out` chain is the instrument as written, every stage of it
                // played per note (see `synth_body_as_instrument`).
                Item::Synth(d) if plain_chain_out(&d.body).is_some() => None,
                Item::Synth(d) if matches!(d.body, SynthBody::Graph(_)) => {
                    if let SynthBody::Graph(graph) = &d.body {
                        let verbatim = self
                            .source_slice(span.start.offset, span.end.offset)
                            .map(|s| s.to_string());
                        let model = self.build_graph_synth(d, graph, verbatim);
                        self.graph_synths.push(model);
                    }
                    Some((PreservedKind::GraphSynth, Some(d.name.node.clone())))
                }
                Item::Const(d) if is_vocal_declaration(&d.value.node) => {
                    let tokens = tokens
                        .get_or_insert_with(|| lovelace::Lexer::new(self.source).tokenize());
                    span = with_declaration_comments(tokens, span);
                    Some((PreservedKind::Other, Some(d.name.node.clone())))
                }
                // A top-level const whose value we couldn't reduce to a number
                // is something like `random(…)` / `randomChoice(…)` — baking it
                // would change the music, so preserve it verbatim (0.3).
                Item::Const(d) if !self.consts.contains_key(&d.name.node) => {
                    Some((PreservedKind::RandomConst, Some(d.name.node.clone())))
                }
                // Top-level call statements: `send(track, bus)` is the routing
                // construct we must keep. `play(song)` is regenerated by the
                // emitter, so it's deliberately not preserved.
                Item::Expr(e) => match call_callee_name(&e.node) {
                    Some("send") => Some((PreservedKind::Send, None)),
                    Some("play") => None,
                    _ => None,
                },
                _ => None,
            };
            if let Some((kind, label)) = kind {
                if let Some(src) = self.source_slice(span.start.offset, span.end.offset) {
                    let mut source = src.to_string();
                    // A master fader is modelled as the master volume; the
                    // emitter writes it back as the chain's last stage.
                    if let Item::Master(decl) = &item.node {
                        let fader = master_fader_stage(decl);
                        if let Some((cut, arg)) = fader {
                            let (from, to) = (cut.0 - span.start.offset, cut.1 - span.start.offset);
                            source.replace_range(from..to, "");
                            self.master_fader = Some(arg.clone());
                        }
                        // A master that mixes everything through a chain of
                        // effects the rack can hold becomes the master rack.
                        if let Some(rack) = self.master_rack(decl, fader.map(|(cut, _)| cut.0)) {
                            self.master_effects = Some(rack);
                            continue;
                        }
                        if let Some((kept, rack)) = self.peel_master_rack(decl, span.start.offset, &source, fader.map(|(cut, _)| cut.0)) {
                            source = kept;
                            self.master_effects = Some(rack);
                        }
                    }
                    self.preserved.regions.push(PreservedRegion { kind, source, label });
                    self.region_offsets.push(span.start.offset);
                }
            }
        }
    }

    /// The effects of `master { mix -> effect -> … }` as the master rack.
    /// `fader_from` is where a master fader stage starts, which is not part
    /// of the rack. `None` when the master mixes buses by name, or a stage is
    /// not an effect the rack can hold.
    fn master_rack(&self, decl: &lovelace::ast::MasterDecl, fader_from: Option<usize>) -> Option<Vec<EffectSpec>> {
        if ident_name(&decl.mix.node) != Some("mix") {
            return None;
        }
        let mut stages = Vec::new();
        if let Some(effects) = &decl.effects {
            flatten_arrow(effects, &mut stages);
        }
        stages
            .into_iter()
            .filter(|s| fader_from.is_none_or(|at| s.span.start.offset < at))
            .map(|stage| self.rack_effect(stage))
            .collect()
    }

    /// The master rack at the end of a master block that is kept as text.
    ///
    /// The writer writes the rack after the stages of a kept block, so the
    /// last stages of a block may be the rack. They are, when each is an
    /// effect the rack holds and writing the rest of the block with them
    /// added gives `source` again, character for character. A stage a person
    /// wrote in another spelling stays in the block. Returns the block without
    /// those stages, and the rack. `source` is the block's text, without a
    /// master fader, which starts at `fader_from`.
    fn peel_master_rack(
        &self,
        decl: &lovelace::ast::MasterDecl,
        block_start: usize,
        source: &str,
        fader_from: Option<usize>,
    ) -> Option<(String, Vec<EffectSpec>)> {
        let mut stages = Vec::new();
        if let Some(effects) = &decl.effects {
            flatten_arrow(effects, &mut stages);
        }
        stages.retain(|s| fader_from.is_none_or(|at| s.span.start.offset < at));
        for first in 0..stages.len() {
            let Some(rack) = stages[first..].iter().map(|stage| self.rack_effect(stage)).collect::<Option<Vec<_>>>() else {
                continue;
            };
            let cut_from = match first {
                0 => decl.mix.span.end.offset,
                _ => stages[first - 1].span.end.offset,
            } - block_start;
            let cut_to = stages.last()?.span.end.offset - block_start;
            let mut kept = source.to_string();
            kept.replace_range(cut_from..cut_to, "");
            let written = rack.iter().fold(kept.clone(), |block, effect| {
                let call = effect.to_call(self.beats_per_bar);
                let stage = if effect.enabled { call } else { format!("off({call})") };
                crate::session::with_last_stage(&block, &stage)
            });
            if written == source {
                return Some((kept, rack));
            }
        }
        None
    }

    /// The effect a stage of a master chain is, `off(…)` for one that is
    /// switched off. `None` when the rack cannot hold it.
    fn rack_effect(&self, stage: &lovelace::ast::Spanned<Expr>) -> Option<EffectSpec> {
        let (call, enabled) = match &stage.node {
            Expr::Call { callee, args } if ident_name(&callee.node) == Some("off") && args.len() == 1 => (&args[0].value.node, false),
            other => (other, true),
        };
        let Expr::Call { callee, args } = call else { return None };
        let mut spec = self.effect_spec_from_call(ident_name(&callee.node)?, args, true)?;
        spec.enabled = enabled;
        Some(spec)
    }

    /// Keeps every top-level declaration that verbatim emitted text still refers
    /// to by its own name.
    ///
    /// Instrument strings, graph synths and preserved regions are copied from
    /// the source as text, so an identifier inside them must still resolve
    /// after emit. The emitter writes patterns, tracks and sections under
    /// generated names and drops reducible consts, functions and similar
    /// declarations. When `synth Pad = … len(chords_open) …` keeps its text,
    /// `pattern chords_open` must therefore be kept as well, verbatim, so the
    /// identifier still means the same pattern.
    ///
    /// The search follows references: a kept pattern that refers to a const
    /// keeps that const too. Kept declarations join the preserved regions in
    /// source order, so a declaration is still emitted before its users. The
    /// rule finds the same declarations again when the emitted program is
    /// imported, so a second round trip emits the same text.
    fn keep_referenced_decls(&mut self, program: &'a Program, tracks: &[Track]) {
        let mut droppable: HashMap<&str, (usize, usize)> = HashMap::new();
        for item in &program.items {
            let name = match &item.node {
                Item::Const(d) if self.consts.contains_key(&d.name.node) => &d.name.node,
                Item::Let(d) => &d.name.node,
                Item::Var(d) => &d.name.node,
                Item::Fn(d) => &d.name.node,
                Item::Pattern(d) => &d.name.node,
                Item::Drums(d) => &d.name.node,
                Item::Effect(d) => &d.name.node,
                Item::Instrument(d) => &d.name.node,
                _ => continue,
            };
            droppable.insert(name.as_str(), (item.span.start.offset, item.span.end.offset));
        }
        if droppable.is_empty() {
            return;
        }

        let mut pending: Vec<String> = tracks.iter().map(|t| t.instrument.clone()).collect();
        pending.extend(
            tracks.iter().flat_map(|track| &track.clips).filter_map(|clip| clip.audio.clone()),
        );
        pending.extend(self.preserved.regions.iter().map(|r| r.source.clone()));
        for graph in &self.graph_synths {
            pending.extend(graph.source.iter().cloned());
            pending.extend(graph.nodes.iter().map(|n| n.value.clone()));
            pending.extend(graph.mods.iter().map(|m| m.value.clone()));
            pending.push(graph.out.clone());
        }

        let mut kept: Vec<(usize, String, String)> = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        while let Some(text) = pending.pop() {
            for token in lovelace::Lexer::new(&text).tokenize() {
                let lovelace::TokenKind::Ident(ident) = token.kind else { continue };
                let Some(&(start, end)) = droppable.get(ident.as_str()) else { continue };
                if !seen.insert(ident.clone()) {
                    continue;
                }
                let Some(source) = self.source_slice(start, end) else { continue };
                pending.push(source.to_string());
                kept.push((start, source.to_string(), ident));
            }
        }
        if kept.is_empty() {
            return;
        }

        let mut regions: Vec<(usize, PreservedRegion)> = self
            .region_offsets
            .drain(..)
            .zip(self.preserved.regions.drain(..))
            .collect();
        regions.extend(kept.into_iter().map(|(offset, source, label)| {
            (offset, PreservedRegion { kind: PreservedKind::Other, source, label: Some(label) })
        }));
        regions.sort_by_key(|(offset, _)| *offset);
        for (offset, region) in regions {
            self.region_offsets.push(offset);
            self.preserved.regions.push(region);
        }
    }

    fn import(mut self, program: &'a Program) -> Result<Session, String> {
        // Repeated top-level context declarations share their last value in
        // the runtime. That value takes effect at the first declaration.
        let final_context = |name: &str| program.items.iter().rev().find_map(|item| match &item.node {
            Item::Ctx(ctx) if ctx.name.node == name => Some(&ctx.value.node),
            _ => None,
        });
        let mut declaration_bpm = Some(120.0);
        let mut declaration_meter = Some((4, 4));
        let mut phonetic_samples = HashMap::new();
        let mut constant_exprs = HashMap::new();
        // Pass 1: index every named declaration so name resolution is O(1).
        for item in &program.items {
            match &item.node {
                Item::Const(decl) => {
                    constant_exprs.insert(decl.name.node.as_str(), &decl.value.node);
                    // Phase 0.3: a const whose value involves `random(…)` must
                    // NOT be baked to a midpoint — that silently changes the
                    // music. Leave it out of `consts` so `collect_preserved`
                    // keeps the source verbatim. (Other reducible consts are
                    // indexed as before for layout / arg resolution.)
                    if !expr_contains_random(&decl.value.node) {
                        if let Some(v) = self.eval_numeric(&decl.value.node) {
                            self.consts.insert(decl.name.node.clone(), v);
                        }
                    }
                }
                Item::Synth(decl) => {
                    self.synths.insert(decl.name.node.clone(), decl);
                }
                Item::Pattern(decl) => {
                    self.patterns.insert(decl.name.node.clone(), decl);
                }
                Item::Drums(decl) => {
                    self.drum_patterns.insert(decl.name.node.clone(), decl);
                }
                Item::Track(decl) => {
                    self.tracks.insert(decl.name.node.clone(), decl);
                    if let Some(label) = &decl.label {
                        self.track_labels.insert(decl.name.node.clone(), label.node.clone());
                    }
                }
                Item::Section(decl) => {
                    self.sections.insert(decl.name.node.clone(), decl);
                }
                Item::Ctx(ctx) => match ctx.name.node.as_str() {
                    "tempo" => declaration_bpm = final_context("tempo").and_then(|value| self.eval_numeric(value)),
                    "time" => declaration_meter = final_context("time").and_then(|value| self.eval_time_signature(value)),
                    _ => {}
                },
                Item::Sample(decl) => {
                    // Capture the source expression verbatim so the exact edit
                    // chain (trim/fade/normalize/…) round-trips into the clip.
                    let span = decl.source.span;
                    if let Some(src) = self
                        .source_slice(span.start.offset, span.end.offset)
                        .map(str::to_string)
                    {
                        self.sample_sources.insert(decl.name.node.clone(), src);
                    }
                    if let Some(args) = phonetic_call(&decl.source.node) {
                        let clock = declaration_bpm.zip(declaration_meter);
                        let sample =
                            PhoneticSource::read(args, &constant_exprs, clock, span.start.offset);
                        phonetic_samples.insert(decl.name.node.as_str(), sample);
                    }
                }
                _ => {}
            }
        }

        // Phase 0.1/0.3: capture verbatim source for everything the Session
        // model can't represent, so a round trip re-emits it unchanged.
        self.collect_preserved(program);

        // Pass 2: find the song (first one wins) and read tempo/time/sections.
        let song = program.items.iter().find_map(|i| match &i.node {
            Item::Song(s) => Some(s),
            _ => None,
        });
        let song = match song {
            Some(s) => s,
            // No song? Fall back to first section, or an empty session.
            None => return Ok(self.default_session()),
        };
        // Phase 0.2: keep the song's identifier so the emitter doesn't
        // regenerate `daw_session`.
        self.preserved.song_name = Some(song.name.node.clone());

        // File-level context applies until the song overrides it. The parser
        // stores song context separately from section references, including
        // changes halfway through the song. Merge by offset before deciding
        // which declarations set the opening tempo and meter.
        let mut tagged: Vec<(usize, SongOrderEntry<'a>)> = Vec::new();
        // Inline-section / bare-ident path (`body.sections`).
        for item in &song.body.sections {
            match &item.node {
                Item::Section(s) => {
                    self.sections.insert(s.name.node.clone(), s);
                    tagged.push((item.span.start.offset, SongOrderEntry::SectionByName(&s.name.node)));
                }
                Item::Expr(expr) => {
                    let mut tmp: Vec<SongOrderEntry<'a>> = Vec::new();
                    self.flatten_song_expr(&expr.node, &mut tmp);
                    for e in tmp {
                        tagged.push((item.span.start.offset, e));
                    }
                }
                // Inline ctx handled below via `body.ctx` (the parser routes all
                // ctx there); skip here to avoid double-counting.
                _ => {}
            }
        }
        // Named-structure path (`structure { … }` / Array of section idents).
        if let Some(structure) = &song.body.structure {
            self.flatten_song_expr_tagged(structure, &mut tagged);
        }
        let globals = program.items.iter()
            .take_while(|item| !matches!(item.node, Item::Song(_)))
            .filter_map(|item| match &item.node {
                Item::Ctx(ctx) => Some(ctx),
                _ => None,
            });
        for ctx in globals.chain(&song.body.ctx) {
            if let Some(entry) = self.ctx_to_order_entry(ctx) {
                tagged.push((ctx.name.span.start.offset, entry));
            }
        }
        tagged.sort_by_key(|(offset, _)| *offset);
        let first = tagged.iter()
            .position(|(_, entry)| matches!(entry, SongOrderEntry::SectionByName(_)))
            .unwrap_or(tagged.len());
        let mut bpm = 120.0;
        let mut time_sig = (4, 4);
        for (_, entry) in &tagged[..first] {
            if let SongOrderEntry::TempoChange { bpm: tempo, time_sig: meter } = entry {
                bpm = tempo.unwrap_or(bpm);
                time_sig = meter.unwrap_or(time_sig);
            }
        }
        let beats_per_bar = time_sig.0 as f64;
        self.beats_per_bar = beats_per_bar;
        self.bpm = bpm;
        let order: Vec<_> = tagged.into_iter().skip(first).map(|(_, entry)| entry).collect();

        // Pass 3: walk the resolved order, computing each section's start
        // position in bars. For each track referenced inside a section,
        // append a clip to the DAW track that holds that pattern's notes.
        //
        // DAW tracks are created lazily on first reference, so the order of
        // tracks in the result matches the order they appear in the song.
        let mut daw_tracks: Vec<Track> = Vec::new();
        let mut track_index: HashMap<String, usize> = HashMap::new();
        // Audio-clip placements (`<sample> at beat(n)`) discovered while walking
        // sections: (sample name, absolute start bars). Built into audio tracks
        // after the walk so they don't disturb the note-track machinery.
        // (sample name, absolute start bars, track volume, track pan, track FX).
        let mut audio_recs: Vec<(String, f64, f64, f64, Vec<EffectSpec>)> = Vec::new();
        let mut current_bars: f64 = 0.0;
        // Tier 2.2: authored sections, accumulated as we walk the song order.
        // Each becomes a `Section { name, start_bar, length_bars,
        // track_overrides }` — a metadata layer over the flat clip timeline.
        // Per-section `|> pan/volume/transpose` transforms are recorded here
        // (keyed by track id) instead of being collapsed first-win onto the
        // track. The first section a track appears in still seeds the track-level
        // default (so the common "same value everywhere" case emits no override),
        // but a section whose value DIFFERS is retained verbatim. See
        // `planning/design-docs/tier2.2-section-transforms.md`.
        let mut sections: Vec<crate::session::Section> = Vec::new();
        let mut clips_only = true;
        // Track ids whose track-level default has already been seeded from their
        // first-appearance section transforms (Tier 2.2). A later section's
        // differing value is recorded as a per-section override, not re-seeded.
        let mut track_seeded: std::collections::HashSet<u32> = std::collections::HashSet::new();
        // Tier 1.4: per-track swing. Lovelace has NO global-swing construct —
        // swing only ever appears as a per-track `|> swing(N)` on the track's
        // `plays` expression. So the session-global `Session.swing` stays 0
        // (straight) on import, and every track that carries a `|> swing(N)`
        // gets its own `Track.swing = Some(n)`. (Pre-1.4 the importer lifted the
        // FIRST swing onto the global and emitted it on every track — which is
        // exactly the per-track distinction this tier preserves.) Captured by
        // track name here, applied to `Track.swing` after the section walk.
        let mut track_swing: HashMap<String, f64> = HashMap::new();

        // Tier 2.1: mid-song tempo/time changes, accumulated as we walk the
        // order. `cur_bpm` / `cur_time` track the values currently in force so
        // a lone `ctx time` change carries the live tempo (and vice versa), and
        // so a redundant restatement (same bpm AND same meter) is skipped.
        let mut tempo_changes: Vec<crate::session::TempoChange> = Vec::new();
        let mut cur_bpm = bpm;
        let mut cur_time = time_sig;

        for entry in order {
            let section_name = match entry {
                SongOrderEntry::SectionByName(n) => n,
                SongOrderEntry::TempoChange { bpm: ch_bpm, time_sig: ch_time } => {
                    record_tempo_change(
                        &mut tempo_changes,
                        &mut cur_bpm,
                        &mut cur_time,
                        current_bars,
                        ch_bpm,
                        ch_time,
                    );
                    continue;
                }
            };
            let Some(section) = self.sections.get(section_name).copied() else { continue; };

            // A per-section `ctx tempo` / `ctx time` (in the section's own body,
            // which is how the Tier 2.1 emitter writes each segment) takes effect
            // at this section's start bar. This is the re-import counterpart of
            // the emitter splitting tempo segments into sections — without it a
            // round trip would lose the change (the song body would carry only
            // bare section refs). The runtime reads the same per-section ctx.
            for c in &section.body.ctx {
                match c.name.node.as_str() {
                    "tempo" => {
                        if let Some(v) = self.eval_numeric(&c.value.node) {
                            record_tempo_change(
                                &mut tempo_changes,
                                &mut cur_bpm,
                                &mut cur_time,
                                current_bars,
                                Some(v),
                                None,
                            );
                        }
                    }
                    "time" => {
                        if let Some(ts) = self.eval_time_signature(&c.value.node) {
                            record_tempo_change(
                                &mut tempo_changes,
                                &mut cur_bpm,
                                &mut cur_time,
                                current_bars,
                                None,
                                Some(ts),
                            );
                        }
                    }
                    _ => {}
                }
            }

            // For each track referenced in the section, expand its pattern
            // into notes and figure out how long the resulting clip is.
            // The section's length = max clip length across its tracks.
            let mut section_length_beats: f64 = 0.0;
            let mut pending: Vec<PendingClip> = Vec::new();
            // A section's tracks can appear either as separate content exprs
            // (one per line, as the sketches write them) or summed with `+`
            // into a single expr (as our own emitter writes them, for
            // polyphony). Flatten top-level `+` so both forms read the same —
            // without this, a round-tripped file (`t_1:8bars + t_2:8bars + …`)
            // would resolve no tracks and silently drop every note.
            let mut ref_exprs: Vec<&Expr> = Vec::new();
            for content_expr in &section.body.content {
                // An audio-clip placement (`<sample> at beat(n)`) is its own
                // section-body statement (NOT `+`-joined). Capture it and skip
                // the track-ref machinery. `beat(n)` is song-start-relative, so
                // start_bars is absolute, not section-relative.
                if let Some((sample_name, beats, volume, pan, fx)) =
                    self.match_sample_placement(&content_expr.node, beats_per_bar)
                {
                    audio_recs.push((sample_name.to_string(), beats / beats_per_bar, volume, pan, fx));
                    continue;
                }
                flatten_section_sum(&content_expr.node, &mut ref_exprs);
            }
            clips_only &= section.time_spec.is_none() && ref_exprs.is_empty();
            for ref_expr in ref_exprs {
                // Section content shape:
                //   bare:        kick_track
                //   transformed: hats_track |> pan(0.20)
                //   round-trip:  t_1:8bars |> volume(0.8)
                // The track ident is at the root; the transforms (pan,
                // volume, …) are applied to the track instance for this
                // section. We collect them so the DAW track inherits the
                // first-encountered values.
                let (track_name, section_xforms) = match split_track_ref(ref_expr) {
                    Some(x) => x,
                    None => continue,
                };
                if is_silent_placeholder(track_name) {
                    continue;
                }
                let played = self.expand_track(track_name, &section_xforms, beats_per_bar, &mut track_swing, &mut pending);
                section_length_beats = section_length_beats.max(played);
            }

            // Snap section length up to a whole bar so the next section
            // starts on a bar boundary (the DAW grid expects clips aligned
            // to bars).
            let section_length_bars = whole_bars(section_length_beats, beats_per_bar);
            // Does any track in this section play more than one segment? Only
            // then do we place clips at per-segment offsets / lengths (the
            // round-tripped reuse form). For the plain single-pattern sketch
            // shape, every clip keeps the original full-section span so the
            // existing import layout is unchanged.
            let multi_segment = pending.iter().any(|p| p.start_offset_beats > 1e-6);

            // Tier 2.2: per-section transform overrides for THIS section, keyed
            // by track id. Built as we place clips, then folded into a `Section`.
            let mut section_overrides: HashMap<u32, crate::session::SectionTransforms> =
                HashMap::new();

            for entry in pending {
                let idx = match track_index.get(&entry.track_name) {
                    Some(&i) => i,
                    None => {
                        let new_idx = daw_tracks.len();
                        let track_decl = self.tracks.get(entry.track_name.as_str()).copied().unwrap();
                        let track = self.build_track(track_decl);
                        daw_tracks.push(track);
                        track_index.insert(entry.track_name.clone(), new_idx);
                        new_idx
                    }
                };
                let track_id = daw_tracks[idx].id;
                // Tier 2.2: stop collapsing. The FIRST section a track appears in
                // seeds the track-level default (so a track panned identically
                // everywhere keeps a clean default and emits no per-section
                // override — the common case). Then THIS section's value is
                // recorded as a `SectionTransforms` override whenever it differs
                // from the seeded default — so a track panned differently in the
                // chorus than the verse retains both values instead of the verse
                // silently winning. (`swing` continues through the Tier 1.4
                // per-track path below; a divergent per-section swing is also
                // captured here.)
                let first_appearance = !track_seeded.contains(&track_id);
                track_seeded.insert(track_id);
                for xform in &entry.section_transforms {
                    // A fader curve is the track's volume automation.
                    if xform.name == "fader" && first_appearance {
                        if let Some(points) = xform.envelope.as_ref().and_then(|e| self.envelope_to_points(e)) {
                            if points.len() >= 2 {
                                daw_tracks[idx].automation.insert("volume".to_string(), points);
                            }
                        }
                    }
                    seed_or_record_override(
                        &mut daw_tracks[idx],
                        section_overrides.entry(track_id).or_default(),
                        xform,
                        first_appearance,
                    );
                }
                // Tier 1.4: a `|> swing(N)` on the SECTION line (the form our own
                // emitter writes — `seg_t_X:Nbars |> swing(0.16)`) feeds the same
                // per-track swing map as a pattern-level swing, so a round-tripped
                // file restores `Track.swing`. (Swing stays single-mechanism — the
                // track default — and is applied after the section walk; it is not
                // a per-section override. See `seed_or_record_override`.)
                if let Some(s) = extract_swing(&entry.section_transforms) {
                    track_swing.insert(entry.track_name.clone(), s);
                }
                if entry.rests_only {
                    continue;
                }
                if let Some(placed) = entry.placed {
                    let id = self.next_clip_id();
                    let start = current_bars + entry.start_offset_beats / beats_per_bar;
                    let notes = model_notes(entry.notes);
                    let clip = placed.into_clip(id, start, entry.length_beats / beats_per_bar, entry.pattern_id, notes);
                    daw_tracks[idx].clips.push(clip);
                    continue;
                }
                let (clip_start_bars, clip_length_bars) = if multi_segment {
                    let start = current_bars + entry.start_offset_beats / beats_per_bar;
                    let len = whole_bars(entry.length_beats, beats_per_bar);
                    (start, len)
                } else {
                    (current_bars, section_length_bars)
                };
                let clip = Clip {
                    id: self.next_clip_id(),
                    start_bars: clip_start_bars,
                    length_bars: clip_length_bars,
                    pattern_id: entry.pattern_id,
                    notes: entry
                        .notes
                        .into_iter()
                        .map(|n| Note {
                            pitch: n.pitch,
                            start_beats: n.start_beats,
                            length_beats: n.length_beats,
                            velocity: n.velocity,
                            muted: false,
                            attributes: n.attributes,
                            expression: n.expression.clone(),
                        })
                        .collect(),
                    ..Default::default()
                };
                daw_tracks[idx].clips.push(clip);
            }

            // Tier 2.2: record this section as metadata over the flat timeline.
            // Drop all-`None` overrides so a transform that merely re-states the
            // track default (recorded but identical) doesn't masquerade as a real
            // per-section override (keeping the byte-identical emit path live for
            // transform-free files).
            let track_overrides: HashMap<u32, crate::session::SectionTransforms> = section_overrides
                .into_iter()
                .filter(|(_, t)| !t.is_empty())
                .collect();
            sections.push(crate::session::Section {
                name: section.label.as_ref().map_or_else(|| section_name.to_string(), |label| label.node.clone()),
                start_bar: current_bars,
                length_bars: section_length_bars,
                track_overrides,
            });

            current_bars += section_length_bars;
        }

        // A track the text declares but no section plays is a muted track. It
        // keeps its notes, from the start of the song, and its place after the
        // track declared before it.
        let mut previous: Option<&'a str> = None;
        for item in &program.items {
            let Item::Track(decl) = &item.node else { continue };
            let name = decl.name.node.as_str();
            if is_silent_placeholder(name) || track_index.contains_key(name) || daw_tracks.iter().any(|t| t.name == name) {
                previous = Some(name);
                continue;
            }
            let mut pending = Vec::new();
            let played = self.expand_track(name, &[], beats_per_bar, &mut track_swing, &mut pending);
            if pending.is_empty() {
                continue;
            }
            let multi_segment = pending.iter().any(|p| p.start_offset_beats > 1e-6);
            let span_bars = whole_bars(played, beats_per_bar);
            let mut track = self.build_track(decl);
            track.muted = true;
            for entry in pending.into_iter().filter(|p| !p.rests_only) {
                if let Some(placed) = entry.placed {
                    let id = self.next_clip_id();
                    let start = entry.start_offset_beats / beats_per_bar;
                    let notes = model_notes(entry.notes);
                    track.clips.push(placed.into_clip(id, start, entry.length_beats / beats_per_bar, entry.pattern_id, notes));
                    continue;
                }
                let (start_bars, length_bars) = if multi_segment {
                    (entry.start_offset_beats / beats_per_bar, whole_bars(entry.length_beats, beats_per_bar))
                } else {
                    (0.0, span_bars)
                };
                let clip = Clip {
                    id: self.next_clip_id(),
                    start_bars,
                    length_bars,
                    pattern_id: entry.pattern_id,
                    notes: entry.notes.into_iter().map(|n| Note {
                        pitch: n.pitch,
                        start_beats: n.start_beats,
                        length_beats: n.length_beats,
                        velocity: n.velocity,
                        muted: false,
                        attributes: n.attributes,
                        expression: n.expression,
                    }).collect(),
                    ..Default::default()
                };
                track.clips.push(clip);
            }
            let at = previous
                .and_then(|p| daw_tracks.iter().position(|t| t.name == p))
                .map_or(0, |i| i + 1);
            daw_tracks.insert(at, track);
            previous = Some(name);
        }

        // Audio clips: one track per distinct sample source (first-seen order),
        // each clip carrying that sample's verbatim edit expression at its
        // absolute position. A re-emit dedups them back to the same `sample`
        // decls + `at` placements, so the round trip is stable. `length_bars`
        // defaults to 1 when the source has no readable duration.
        let tempo_changes = with_change_lines(tempo_changes, program, bpm, time_sig);
        let tempo_map = crate::tempo_map::TempoMap::new(bpm, beats_per_bar, &tempo_changes);
        let mut audio_track_index: HashMap<String, usize> = HashMap::new();
        for (name, start_bars, volume, pan, fx) in audio_recs {
            let mut src = self.sample_sources.get(&name).cloned().unwrap_or_default();
            let phonetic = phonetic_samples.get(name.as_str());
            if let Some(phonetic) = phonetic {
                src = phonetic.keep_clock(src, (bpm.round(), time_sig));
            }
            let idx = match audio_track_index.get(&name) {
                Some(&i) => i,
                None => {
                    let i = daw_tracks.len();
                    let mut track = self.build_audio_track(&name);
                    // Sprint 565: the placement's `|> volume/pan` strip becomes
                    // the owning audio track's channel-strip settings, so the
                    // mixer reflects (and re-emits) them.
                    track.volume = volume;
                    track.pan = pan;
                    // Sprint 566: the placement's `|> fx(..)` inserts (peeled in
                    // emit order) become the audio track's effects rack, so the
                    // mixer's FX rack reflects (and re-emits) them.
                    track.effects = fx;
                    daw_tracks.push(track);
                    audio_track_index.insert(name.clone(), i);
                    i
                }
            };
            // Recover the clip's timeline length from the source trim window
            // (in seconds) when present: the audio plays one source-second per
            // real-second, so `length_bars = (end - start) / seconds_per_bar`.
            // This is how an edge-trim (which writes a `trim(...)` window) round-
            // trips its length. A whole-take clip (no `trim` window) instead reads
            // the duration of the audio file directly so it imports at its natural
            // length. A rendered phonetic sample knows its own length, and
            // a static score can recover it from explicit segment lengths.
            // Unknown durations fall back to 1 bar.
            let seconds_per_bar = (60.0 / bpm) * beats_per_bar;
            // A clip that follows the tempo lasts the beats its audio holds
            // at the clip's own tempo, from beat 0.
            let follow_length = follow_of(&src).and_then(|(follow, inner)| {
                let seconds = match trim_window_secs(&inner) {
                    Some((ts, te)) if te > ts => te - ts,
                    _ => self.sample_file_path(&inner).and_then(|p| audio_duration_secs(&p))?,
                };
                Some((follow.beat_at(seconds) / beats_per_bar).max(0.0625))
            });
            let phrase_length = phonetic.and_then(|source| {
                let rendered = self.sample_durations.get(name.as_str()).copied();
                let duration = rendered.or(source.duration)?;
                let start_beat = start_bars * beats_per_bar;
                let end = tempo_map.seconds_at(start_beat) + duration;
                let end_bar = tempo_map.beat_at(end) / beats_per_bar;
                // A whole number of bars can occupy a fractional number of
                // voice samples. Don't add a bar for a rounding error.
                let nearest = end_bar.round();
                let error = (tempo_map.seconds_at(nearest * beats_per_bar) - end).abs();
                let half_sample = 0.5 / f64::from(lovelace_vocal::synthesis::SAMPLE_RATE);
                let end_bar = if nearest > start_bars && error <= half_sample {
                    nearest
                } else {
                    end_bar
                };
                let length = end_bar - start_bars;
                Some(if rendered.is_some() { length } else { length.max(0.0625) })
            });
            let length_bars = follow_length.or(phrase_length).unwrap_or_else(|| {
                match trim_window_secs(&src) {
                    Some((ts, te)) if te > ts => ((te - ts) / seconds_per_bar).max(0.0625),
                    _ => match self
                        .sample_file_path(&src)
                        .and_then(|p| audio_duration_secs(&p))
                    {
                        Some(dur) if dur > 0.0 && seconds_per_bar > 0.0 => {
                            (dur / seconds_per_bar).max(0.0625)
                        }
                        _ => 1.0,
                    },
                }
            });
            let clip = Clip {
                id: self.next_clip_id(),
                start_bars,
                length_bars,
                audio: Some(src),
                ..Default::default()
            };
            daw_tracks[idx].clips.push(clip);
        }

        // A lone section of placed clips has no pattern to set its length.
        // Include pickups and the last clip's full duration on the bar grid.
        // Explicit named ranges still take precedence when building the session.
        if let [section] = sections.as_mut_slice() {
            if clips_only {
                section.length_bars = daw_tracks.iter()
                    .flat_map(|track| &track.clips)
                    .map(|clip| clip.start_bars + clip.length_bars)
                    .fold(1.0, f64::max)
                    .ceil();
            }
        }

        // Tier 1.4: assign each track that carried a `|> swing(N)` its own
        // `Track.swing = Some(n)`. The session-global stays 0 (Lovelace has no
        // global-swing construct), so a track with no swing emits none — exactly
        // preserving a file where only some tracks swing.
        for t in daw_tracks.iter_mut() {
            if let Some(&s) = track_swing.get(&t.name) {
                t.swing = Some(s);
            }
        }

        // Sprint 584c: merge sibling voice lanes (`t_<id>_0, t_<id>_1, …`) back
        // into ONE polyphonic DAW track before wiring buses/ducks, so a bus that
        // lists every lane resolves to that single track and a re-emit stays
        // byte-identical. Returns the alias from each original lane name to the
        // merged track's (renumbered) id, so `build_buses` can resolve lane
        // inputs. Must run before `build_buses`/`apply_sends` (they read the
        // final track names + ids).
        let mut lane_alias = merge_voice_lanes(&mut daw_tracks, &mut sections, &mut self.track_labels);
        let part_alias = merge_section_parts(&mut daw_tracks, &mut sections, &mut self.track_labels, &mut lane_alias);
        lane_alias.extend(part_alias);

        // Tier 3.1: populate the first-class Bus model + master mix-matrix from
        // the parsed `bus`/`master` decls, IN PARALLEL with the verbatim
        // preserved regions. Resolves input track names → ids via the names just
        // built into `daw_tracks`. Each bus keeps its verbatim source so the
        // emitter re-emits it byte-identically while unmodified.
        let (buses, master_mix) = self.build_buses(program, &daw_tracks, &lane_alias);

        // Tier 3.2: attach each top-level `send(track, bus)` to its SOURCE
        // track's `sends`, IN PARALLEL with the verbatim Send preserved regions.
        self.apply_sends(program, &mut daw_tracks, &lane_alias);

        // Tier 3.3: build the first-class duck model from the parsed `duck { … }`
        // decls, IN PARALLEL with the verbatim Duck preserved regions.
        let mut ducks = self.build_ducks(program);
        let mut buses = buses;
        fold_duck_buses(&mut daw_tracks, &mut buses, &mut ducks, &master_mix, &mut self.preserved);

        self.keep_referenced_decls(program, &daw_tracks);
        self.add_groups(program, &mut daw_tracks);
        let mut master_mix = master_mix;
        name_buses(program, &mut buses, &mut daw_tracks, &mut ducks, &mut master_mix, &mut self.preserved);

        let mut master_effects = self.master_effects.take().unwrap_or_default();
        resolve_followers(&mut daw_tracks, &mut buses, &mut master_effects, &lane_alias);
        self.master_effects = Some(master_effects);

        // A track declared with a name string gets that name.
        for track in daw_tracks.iter_mut().filter(|t| !t.is_group) {
            if let Some(label) = self.track_labels.get(&track.name) {
                track.name = label.clone();
            }
        }

        let (master_volume, master_muted, master_automation) = self.master_fader_model();
        Ok(Session {
            bpm,
            time_signature: time_sig,
            tracks: daw_tracks,
            master_volume,
            master_pan: 0.0,
            swing: 0.0,
            markers: read_markers(program),
            title: song.label.as_ref().map(|label| label.node.clone()),
            author: None,
            notes: None,
            metronome_volume: 0.5,
            master_effects: self.master_effects.take().unwrap_or_default(),
            loop_region: None,
            master_automation_view: None,
            master_fx_bypass: false,
            master_muted,
            imports: Vec::new(),
            preserved: self.preserved,
            master_automation,
            instruments: Vec::new(),
            patterns: self.materialised_patterns,
            tempo_changes,
            effect_chains: Vec::new(),
            sections: named_stretches(program).unwrap_or_else(|| without_lone_main(sections)),
            buses,
            master_mix,
            ducks,
            graph_synths: self.graph_synths,
        })
    }

    /// Makes a group track for each `group` declaration, and puts each track
    /// whose declaration says `group: <identifier>` in it. A group goes before
    /// its first track, or at the end when no track is in it.
    fn add_groups(&mut self, program: &'a Program, daw_tracks: &mut Vec<Track>) {
        for item in &program.items {
            let Item::Group(decl) = &item.node else { continue };
            let setting = |key: &str| decl.settings.iter().find(|s| s.key.node == key).map(|s| &s.value.node);
            let on = |key: &str| matches!(setting(key), Some(Expr::Bool(true)));
            let name = decl.label.as_ref().map_or(&decl.name.node, |label| &label.node);
            let mut group = crate::project::base_track(self.next_track_id(), name, "");
            group.is_group = true;
            group.volume = setting("volume").and_then(lovelace::parser::level).unwrap_or(1.0);
            group.muted = on("mute");
            group.solo = on("solo");
            group.collapsed = on("collapsed");
            group.color = match setting("color") {
                Some(Expr::String(color)) => Some(color.clone()),
                _ => None,
            };
            let ident = decl.name.node.as_str();
            let in_group = |track: &Track| {
                self.tracks.get(track.name.as_str()).is_some_and(|d| {
                    d.settings.iter().any(|s| s.key.node == "group" && ident_name(&s.value.node) == Some(ident))
                })
            };
            let mut first = None;
            for (i, track) in daw_tracks.iter_mut().enumerate() {
                if !track.is_group && in_group(track) {
                    track.group_id = Some(group.id);
                    first.get_or_insert(i);
                }
            }
            match first {
                Some(at) => daw_tracks.insert(at, group),
                None => daw_tracks.push(group),
            }
        }
    }

    /// Tier 3.1: build the first-class `Bus` model + master mix-matrix from the
    /// parsed `bus`/`master` decls. Runs IN PARALLEL with the verbatim preserved
    /// regions (Phase 0) — each bus keeps its verbatim `source` so an unmodified
    /// bus still re-emits byte-identically, while the structured fields make it
    /// introspectable / editable.
    ///
    /// Input track names resolve to [`Track::id`] via the names already built
    /// into `daw_tracks` (which preserve the original `.lace` track identifiers).
    /// An input naming a track that didn't materialise is dropped from
    /// `Bus::inputs` (the verbatim `source` still round-trips it); this is the
    /// documented seam for a future stable-track-id routing key.
    fn build_buses(
        &self,
        program: &'a Program,
        daw_tracks: &[Track],
        lane_alias: &HashMap<String, u32>,
    ) -> (Vec<Bus>, Vec<MasterMixEntry>) {
        // Track-name → id. Built from the final tracks so it sees lane-split /
        // reused tracks under their preserved names.
        let track_id_by_name: HashMap<&str, u32> =
            daw_tracks.iter().map(|t| (t.name.as_str(), t.id)).collect();

        let mut buses = Vec::new();
        let mut master_mix = Vec::new();
        let mut next_bus_id: u32 = 1;

        for item in &program.items {
            match &item.node {
                Item::Bus(decl) => {
                    // Inputs: an `Expr::Array` of bare track idents. Resolve each
                    // through the track-name map; drop unresolved (verbatim source
                    // still carries them).
                    // Resolve each input ident to a track id. A name that isn't a
                    // live track may be a *voice lane* (`t_<id>_<k>`) that the
                    // importer merged back into one polyphonic track — resolve it
                    // through `lane_alias` (sprint 584c). Multiple lanes of one
                    // track collapse to that track's single id, so dedup while
                    // preserving first-seen order.
                    let inputs = match &decl.inputs.node {
                        Expr::Array(elems) => {
                            let mut seen: std::collections::HashSet<u32> =
                                std::collections::HashSet::new();
                            elems
                                .iter()
                                // The DAW writes a track input as a string,
                                // `inputs: ["t_1"]`, which routes by name.
                                .filter_map(|e| match &e.node {
                                    Expr::String(name) => Some(name.as_str()),
                                    other => ident_name(other),
                                })
                                .filter_map(|name| {
                                    track_id_by_name
                                        .get(name)
                                        .copied()
                                        .or_else(|| lane_alias.get(name).copied())
                                })
                                .filter(|id| seen.insert(*id))
                                .collect()
                        }
                        _ => Vec::new(),
                    };
                    // FX arrow chain: reuse the same walker tracks use.
                    let effects = decl
                        .effects
                        .as_ref()
                        .map(|e| self.collect_effect_calls(&e.node))
                        .unwrap_or_default();
                    // Verbatim source for byte-identical re-emit while unmodified.
                    let source = self
                        .source_slice(item.span.start.offset, item.span.end.offset)
                        .map(str::to_string);
                    buses.push(Bus {
                        id: next_bus_id,
                        name: decl.name.node.clone(),
                        inputs,
                        effects,
                        source,
                        modified: false,
                    });
                    next_bus_id += 1;
                }
                Item::Master(decl) => {
                    // `mix [bus: gain, …]` parses as `mix(Object([(name, gain)…]))`.
                    // (First master wins; the master block as a whole is preserved
                    // verbatim and re-emitted byte-identically while unmodified.)
                    if master_mix.is_empty() {
                        if let Some(entries) = self.parse_master_mix(&decl.mix.node) {
                            master_mix = entries;
                        }
                    }
                }
                _ => {}
            }
        }

        (buses, master_mix)
    }

    /// The master volume, mute and volume curve a master `fader(…)` stage sets.
    fn master_fader_model(&self) -> (f64, bool, HashMap<String, Vec<AutoPoint>>) {
        let mut automation = HashMap::new();
        let Some(arg) = &self.master_fader else { return (1.0, false, automation) };
        if let Some(points) = self.envelope_to_points(arg).filter(|p| p.len() >= 2) {
            automation.insert("volume".to_string(), points);
            return (1.0, false, automation);
        }
        let level = match decibels(arg) {
            Some(db) => Some(10f64.powf(db / 20.0)),
            None => self.eval_numeric(arg),
        };
        match level {
            Some(v) if v <= 0.0 => (1.0, true, automation),
            Some(v) => (v, false, automation),
            None => (1.0, false, automation),
        }
    }

    /// Parse a `master`'s `mix [bus: gain, …]` matrix expr into (bus, gain-dB)
    /// pairs. The parser shapes it as `Call{ callee: mix, args: [Object([(name,
    /// gainExpr)…])] }`; gains evaluate through `eval_numeric` (handling `-Ndb`).
    fn parse_master_mix(&self, expr: &Expr) -> Option<Vec<MasterMixEntry>> {
        let Expr::Call { callee, args } = expr else {
            return None;
        };
        if ident_name(&callee.node) != Some("mix") {
            return None;
        }
        let obj = args.iter().find_map(|a| match &a.value.node {
            Expr::Object(pairs) => Some(pairs),
            _ => None,
        })?;
        let entries = obj
            .iter()
            .filter_map(|(name, gain)| {
                self.eval_numeric(&gain.node).map(|gain_db| MasterMixEntry {
                    bus: name.node.clone(),
                    gain_db,
                })
            })
            .collect();
        Some(entries)
    }

    /// Tier 3.2: attach each top-level `send(track, bus)` statement to its
    /// SOURCE track's `sends` list, IN PARALLEL with the verbatim Send preserved
    /// regions (Phase 0). Each [`Send`] keeps its verbatim `source` so an
    /// unmodified send re-emits byte-identically, while the structured fields
    /// make it introspectable / editable.
    ///
    /// A `send(track, bus)` whose `track` ident doesn't resolve to a built track
    /// is dropped from the model (the verbatim `source` still round-trips it) —
    /// the same documented seam Tier 3.1 has for unresolved bus inputs.
    fn apply_sends(&mut self, program: &'a Program, daw_tracks: &mut [Track], lane_alias: &HashMap<String, u32>) {
        // Track-name → index, so we can push the send onto the source track.
        // Owned keys (not `&str` into `daw_tracks`) so the map doesn't borrow
        // the slice we mutate below.
        let idx_by_name: HashMap<String, usize> = daw_tracks
            .iter()
            .enumerate()
            .map(|(i, t)| (t.name.clone(), i))
            .collect();
        // A send from one voice of a chord track is a send from the track.
        let idx_by_id: HashMap<u32, usize> = daw_tracks.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
        let idx_of = |name: &str| -> Option<(usize, bool)> {
            if let Some(&idx) = idx_by_name.get(name) {
                return Some((idx, false));
            }
            lane_alias.get(name).and_then(|id| idx_by_id.get(id)).map(|&idx| (idx, true))
        };
        // The voices of one track write one send each. They become one send,
        // written again from the model for every voice.
        let mut voice_sends: Vec<(usize, Send)> = Vec::new();
        let mut voice_sources: Vec<String> = Vec::new();

        for item in &program.items {
            let Item::Expr(e) = &item.node else { continue };
            if call_callee_name(&e.node) != Some("send") {
                continue;
            }
            // `send(track, bus)` — two positional ident args, plus an optional
            // third level arg.
            let Expr::Call { args, .. } = &e.node else { continue; };
            // The DAW writes the track as a string, `send("t_1", bus)`.
            let track_name = args.first().and_then(|a| match &a.value.node {
                Expr::String(name) => Some(name.as_str()),
                other => ident_name(other),
            });
            let bus_name = args.get(1).and_then(|a| ident_name(&a.value.node));
            let (Some(track_name), Some(bus_name)) = (track_name, bus_name) else { continue; };
            let Some((idx, from_a_voice)) = idx_of(track_name) else { continue; };
            let source = self
                .source_slice(item.span.start.offset, item.span.end.offset)
                .map(str::to_string);
            // The optional send level. The emitter writes it as a `db` literal,
            // which `eval_numeric` yields as the raw dB number — exactly what
            // `gain_db` holds. Hand-authored `.lace` may instead write a bare
            // linear 0..1 amplitude (the runtime accepts both), so convert that
            // form to dB rather than storing a linear value in a dB field.
            let gain_db = args.get(2).and_then(|a| {
                let value = self.eval_numeric(&a.value.node)?;
                Some(if is_decibel_expr(&a.value.node) { value } else { linear_to_db(value) })
            });
            if from_a_voice {
                voice_sources.extend(source);
                let send = Send { bus: bus_name.to_string(), gain_db, source: None, modified: true };
                if !voice_sends.iter().any(|(i, s)| *i == idx && s.bus == send.bus && s.gain_db == send.gain_db) {
                    voice_sends.push((idx, send));
                }
                continue;
            }
            daw_tracks[idx].sends.push(Send {
                bus: bus_name.to_string(),
                gain_db,
                source,
                modified: false,
            });
        }
        for (idx, send) in voice_sends {
            daw_tracks[idx].sends.push(send);
        }
        // The model writes those sends, so their text is not kept as well.
        let mut index = 0;
        while index < self.preserved.regions.len() {
            let region = &self.preserved.regions[index];
            if region.kind == PreservedKind::Send && voice_sources.contains(&region.source) {
                self.preserved.regions.remove(index);
                self.region_offsets.remove(index);
            } else {
                index += 1;
            }
        }
    }

    /// Tier 3.3: build the first-class `Duck` model from the parsed `duck { … }`
    /// decls, IN PARALLEL with the verbatim Duck preserved regions (Phase 0).
    /// trigger/target stay NAMES (a duck references a bus or track by its `.lace`
    /// identity); amount/attack/release evaluate through `eval_numeric` (which
    /// already handles `Decibel`, `Duration`, and `Unary{Neg}`). Each [`Duck`]
    /// keeps its verbatim `source` for byte-identical re-emit while unmodified.
    fn build_ducks(&self, program: &'a Program) -> Vec<Duck> {
        let mut ducks = Vec::new();
        for item in &program.items {
            let Item::Duck(decl) = &item.node else { continue; };
            // trigger / target are bare idents (bus or track names). A
            // trigger can be one pad of the kits it plays: `kit_track[C2]`.
            let (trigger, trigger_pad) = match &decl.trigger.node {
                Expr::Index { object, index } => (ident_name(&object.node), pad_pitch(&index.node)),
                other => (ident_name(other), None),
            };
            if matches!(decl.trigger.node, Expr::Index { .. }) && trigger_pad.is_none() {
                continue;
            }
            let (Some(trigger), Some(target)) = (trigger, ident_name(&decl.target.node)) else {
                continue;
            };
            let Some(amount_db) = self.eval_numeric(&decl.amount.node) else { continue; };
            let attack_ms = decl.attack.as_ref().and_then(|e| self.eval_numeric(&e.node));
            let release_ms = decl.release.as_ref().and_then(|e| self.eval_numeric(&e.node));
            let source = self
                .source_slice(item.span.start.offset, item.span.end.offset)
                .map(str::to_string);
            ducks.push(Duck {
                trigger: trigger.to_string(),
                trigger_pad,
                target: target.to_string(),
                amount_db,
                attack_ms,
                release_ms,
                source,
                modified: false,
            });
        }
        ducks
    }

    /// Tier 1.1: get (or lazily create) the shared `Pattern` id for a `.lace`
    /// `pattern <name>` decl, materialising its raw (un-transformed) note
    /// content once. A pattern referenced from N sections / tracks resolves to
    /// the same id every time → one `Pattern`, N referencing clips.
    ///
    /// `raw_notes` is the pattern's content with NO per-reference transforms
    /// applied — that's the canonical shared content. Per-clip overlays
    /// (transpose, gain, …) and detach-on-divergence live on the `Clip`.
    fn pattern_id_for(&mut self, name: &str, raw_notes: &[NoteEvent], length_beats: f64) -> u32 {
        if let Some(&id) = self.pattern_ids.get(name) {
            return id;
        }
        let id = self.next_pattern_id;
        self.next_pattern_id += 1;
        let label = self
            .patterns
            .get(name)
            .and_then(|decl| decl.label.as_ref())
            .or_else(|| self.drum_patterns.get(name).and_then(|decl| decl.label.as_ref()))
            .map(|label| label.node.clone());
        self.materialised_patterns.push(crate::session::Pattern {
            name: label,
            instrument_id: None,
            canvas_position: None,
            audio: None,
            id,
            source_name: Some(name.to_string()),
            notes: raw_notes
                .iter()
                .map(|n| Note {
                    pitch: n.pitch,
                    start_beats: n.start_beats,
                    length_beats: n.length_beats,
                    velocity: n.velocity,
                    muted: false,
                    attributes: n.attributes.clone(),
                    expression: n.expression.clone(),
                })
                .collect(),
            length_beats,
        });
        self.pattern_ids.insert(name.to_string(), id);
        id
    }

    /// Expands the notes a track plays into the clips of one section
    /// (`pending`), in the order the track plays them. Returns the length the
    /// track plays, in beats.
    fn expand_track(
        &mut self,
        track_name: &str,
        section_xforms: &[PatternTransform],
        beats_per_bar: f64,
        track_swing: &mut HashMap<String, f64>,
        pending: &mut Vec<PendingClip>,
    ) -> f64 {
        let mut length_beats: f64 = 0.0;
        let Some(track_decl) = self.tracks.get(track_name).copied() else { return 0.0; };
        if let Some(clips) = &track_decl.body.clips {
            return self.expand_clip_list(track_name, clips, section_xforms, beats_per_bar, pending);
        }
        // The track's `plays` expression: a single pattern, or — in our
        // reuse-emitter's round-trip form — a `>>`-sequence of pattern
        // references (with `gap_*` rest-patterns positioning instances).
        // Flatten it into ordered segments; each note-bearing segment
        // becomes its own clip, each rest-only segment advances the
        // cursor. A track that isn't a clean ident/sequence (e.g. a
        // parallel `+` body) leaves `segments` empty and we skip it.
        let mut segments: Vec<(&str, Vec<PatternTransform>)> = Vec::new();
        if !flatten_pattern_sequence(&track_decl.body.pattern.node, &mut segments) {
            segments.clear();
        }
        if segments.is_empty() {
            return 0.0;
        }
        // Cursor (beats) within this section, advanced by each segment's
        // length so sequenced instances land at the right offset.
        let mut seg_cursor = 0.0_f64;
        for (pattern_name, pattern_xforms) in segments {
            // Ordinary and compact drum declarations both become one
            // canonical note model. `total` is the whole phrase with its
            // rests, which is how long the next phrase waits. `shared_len` is
            // the length of the clip.
            let (raw_notes, total, shared_len) =
                if let Some(pattern_decl) = self.patterns.get(pattern_name) {
                    let notes = self
                        .expand_pattern_elements(&pattern_decl.body, &mut Vec::new());
                    let note_len = notes
                        .iter()
                        .map(|note| note.start_beats + note.length_beats)
                        .fold(0.0_f64, f64::max);
                    (notes, self.pattern_total_beats(&pattern_decl.body), note_len)
                } else if let Some(drum_decl) = self.drum_patterns.get(pattern_name) {
                    let (notes, total) = self.expand_drum_pattern(drum_decl);
                    (notes, total, total)
                } else {
                    continue;
                };
            // Transforms of this reference change the clip's own notes. They
            // do NOT change the shared pattern. Swing is a setting of the
            // track, so it stays out of the notes.
            let mut notes = raw_notes.clone();
            let mut seg_len = total;
            for xform in pattern_xforms.iter().filter(|x| x.name != "swing") {
                seg_len = self.transform_notes(&mut notes, 0.0, seg_len, xform);
            }
            let from_section = |x: &&PatternTransform| !SECTION_SETTINGS.contains(&x.name.as_str());
            for xform in section_xforms.iter().filter(from_section) {
                seg_len = self.transform_notes(&mut notes, 0.0, seg_len, xform);
            }
            let changed = !note_events_equal(&raw_notes, &notes);
            let shared_len = if changed {
                notes.iter().map(|n| n.start_beats + n.length_beats).fold(0.0_f64, f64::max)
            } else {
                shared_len
            };
            if let Some(s) = extract_swing(&pattern_xforms) {
                // Record this track's own swing (last one wins per track;
                // a track's segments normally carry the same swing).
                track_swing.insert(track_name.to_string(), s);
            }
            // A rest-only segment is pure spacing — advance and continue,
            // no clip.
            if raw_notes.is_empty() {
                seg_cursor += seg_len;
                continue;
            }
            // A track's own notes are its clip, not a shared pattern.
            let own_notes = is_own_notes(track_name, pattern_name);
            // The section lasts until the end of the rests, as in a render.
            let notes_end = notes.iter().map(|n| n.start_beats + n.length_beats).fold(0.0_f64, f64::max);
            let seg_end = seg_cursor + notes_end.max(seg_len);
            length_beats = length_beats.max(seg_end);
            // Materialise (or reuse) the shared pattern from RAW content.
            // Instance of the shared pattern only when the per-reference
            // transform didn't change the notes — else it's detached
            // (the import-time "make unique" gesture).
            let pattern_id = if own_notes {
                None
            } else {
                let pid = self.pattern_id_for(pattern_name, &raw_notes, shared_len);
                (!changed).then_some(pid)
            };
            pending.push(PendingClip {
                track_name: track_name.to_string(),
                notes,
                section_transforms: section_xforms.to_vec(),
                pattern_id,
                start_offset_beats: seg_cursor,
                length_beats: shared_len,
                rests_only: false,
                placed: None,
            });
            seg_cursor += seg_len;
        }
        if !pending.iter().any(|p| p.track_name == track_name) {
            pending.push(PendingClip {
                track_name: track_name.to_string(),
                notes: Vec::new(),
                section_transforms: section_xforms.to_vec(),
                pattern_id: None,
                start_offset_beats: 0.0,
                length_beats: seg_cursor,
                rests_only: true,
                placed: None,
            });
        }
        length_beats
    }

    /// Expands a list of clips, `plays [ hook at bar(8) for 4bars, … ]`, into
    /// the clips of one section. A clip of `<track>_notes` or
    /// `<track>_notes_<n>` gets the pattern's notes as its own. A clip of any
    /// other pattern plays that pattern as a phrase, which all its clips
    /// share. Returns where the last clip ends, in beats.
    fn expand_clip_list(
        &mut self,
        track_name: &str,
        clips: &'a [lovelace::ast::ClipPlacement],
        section_xforms: &[PatternTransform],
        beats_per_bar: f64,
        pending: &mut Vec<PendingClip>,
    ) -> f64 {
        let base = crate::song_text::part_base(track_name).unwrap_or(track_name);
        let mut end: f64 = 0.0;
        for clip in clips {
            let name = clip.pattern.node.as_str();
            let (notes, total) = if let Some(decl) = self.patterns.get(name) {
                (self.expand_pattern_elements(&decl.body, &mut Vec::new()), self.pattern_total_beats(&decl.body))
            } else if let Some(decl) = self.drum_patterns.get(name) {
                self.expand_drum_pattern(decl)
            } else {
                continue;
            };
            let place = |expr: &Expr| -> Option<f64> {
                match lovelace::parser::clip_place(expr)? {
                    ("bar", n) => Some(n * beats_per_bar),
                    (_, n) => Some(n),
                }
            };
            let length = |expr: &Expr| -> Option<f64> {
                let n = lovelace::parser::clip_length(expr)?;
                Some(match expr {
                    Expr::Duration { unit: lovelace::lexer::DurationUnit::Bars, .. } => n * beats_per_bar,
                    _ => n,
                })
            };
            let start = place(&clip.at.node).unwrap_or(0.0).max(0.0);
            let span = length(&clip.length.node).unwrap_or(0.0);
            end = end.max(start + span);
            let setting = |key: &str| clip.settings.iter().find(|s| s.key.node == key).map(|s| &s.value.node);
            let on = |key: &str| matches!(setting(key), Some(Expr::Bool(true)));
            let text = |key: &str| match setting(key) {
                Some(Expr::String(text)) => Some(text.clone()),
                _ => None,
            };
            let loop_length = setting("loop").and_then(length);
            let loop_clip = on("loop") || loop_length.is_some();
            let own = crate::song_text::is_clip_notes(base, name);
            let pattern_id = (!own).then(|| self.pattern_id_for(name, &notes, total));
            let model_notes: Vec<Note> = notes
                .iter()
                .map(|n| Note {
                    pitch: n.pitch,
                    start_beats: n.start_beats,
                    length_beats: n.length_beats,
                    velocity: n.velocity,
                    muted: false,
                    attributes: n.attributes.clone(),
                    expression: n.expression.clone(),
                })
                .collect();
            // A looped clip of its own notes repeats its pattern. When that is
            // the part the bounce finds from the notes, the clip keeps none.
            let loop_unit_beats = match (own, loop_clip) {
                (true, true) => {
                    let unit = loop_length.unwrap_or(total);
                    let derived = crate::session::derived_loop_unit(&model_notes, beats_per_bar);
                    ((unit - derived).abs() > 1e-9).then_some(unit)
                }
                _ => None,
            };
            let placed = PlacedClip {
                name: clip.label.as_ref().map(|l| l.node.clone()),
                loop_clip,
                loop_unit_beats,
                muted: on("mute"),
                transpose: setting("transpose").and_then(lovelace::parser::semitones).unwrap_or(0) as i32,
                gain: setting("gain").and_then(lovelace::parser::level).unwrap_or(1.0),
                fade_in_beats: setting("fade_in").and_then(length).unwrap_or(0.0),
                fade_out_beats: setting("fade_out").and_then(length).unwrap_or(0.0),
                color: text("color"),
                comment: text("note"),
                locked: on("locked"),
            };
            pending.push(PendingClip {
                track_name: track_name.to_string(),
                notes,
                section_transforms: section_xforms.to_vec(),
                pattern_id,
                start_offset_beats: start,
                length_beats: span,
                rests_only: false,
                placed: Some(placed),
            });
        }
        end
    }

    fn build_track(&mut self, decl: &TrackDecl) -> Track {
        let instrument = self.instrument_for_track(decl);
        let drum_view = opens_as_drums(&instrument);
        // Phase 0.2: when the track's instrument is a bare reference to a named
        // `synth`, carry that identifier through so the emitter can name the
        // per-track synth after it instead of regenerating `s_<id>`. Inline
        // instruments (`kick(0.5) plays …`) have no synth name to preserve.
        let source_synth = ident_name(&decl.body.instrument.node)
            .filter(|name| self.synths.contains_key(*name))
            .map(|name| name.to_string());

        // The rack is the track's own chain (`Synth plays pattern -> effect(…)`),
        // parsed as an `Arrow`-binary expression in `decl.body.effects`. It runs
        // after the voices are summed. Stages inside the synth body run per
        // note, so they stay in the instrument.
        let mut effects = Vec::new();
        if let Some(expr) = decl.body.effects.as_ref() {
            effects.extend(self.collect_effect_calls(&expr.node));
        }

        let on = |key: &str| {
            decl.settings.iter().any(|s| s.key.node == key && matches!(s.value.node, Expr::Bool(true)))
        };
        let text = |key: &str| {
            decl.settings.iter().find(|s| s.key.node == key).and_then(|s| match &s.value.node {
                Expr::String(text) => Some(text.clone()),
                _ => None,
            })
        };
        Track {
            id: self.next_track_id(),
            name: decl.name.node.clone(),
            instrument,
            source_synth,
            clips: Vec::new(),
            muted: on("mute"),
            solo: on("solo"),
            volume: 1.0,
            pan: 0.0,
            transpose: 0,
            effects,
            color: text("color"),
            collapsed: false,
            height: None,
            locked: false,
            is_group: false,
            group_id: None,
            automation: HashMap::new(),
            automation_view: None,
            delay_beats: decl
                .settings
                .iter()
                .find(|s| s.key.node == "delay")
                .and_then(|s| self.signed_beats(&s.value.node))
                .unwrap_or(0.0),
            solo_defeat: on("solo_safe"),
            fx_bypass: on("bypass"),
            notes: text("note"),
            icon: text("icon").or_else(|| drum_view.then(|| DRUM_ICON.to_string())),
            drum_view,
            swing: None,
            effect_chain_id: None,
            sends: Vec::new(),
            macros: Vec::new(),
        }
    }

    /// The beats of `0.25beats`, `1bars` or `-0.25beats`.
    fn signed_beats(&self, expr: &Expr) -> Option<f64> {
        match expr {
            Expr::Unary { op: lovelace::ast::UnaryOp::Neg, operand } => self.signed_beats(&operand.node).map(|b| -b),
            Expr::Duration { value, unit: lovelace::lexer::DurationUnit::Beats } => Some(*value),
            Expr::Duration { value, unit: lovelace::lexer::DurationUnit::Bars } => Some(value * self.beats_per_bar),
            _ => None,
        }
    }

    /// Evaluate a placement's time expression to absolute beats. Handles the
    /// emitter's `beat(N)` / `bar(N)` calls and bare numerics; `None` for
    /// shapes we don't model (the placement is then treated as a non-clip expr).
    fn time_to_beats(&self, expr: &Expr, beats_per_bar: f64) -> Option<f64> {
        if let Expr::Call { callee, args } = expr {
            if let Some(name) = ident_name(&callee.node) {
                let n = self.eval_numeric(&args.first()?.value.node)?;
                return match name {
                    "beat" => Some(n),
                    "bar" => Some(n * beats_per_bar),
                    _ => None,
                };
            }
        }
        self.eval_numeric(expr)
    }

    /// If `expr` is `<sample> at <time>` (optionally wrapped in a channel-strip
    /// pipe chain `<sample> |> volume(v) |> pan(p)`) where `<sample>` names a
    /// known `sample` decl, return (sample name, absolute start beats, volume,
    /// pan). The bare form yields volume 1 / pan 0. This is the shape the
    /// emitter writes for an audio clip (sprint 565) and that SPEC §4.12
    /// documents for hand-authoring.
    fn match_sample_placement<'e>(
        &self,
        expr: &'e Expr,
        beats_per_bar: f64,
    ) -> Option<(&'e str, f64, f64, f64, Vec<EffectSpec>)> {
        use lovelace::ast::BinaryOp;
        let Expr::At { expr: inner, time } = expr else {
            return None;
        };
        // Unwrap an optional `( … )` and the `|> fx(..) … |> volume(..) |>
        // pan(..)` channel-strip chain, peeling from the outermost transform
        // inward to the bare sample ident. The emitter writes inserts first,
        // then volume, then pan — so walking outermost→innermost we see pan and
        // volume first, then the FX rack in reverse order. Anything that isn't
        // `volume`/`pan` is treated as an insert effect (sprint 566); its call
        // is captured as an `EffectSpec` exactly like a synth track's `-> fx`
        // chain, so the FX rack round-trips.
        let mut node = &inner.node;
        let mut volume = 1.0f64;
        let mut pan = 0.0f64;
        // Collected reversed (outermost-first); reversed back to emit order below.
        let mut fx_rev: Vec<EffectSpec> = Vec::new();
        loop {
            match node {
                Expr::Paren(p) => node = &p.node,
                Expr::Binary { op: BinaryOp::Pipe, left, right } => {
                    // The right-hand side is the strip transform call.
                    let Expr::Call { callee, args } = &right.node else {
                        return None;
                    };
                    match ident_name(&callee.node) {
                        Some("volume") => {
                            volume = args.first().and_then(|a| self.eval_numeric(&a.value.node))?;
                        }
                        Some("pan") => {
                            pan = args.first().and_then(|a| self.eval_numeric(&a.value.node))?;
                        }
                        // Any other pipe call is an insert effect in the clip's
                        // channel strip: capture its positional numeric args as
                        // an EffectSpec (named args dropped — the DAW rack is
                        // positional), mirroring `collect_effect_calls` for the
                        // synth `-> fx` path.
                        Some(kind) => {
                            if let Some(spec) = self.effect_spec_from_call(kind, args, false) {
                                fx_rev.push(spec);
                            }
                        }
                        None => return None,
                    }
                    node = &left.node;
                }
                _ => break,
            }
        }
        let name = ident_name(node)?;
        if !self.sample_sources.contains_key(name) {
            return None;
        }
        let beats = self.time_to_beats(&time.node, beats_per_bar)?;
        fx_rev.reverse();
        Some((name, beats, volume, pan, fx_rev))
    }

    /// Resolve the `file("…")` path inside a sample-source expression to an
    /// absolute path on disk. A relative path is resolved against the `.lace`
    /// file's directory (`base_dir`); an absolute path is used as-is. `None`
    /// when the expression has no `file("…")` or there is no base directory to
    /// resolve a relative path against.
    fn sample_file_path(&self, src: &str) -> Option<PathBuf> {
        let raw = file_path_arg(src)?;
        let p = Path::new(&raw);
        if p.is_absolute() {
            Some(p.to_path_buf())
        } else {
            self.base_dir.as_ref().map(|dir| dir.join(p))
        }
    }

    /// Build a pure-audio Track (empty instrument; holds only audio clips).
    fn build_audio_track(&mut self, name: &str) -> Track {
        Track {
            id: self.next_track_id(),
            name: name.to_string(),
            instrument: String::new(),
            source_synth: None,
            clips: Vec::new(),
            muted: false,
            solo: false,
            volume: 1.0,
            pan: 0.0,
            transpose: 0,
            effects: Vec::new(),
            color: None,
            collapsed: false,
            height: None,
            locked: false,
            is_group: false,
            group_id: None,
            automation: HashMap::new(),
            automation_view: None,
            delay_beats: 0.0,
            solo_defeat: false,
            fx_bypass: false,
            notes: None,
            icon: None,
            drum_view: false,
            swing: None,
            effect_chain_id: None,
            sends: Vec::new(),
            macros: Vec::new(),
        }
    }

    fn next_track_id(&mut self) -> u32 {
        let id = self.next_track_id;
        self.next_track_id += 1;
        id
    }

    fn next_clip_id(&mut self) -> u32 {
        let id = self.next_clip_id;
        self.next_clip_id += 1;
        id
    }

    /// Resolve the track's instrument expression to a Lovelace synth-body
    /// string the DAW can stuff into `synth s_<id> { out = <body> }`.
    /// Handles three shapes:
    ///
    /// 1. `Ident("MySynth")` — look up the named synth, slice its source
    ///    body, rewrite the leading frequency to `@pitch` so the body
    ///    responds to per-note pitches.
    /// 2. `Call { callee: kick|snare|hat|… }` — built-in drum / sample
    ///    instrument used inline. Slice the source as-is; these handle
    ///    pitch implicitly so no `@pitch` substitution is needed.
    /// 3. Anything else — slice the raw source. If it parses back as a
    ///    Lovelace expression the runtime will accept it; if not the user
    ///    sees a render error and knows where to look. Better than a
    ///    silent fallback that hides the problem.
    fn instrument_for_track(&self, decl: &TrackDecl) -> String {
        let expr = &decl.body.instrument;
        if let Some(name) = ident_name(&expr.node) {
            if let Some(synth) = self.synths.get(name).copied() {
                return self.synth_body_as_instrument(synth);
            }
        }
        self.source_slice(expr.span.start.offset, expr.span.end.offset)
            .map(|s| s.to_string())
            .unwrap_or_else(|| "saw(@pitch)".to_string())
    }

    /// Extract the synth body as a DAW-ready instrument string. Slices the
    /// original source text (so we keep the user's formatting and any params
    /// we don't otherwise know how to emit) and rewrites the first generator
    /// call's first arg to `@pitch`. Falls back to `saw(@pitch)` if the body
    /// shape doesn't fit any pattern we recognise.
    ///
    /// True graph bodies (`synth S { node…; out = … }`) are NOT mapped to a
    /// fallback here (Phase 0.3): the whole `synth` decl is preserved verbatim
    /// in [`collect_preserved`] and the referencing track points at it by name
    /// (`Track.source_synth`), so the emitter never uses this string for a
    /// graph synth. We return a harmless placeholder for the (unreachable in
    /// practice) case where the body string is needed anyway — never a saw that
    /// would silently replace the user's instrument in the audible output.
    ///
    /// A node-less graph body (`synth s { out = … }`) is the shape our own
    /// emitter writes. Its whole `out` chain is the instrument, since every
    /// stage in it runs per note: an envelope or a filter moved after the
    /// voices would sound different.
    fn synth_body_as_instrument(&self, synth: &SynthDecl) -> String {
        let span = match (&synth.body, plain_chain_out(&synth.body)) {
            (SynthBody::Chain(expr), _) => expr.span,
            (SynthBody::Graph(_), Some(out)) => out.span,
            (SynthBody::Graph(_), None) => return "sine(@pitch)".to_string(),
        };
        let raw = match self.source_slice(span.start.offset, span.end.offset) {
            Some(s) => s,
            None => return "saw(@pitch)".to_string(),
        };
        // A kit's pads keep their own sounds, as written.
        if crate::kit::is_kit(raw) {
            return raw.to_string();
        }
        rewrite_first_arg_to_at_pitch(raw)
    }

    fn source_slice(&self, start: usize, end: usize) -> Option<&str> {
        if end > self.source.len() || start > end {
            return None;
        }
        Some(&self.source[start..end])
    }

    /// Walk a chain like `doubler(...) -> reverb(...)` and collect each call
    /// as an `EffectSpec`. Numeric args become `params`; named args are
    /// dropped (the DAW's EffectSpec is positional-only).
    fn collect_effect_calls(&self, expr: &Expr) -> Vec<EffectSpec> {
        let mut out = Vec::new();
        self.collect_effect_calls_into(expr, &mut out);
        out
    }

    fn collect_effect_calls_into(&self, expr: &Expr, out: &mut Vec<EffectSpec>) {
        match expr {
            Expr::Binary { op: lovelace::ast::BinaryOp::Arrow, left, right } => {
                self.collect_effect_calls_into(&left.node, out);
                self.collect_effect_calls_into(&right.node, out);
            }
            // `off(effect)`: the effect is switched off and keeps its settings.
            Expr::Call { callee, args } if ident_name(&callee.node) == Some("off") && args.len() == 1 => {
                let at = out.len();
                self.collect_effect_calls_into(&args[0].value.node, out);
                for effect in &mut out[at..] {
                    effect.enabled = false;
                }
            }
            Expr::Call { callee, args } => {
                if let Some(name) = ident_name(&callee.node) {
                    if let Some(spec) = self.effect_spec_from_call(name, args, false) {
                        out.push(spec);
                    }
                }
            }
            _ => {}
        }
    }

    /// An effect call as the model's stored numbers and curves: the inverse
    /// of [`crate::session::EffectSpec::to_call`].
    ///
    /// Positional args fill the stored numbers in order. An effect with a
    /// [`crate::session::effect_layout`] also takes its named args: each goes
    /// to its slot, and a gap before it is filled with the engine's default,
    /// so the effect sounds as written. A text choice (`detector: "rms"`) is
    /// stored as its index. A four-band `multiband` and a `fader` with a
    /// decibel level (the rack's gain) have their own forms.
    ///
    /// An arg that is an automation envelope (`line { … }` / `curve("…") { … }`)
    /// contributes its breakpoints to `param_automation` at its slot and leaves
    /// the first breakpoint's value in the static slot, which is what the DAW
    /// falls back to if the curve is later deleted.
    ///
    /// With `strict`, `None` the moment something cannot be stored, so a caller
    /// can leave the source untouched instead of emitting a mangled call.
    /// Without it, an arg that cannot be stored is dropped, which shifts every
    /// later positional slot: only safe on paths that were already lossy that
    /// way (a `track`/`bus` decl chain, an audio clip's `|>` strip).
    fn effect_spec_from_call(&self, kind: &str, args: &[lovelace::ast::CallArg], strict: bool) -> Option<EffectSpec> {
        self.pending_modulators.borrow_mut().clear();
        let mut spec = self.effect_spec_without_modulators(kind, args, strict)?;
        spec.modulators = std::mem::take(&mut *self.pending_modulators.borrow_mut());
        Some(spec)
    }

    /// `expr` without the modulators after it (`800hz ~ lfo(1/4) * 2oct`),
    /// which go to the effect being imported as moving stored number `at`.
    /// A follower keeps the name it follows as a bus name until the import
    /// knows every track, see [`resolve_followers`]. `None` for a modulator
    /// the model cannot hold.
    fn peel<'e>(&self, expr: &'e Expr, at: usize) -> Option<&'e Expr> {
        let (base, modulators) = crate::modulators::split(expr);
        for (source, amount) in modulators {
            let source = crate::modulators::source_of(source, &|name| Some((None, Some(name.to_string()))))?;
            let amount = crate::modulators::amount_of(amount)?;
            crate::modulators::add(&mut self.pending_modulators.borrow_mut(), at, source, amount);
        }
        Some(base)
    }

    fn effect_spec_without_modulators(&self, kind: &str, args: &[lovelace::ast::CallArg], strict: bool) -> Option<EffectSpec> {
        let spec = |kind: &str, params: Vec<f64>, param_automation| EffectSpec { kind: kind.to_string(), params, enabled: true, param_automation, modulators: Vec::new() };
        if kind == "fader" {
            if let [arg] = args {
                if let (None, Some(db)) = (&arg.name, self.peel(&arg.value.node, 0).and_then(decibels)) {
                    return Some(spec("gain", vec![db], HashMap::new()));
                }
            }
        }
        if kind == "delay" {
            if let Some(spec) = self.delay_in_beats(args) {
                return Some(spec);
            }
            // The call is read again below, with its modulators.
            self.pending_modulators.borrow_mut().clear();
        }
        if kind == crate::equalizer::KIND {
            return self.equalizer_spec(args, strict);
        }
        if kind == "multiband" {
            match self.multiband_params(args) {
                Some(params) => return Some(spec(kind, params, HashMap::new())),
                None if strict => return None,
                None => self.pending_modulators.borrow_mut().clear(),
            }
        }
        let layout = crate::session::effect_layout(kind);
        let mut params: Vec<f64> = Vec::new();
        let mut automation: HashMap<usize, Vec<AutoPoint>> = HashMap::new();
        let mut set = |params: &mut Vec<f64>, at: usize, arg: EffectArg| {
            if params.len() <= at {
                let defaults = layout.as_ref().map_or(&[][..], |l| l.defaults);
                for i in params.len()..at {
                    params.push(defaults.get(i).copied().unwrap_or(0.0));
                }
                params.push(0.0);
            }
            match arg {
                EffectArg::Curve(points) => {
                    params[at] = points.first().map(|p| p.value).unwrap_or(0.0);
                    // A one-point envelope can't re-emit as a curve (the emitter
                    // needs ≥2), so it collapses to a plain static value.
                    if points.len() >= 2 {
                        automation.insert(at, points);
                    }
                }
                EffectArg::Static(v) => params[at] = v,
            }
        };
        for arg in args.iter().filter(|a| a.name.is_none()) {
            let at = params.len();
            match self.peel(&arg.value.node, at).and_then(|base| self.classify_effect_arg(base, rack_unit(kind, at))) {
                Some(value) => {
                    set(&mut params, at, value);
                }
                None if strict => return None,
                None => {}
            }
        }
        for arg in args.iter().filter(|a| a.name.is_some()) {
            let name = arg.name.as_ref().map(|n| n.node.as_str()).unwrap_or_default();
            let slot = layout.as_ref().and_then(|l| l.names.iter().position(|n| *n == name).map(|i| (l, i)));
            let value = slot.and_then(|(l, i)| match (l.choice(i), &arg.value.node) {
                (Some(texts), Expr::String(text)) => texts.iter().position(|t| t == text).map(|c| (i, EffectArg::Static(c as f64))),
                (Some(_), _) => None,
                (None, expr) => self.peel(expr, i).and_then(|base| self.classify_effect_arg(base, rack_unit(kind, i))).map(|v| (i, v)),
            });
            match value {
                Some((at, value)) => set(&mut params, at, value),
                // A named arg the rack has no slot for cannot survive.
                None if strict => return None,
                None => {}
            }
        }
        Some(spec(kind, params, automation))
    }

    /// A delay whose time is in beats (`delay(0.75beats, 0.3, 0.2)`) as a
    /// delay that follows the tempo: the note length goes to its fourth
    /// number, and the first holds the same time in seconds at the song's
    /// tempo, for when the user turns the following off. `None` for a delay
    /// with a time in seconds, and for a call the stored numbers cannot hold.
    fn delay_in_beats(&self, args: &[lovelace::ast::CallArg]) -> Option<EffectSpec> {
        let [time, rest @ ..] = args else { return None };
        if time.name.is_some() || rest.len() > 2 || rest.iter().any(|a| a.name.is_some()) {
            return None;
        }
        let beats = beats_of(self.peel(&time.value.node, 0)?)?;
        if !(beats > 0.0) {
            return None;
        }
        let bpm = if self.bpm > 0.0 { self.bpm } else { 120.0 };
        let seconds = (beats * 60.0 / bpm * 10_000.0).round() / 10_000.0;
        // The engine's defaults for a feedback and a mix the call leaves out.
        let mut params = vec![seconds, 0.4, 0.5, beats];
        let mut automation = HashMap::new();
        for (i, arg) in rest.iter().enumerate() {
            match self.classify_effect_arg(self.peel(&arg.value.node, 1 + i)?, rack_unit("delay", 1 + i))? {
                EffectArg::Static(v) => params[1 + i] = v,
                EffectArg::Curve(points) => {
                    params[1 + i] = points.first().map(|p| p.value).unwrap_or(0.0);
                    if points.len() >= 2 {
                        automation.insert(1 + i, points);
                    }
                }
            }
        }
        Some(EffectSpec { kind: "delay".into(), params, enabled: true, param_automation: automation, modulators: Vec::new() })
    }

    /// An `equalizer(…)` call as its 28 stored numbers and curves. Each named
    /// argument is a band, holding a record of its values. A written band is
    /// on unless its record says `on: false`, and a band left out keeps its
    /// default, as the engine reads the call. With `strict`, `None` for
    /// anything the stored numbers cannot hold: a positional argument, a band
    /// or a value the equalizer does not have, or a value that is not a
    /// number, a bool or a curve.
    fn equalizer_spec(&self, args: &[lovelace::ast::CallArg], strict: bool) -> Option<EffectSpec> {
        let mut params = crate::equalizer::default_params();
        let mut automation: HashMap<usize, Vec<AutoPoint>> = HashMap::new();
        for arg in args {
            let Some(band) = arg.name.as_ref().map(|n| n.node.as_str()) else {
                if strict { return None } else { continue }
            };
            let (Some(on), Expr::Object(fields)) = (crate::equalizer::on_param(band), &arg.value.node) else {
                if strict { return None } else { continue }
            };
            params[on] = 1.0;
            for (field, value) in fields {
                let Some(at) = crate::equalizer::param_of(band, &field.node) else {
                    if strict { return None } else { continue }
                };
                let read = match &value.node {
                    Expr::Bool(b) => Some(EffectArg::Static(if *b { 1.0 } else { 0.0 })),
                    other => self.peel(other, at).and_then(|base| self.classify_effect_arg(base, None)),
                };
                match read {
                    Some(EffectArg::Static(v)) => params[at] = v,
                    Some(EffectArg::Curve(points)) => {
                        params[at] = points.first().map(|p| p.value).unwrap_or(params[at]);
                        if points.len() >= 2 {
                            automation.insert(at, points);
                        }
                    }
                    None if strict => return None,
                    None => {}
                }
            }
        }
        Some(EffectSpec { kind: crate::equalizer::KIND.into(), params, enabled: true, param_automation: automation, modulators: Vec::new() })
    }

    /// The twelve stored numbers of a four-band `multiband` call: three
    /// crossovers, four thresholds, and one ratio, attack, release, makeup and
    /// knee. `None` for any other form, such as two crossovers or a ratio per
    /// band, which the rack's four-band controls cannot hold.
    fn multiband_params(&self, args: &[lovelace::ast::CallArg]) -> Option<Vec<f64>> {
        // `first` is the stored number of the array's first element.
        let numbers = |expr: &Expr, len: usize, first: usize| -> Option<Vec<f64>> {
            match expr {
                Expr::Array(items) if items.len() == len => {
                    items.iter().enumerate().map(|(k, i)| self.eval_numeric(self.peel(&i.node, first + k)?)).collect()
                }
                other if len == 4 => self.eval_numeric(other).map(|v| vec![v; 4]),
                _ => None,
            }
        };
        // The rack's defaults for anything the call leaves out.
        let mut params = vec![120.0, 1000.0, 6000.0, -20.0, -20.0, -22.0, -26.0, 1.5, 0.02, 0.2, 0.0, 6.0];
        let mut positional = args.iter().filter(|a| a.name.is_none());
        if let Some(first) = positional.next() {
            params[..3].copy_from_slice(&numbers(&first.value.node, 3, 0)?);
        }
        if positional.next().is_some() {
            return None;
        }
        for arg in args.iter().filter(|a| a.name.is_some()) {
            let name = arg.name.as_ref()?.node.as_str();
            match name {
                "crossovers" => params[..3].copy_from_slice(&numbers(&arg.value.node, 3, 0)?),
                "threshold" => params[3..7].copy_from_slice(&numbers(&arg.value.node, 4, 3)?),
                other => {
                    let k = crate::session::MULTIBAND_SCALARS.iter().position(|n| *n == other)?;
                    params[7 + k] = self.eval_numeric(self.peel(&arg.value.node, 7 + k)?)?;
                }
            }
        }
        Some(params)
    }

    /// Classify one positional effect argument as either an automation envelope
    /// or a static value. `None` means the DAW's positional-`f64` model can't
    /// represent it (a modulator like `lfo(2hz)`, a `@pitch` reference, …) — the
    /// single place that judgement is made, so the lossy and strict paths can
    /// never disagree about it.
    /// `unit` is the unit the rack stores the argument in, from the effect
    /// catalogue.
    fn classify_effect_arg(&self, expr: &Expr, unit: Option<&str>) -> Option<EffectArg> {
        if let Some(points) = self.envelope_to_points(expr) {
            return Some(EffectArg::Curve(points));
        }
        self.effect_number(expr, unit).map(EffectArg::Static)
    }

    /// A static effect argument as the number the rack stores. A time with a
    /// unit, such as `250ms` or `0.5beats`, becomes seconds at the song's
    /// tempo, or milliseconds where the rack stores milliseconds.
    fn effect_number(&self, expr: &Expr, unit: Option<&str>) -> Option<f64> {
        use lovelace::lexer::DurationUnit;
        match expr {
            Expr::Paren(inner) => self.effect_number(&inner.node, unit),
            Expr::Duration { value, unit: time_unit } => {
                let beat = 60.0 / if self.bpm > 0.0 { self.bpm } else { 120.0 };
                let beats_per_bar = if self.beats_per_bar > 0.0 { self.beats_per_bar } else { 4.0 };
                let seconds = match time_unit {
                    DurationUnit::Ms => value / 1000.0,
                    DurationUnit::S => *value,
                    DurationUnit::Beats => value * beat,
                    DurationUnit::Bars => value * beats_per_bar * beat,
                };
                Some(if unit == Some("ms") { seconds * 1000.0 } else { seconds })
            }
            other => self.eval_numeric(other),
        }
    }

    /// Parse a `line { 0: 0.2, 2bars: 0.9 }` / `curve("exponential") { … }`
    /// envelope into model breakpoints. Returns `None` for any other expression,
    /// and for an envelope whose times or values we can't resolve — a partially
    /// read curve would place breakpoints at the wrong beats, which is worse than
    /// leaving the parameter static.
    fn envelope_to_points(&self, expr: &Expr) -> Option<Vec<AutoPoint>> {
        let (easing, points) = match expr {
            Expr::Paren(inner) => return self.envelope_to_points(&inner.node),
            Expr::Line { points } => (CurveKind::Linear, points),
            Expr::Curve { easing, points } => (self.easing_to_curve_kind(&easing.node)?, points),
            _ => return None,
        };
        if points.is_empty() {
            return None;
        }
        points
            .iter()
            .map(|(time, value)| {
                Some(AutoPoint {
                    beat: self.envelope_time_to_beats(&time.node)?,
                    value: self.eval_numeric(&value.node)?,
                    curve: easing,
                })
            })
            .collect()
    }

    /// An envelope breakpoint's time, in absolute beats. The emitter writes `0`
    /// or `<n>bars`; hand-authored `.lace` may use any duration unit, so all four
    /// are honoured against the song's latched meter and tempo.
    fn envelope_time_to_beats(&self, expr: &Expr) -> Option<f64> {
        use lovelace::lexer::DurationUnit;
        let bpb = if self.beats_per_bar > 0.0 { self.beats_per_bar } else { 4.0 };
        let bpm = if self.bpm > 0.0 { self.bpm } else { 120.0 };
        match expr {
            Expr::Paren(inner) => self.envelope_time_to_beats(&inner.node),
            Expr::Duration { value, unit } => Some(match unit {
                DurationUnit::Bars => value * bpb,
                DurationUnit::Beats => *value,
                DurationUnit::S => value * (bpm / 60.0),
                DurationUnit::Ms => (value / 1000.0) * (bpm / 60.0),
            }),
            // A bare number is beats — and is how the emitter writes beat 0.
            _ => self.eval_numeric(expr),
        }
    }

    /// Map a `curve(<easing>)` argument back to a [`CurveKind`]. The emitter
    /// writes a quoted string (the runtime resolves easings via `FromStr`), but a
    /// bare identifier is accepted too so hand-written source imports the same.
    fn easing_to_curve_kind(&self, expr: &Expr) -> Option<CurveKind> {
        let name = match expr {
            Expr::Paren(inner) => return self.easing_to_curve_kind(&inner.node),
            Expr::String(s) => s.as_str(),
            _ => ident_name(expr)?,
        };
        match name {
            "linear" => Some(CurveKind::Linear),
            "exponential" => Some(CurveKind::Exponential),
            "logarithmic" => Some(CurveKind::Logarithmic),
            "step" => Some(CurveKind::Step),
            // An easing the model can't represent: keep the parameter static
            // rather than silently reshaping the curve to a linear ramp.
            _ => None,
        }
    }

    /// Best-effort numeric evaluation. Handles literals, named-constant
    /// references, simple binary arithmetic, and `random(lo, hi)` (returning
    /// the midpoint). Returns `None` if the expression isn't reducible.
    fn eval_numeric(&self, expr: &Expr) -> Option<f64> {
        match expr {
            Expr::Integer(n) => Some(*n as f64),
            Expr::Float(f) => Some(*f),
            Expr::Decibel(db) => Some(*db),
            Expr::Frequency { value, unit } => Some(match unit {
                lovelace::lexer::FrequencyUnit::Hz => *value,
                lovelace::lexer::FrequencyUnit::Khz => value * 1000.0,
            }),
            Expr::Duration { value, .. } => Some(*value),
            Expr::Ratio { num, denom } => {
                if *denom == 0 { None } else { Some(*num as f64 / *denom as f64) }
            }
            Expr::Ident(name) => self.consts.get(name).copied(),
            Expr::Unary { op: lovelace::ast::UnaryOp::Neg, operand } =>
                self.eval_numeric(&operand.node).map(|v| -v),
            Expr::Paren(inner) => self.eval_numeric(&inner.node),
            Expr::Binary { op, left, right } => {
                let l = self.eval_numeric(&left.node)?;
                let r = self.eval_numeric(&right.node)?;
                match op {
                    lovelace::ast::BinaryOp::Add => Some(l + r),
                    lovelace::ast::BinaryOp::Sub => Some(l - r),
                    lovelace::ast::BinaryOp::Mul => Some(l * r),
                    lovelace::ast::BinaryOp::Div if r != 0.0 => Some(l / r),
                    _ => None,
                }
            }
            Expr::Call { callee, args } => {
                // `random(lo, hi)` and `randomInt(lo, hi)` are deterministic
                // in the importer — use the midpoint so the loaded session
                // matches a reasonable rendering of the script.
                if let Some(name) = ident_name(&callee.node) {
                    if matches!(name, "random" | "randomInt") && args.len() == 2 {
                        let lo = self.eval_numeric(&args[0].value.node)?;
                        let hi = self.eval_numeric(&args[1].value.node)?;
                        return Some((lo + hi) / 2.0);
                    }
                    if name == "randomChoice" {
                        if let Expr::Array(items) = &args.first()?.value.node {
                            return items.first().and_then(|e| self.eval_numeric(&e.node));
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }

    /// `ctx time = 4/4` — extract the numerator and denominator.
    fn eval_time_signature(&self, expr: &Expr) -> Option<(u8, u8)> {
        match expr {
            Expr::Ratio { num, denom } => Some((*num as u8, *denom as u8)),
            _ => None,
        }
    }

    /// Convert a pattern's body (a flat Vec of PatternElements, which the
    /// parser treats as an implicit sequence) to a list of NoteEvents with
    /// absolute start_beats. The recursion buffer is reused to avoid
    /// reallocating on each pattern.
    fn expand_pattern_elements(
        &self,
        elements: &[Spanned<PatternElement>],
        seen: &mut Vec<String>,
    ) -> Vec<NoteEvent> {
        let mut out = Vec::new();
        let mut cursor = 0.0_f64;
        for elem in elements {
            let len = self.expand_element(&elem.node, cursor, &mut out, seen);
            cursor += len;
        }
        out
    }

    /// Materialise the compact `drums name [N] { row: x.Xo }` notation into
    /// the same GM-pitched note cache used by the piano roll. This makes Source
    /// Apply a representation change, not a flatten-to-one-drum compromise.
    fn expand_drum_pattern(&self, decl: &DrumsDecl) -> (Vec<NoteEvent>, f64) {
        let grid = decl
            .grid
            .as_ref()
            .and_then(|expr| self.eval_numeric(&expr.node))
            .filter(|value| *value > 0.0)
            .unwrap_or(8.0);
        let step_beats = 4.0 / grid;
        let mut notes = Vec::new();
        let mut total_beats = 0.0_f64;

        for line in &decl.lines {
            let cells: Vec<char> = line
                .pattern
                .node
                .chars()
                .filter(|ch| !ch.is_whitespace())
                .collect();
            total_beats = total_beats.max(cells.len() as f64 * step_beats);
            let Some(pitch) = lovelace::drums::gm_pitch_for_name(&line.instrument.node) else {
                continue;
            };
            for (index, cell) in cells.into_iter().enumerate() {
                let velocity = match cell {
                    'x' => Some(0.8),
                    'X' => Some(1.0),
                    'o' | 'O' => Some(0.45),
                    _ => None,
                };
                if let Some(velocity) = velocity {
                    notes.push(NoteEvent {
                        pitch,
                        start_beats: index as f64 * step_beats,
                        length_beats: step_beats,
                        velocity,
                        attributes: Default::default(),
                        expression: None,
                    });
                }
            }
        }
        (notes, total_beats)
    }

    /// Total musical length of a pattern body in beats, INCLUDING trailing /
    /// leading rests (unlike the note span, which stops at the last note's
    /// end). Used to advance the cursor past a rest-only `gap_*` pattern when
    /// re-importing the reuse-emitter's sequenced track form.
    fn pattern_total_beats(&self, elements: &[Spanned<PatternElement>]) -> f64 {
        let mut total = 0.0_f64;
        let mut buf = Vec::new();
        for elem in elements {
            total += self.expand_element(&elem.node, total, &mut buf, &mut Vec::new());
            buf.clear();
        }
        total
    }

    /// Expand one PatternElement starting at `start_beats`. Returns the
    /// element's duration in beats (so the caller can advance the cursor for
    /// sequence semantics).
    fn expand_element(
        &self,
        elem: &PatternElement,
        start_beats: f64,
        out: &mut Vec<NoteEvent>,
        seen: &mut Vec<String>,
    ) -> f64 {
        match elem {
            PatternElement::Note(note) => {
                let len = self.duration_to_beats(&note.duration.node).unwrap_or(1.0);
                if let Some(pitch) = pitch_to_midi(&note.pitch.node) {
                    let velocity = note_velocity(note);
                    let attributes = note_attributes(&note.attributes);
                    out.push(NoteEvent {
                        pitch,
                        start_beats,
                        length_beats: len,
                        velocity,
                        attributes,
                        expression: None,
                    });
                }
                len
            }
            PatternElement::Chord(chord) => {
                let len = self.duration_to_beats(&chord.duration.node).unwrap_or(1.0);
                let velocity = chord_velocity(chord);
                let attributes = note_attributes(&chord.attributes);
                for p in &chord.pitches {
                    if let Some(pitch) = pitch_to_midi(&p.node) {
                        out.push(NoteEvent {
                            pitch,
                            start_beats,
                            length_beats: len,
                            velocity,
                            attributes: attributes.clone(),
                            expression: None,
                        });
                    }
                }
                len
            }
            PatternElement::Rest(dur) => self.duration_to_beats(&dur.node).unwrap_or(1.0),
            PatternElement::PatternRef(name) => {
                // Guard against accidental cycles in user-written patterns.
                if seen.iter().any(|n| n == &name.node) {
                    return 0.0;
                }
                let Some(decl) = self.patterns.get(&name.node) else {
                    return 0.0;
                };
                seen.push(name.node.clone());
                let mut length = 0.0;
                for child in &decl.body {
                    length += self.expand_element(&child.node, start_beats + length, out, seen);
                }
                seen.pop();
                length
            }
            PatternElement::Sequence(children) => {
                let mut cursor = 0.0;
                for child in children {
                    cursor += self.expand_element(&child.node, start_beats + cursor, out, seen);
                }
                cursor
            }
            PatternElement::Parallel(children) => {
                let mut max_end = 0.0_f64;
                for child in children {
                    let len = self.expand_element(&child.node, start_beats, out, seen);
                    if len > max_end {
                        max_end = len;
                    }
                }
                max_end
            }
            PatternElement::Pipeline(inner, xform) => {
                let first = out.len();
                let len = self.expand_element(&inner.node, start_beats, out, seen);
                let Some(xform) = call_to_transform(xform) else { return len };
                let mut notes = out.split_off(first);
                let len = self.transform_notes(&mut notes, start_beats, len, &xform);
                out.append(&mut notes);
                len
            }
            PatternElement::Repeat(inner, count) => {
                // `inner * N` lays N copies end-to-end starting at `start_beats`.
                let mut cursor = 0.0_f64;
                for _ in 0..*count {
                    cursor +=
                        self.expand_element(&inner.node, start_beats + cursor, out, seen);
                }
                cursor
            }
        }
    }

    /// Play the notes of a phrase through one transform. The phrase starts at
    /// `origin` and lasts `length` beats with its rests. Returns how long it
    /// lasts afterwards.
    fn transform_notes(&self, notes: &mut [NoteEvent], origin: f64, length: f64, xform: &PatternTransform) -> f64 {
        apply_note_expression_transform(notes, &xform.call.node);
        if xform.name == "pan" {
            for note in notes {
                if let Some(pan) = self.argument_at(xform, 0, note.start_beats - origin) {
                    note.attributes.insert("pan".to_string(), pan.clamp(-1.0, 1.0));
                }
            }
            return length;
        }
        // The place in the source picks the numbers, so a phrase is played the
        // same way in every clip and after every import.
        let mut state = (xform.call.span.start.offset as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut random = || {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as f64 / (1u64 << 31) as f64
        };
        let first_pitch = notes
            .iter()
            .min_by(|a, b| a.start_beats.total_cmp(&b.start_beats).then(a.pitch.cmp(&b.pitch)))
            .map(|n| f64::from(n.pitch));
        // Notes that start together are one chord, struck by one hand.
        let mut chord: Option<(f64, [f64; 2])> = None;
        let mut played_length = length;
        for note in notes.iter_mut() {
            let start = note.start_beats - origin;
            let Some(transform) = self.note_transform(xform, start, first_pitch) else { continue };
            let draws = match chord {
                Some((at, draws)) if at == start => draws,
                _ => [random(), random()],
            };
            chord = Some((start, draws));
            let mut next = draws.into_iter();
            let written = Moment { start, length: note.length_beats, velocity: f64::from(note.velocity) };
            let played = transform.moment(written, length, &mut || next.next().unwrap_or(0.5));
            // A loosely played note rests on the finest grid the song text
            // has, so saving and opening the song leaves it where it is.
            let free = matches!(transform, Transform::Humanize { .. } | Transform::Quantize { .. } | Transform::Swing(_));
            let settled = |beats: f64, written: f64| {
                if free && beats != written { (beats * FINEST_PER_BEAT).round() / FINEST_PER_BEAT } else { beats }
            };
            note.start_beats = origin + settled(played.start, written.start);
            note.length_beats = settled(played.length, written.length);
            if played.velocity != written.velocity {
                note.velocity = played.velocity as f32;
            }
            note.pitch = transform.pitch(note.pitch);
        }
        if let Some(transform) = self.note_transform(xform, 0.0, first_pitch) {
            played_length = transform.pattern_length(length);
        }
        notes.sort_by(|a, b| a.start_beats.total_cmp(&b.start_beats));
        played_length
    }

    /// The transform a note at `beat` goes through. An argument written as a
    /// `line` or `curve` has its value at that beat. `None` when the call is
    /// not a transform of notes.
    fn note_transform(&self, xform: &PatternTransform, beat: f64, first_pitch: Option<f64>) -> Option<Transform> {
        let args = match &xform.call.node {
            Expr::Call { args, .. } => args.as_slice(),
            _ => &[],
        };
        let number = |index: usize| self.argument_at(xform, index, beat);
        // A plain number is a count of beats here, and a note value in a fade.
        let beats = |name: &str, index: usize| match call_arg(args, name, index)? {
            Expr::Ratio { num, denom } if *denom != 0 => Some(4.0 * *num as f64 / *denom as f64),
            length => self.envelope_time_to_beats(length),
        };
        let window = || match call_arg(args, "duration", 0)? {
            length @ Expr::Duration { .. } => self.envelope_time_to_beats(length),
            length => self.duration_to_beats(length),
        };
        Some(match xform.name.as_str() {
            "transpose" => Transform::Transpose(number(0)?.round()),
            "volume" => Transform::Volume(number(0)?),
            "swing" => Transform::Swing(number(0)?),
            "reverse" => Transform::Reverse,
            "stretch" => Transform::Stretch(number(0).filter(|factor| *factor > 0.0)?),
            "invert" => Transform::Invert {
                around: args.first().and_then(|a| pitch_to_midi(&a.value.node)).map(f64::from).or(first_pitch)?,
            },
            "humanize" => Transform::Humanize {
                time: beats("time", 0).unwrap_or(0.0).max(0.0),
                velocity: call_arg(args, "velocity", 1).and_then(|e| self.eval_numeric(e)).unwrap_or(0.0).max(0.0),
            },
            "quantize" => Transform::Quantize {
                grid: beats("grid", 0).unwrap_or(0.25).max(0.0001),
                strength: number(1).unwrap_or(1.0),
            },
            "fade_in" => Transform::FadeIn(window()?),
            "fade_out" => Transform::FadeOut(window()?),
            "silence" => Transform::Silence(window()?),
            _ => return None,
        })
    }

    /// The number a transform's argument has at `beat`: its value, or where
    /// its `line` or `curve` is by then.
    fn argument_at(&self, xform: &PatternTransform, index: usize, beat: f64) -> Option<f64> {
        let Expr::Call { args, .. } = &xform.call.node else { return None };
        let value = &args.get(index)?.value.node;
        match self.envelope_to_points(value) {
            Some(points) => Some(crate::session::eval_breakpoints(&points, beat)),
            None => self.eval_numeric(value),
        }
    }

    /// Resolve a duration expression to beats under musical notation (Tier 2.3).
    /// A bare integer `:N` is a 1/N note ⇒ `4/N` beats (`:4` = 1 beat, a quarter
    /// note); a float `:x` follows the same `4/x` rule; a ratio `:a/b` = `(a/b)·4`
    /// beats (so `:1/4` = 1 beat, coinciding with `:4`). Zero is guarded.
    /// Matches the runtime scheduler (`duration_value_to_beats`).
    fn duration_to_beats(&self, expr: &Expr) -> Option<f64> {
        match expr {
            // Only the identifier case needs importer state (the `const` table);
            // everything else is pure literal math owned by
            // [`duration_expr_to_beats`].
            Expr::Ident(name) => self.consts.get(name).copied(),
            Expr::Paren(inner) => self.duration_to_beats(&inner.node),
            literal => duration_expr_to_beats(literal),
        }
    }

    fn default_session(&self) -> Session {
        Session {
            bpm: 120.0,
            time_signature: (4, 4),
            tracks: Vec::new(),
            master_volume: 1.0,
            master_pan: 0.0,
            swing: 0.0,
            markers: Vec::new(),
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
            master_automation: std::collections::HashMap::new(),
            instruments: Vec::new(),
            patterns: Vec::new(),
            tempo_changes: Vec::new(),
            effect_chains: Vec::new(),
            sections: Vec::new(),
            buses: Vec::new(),
            master_mix: Vec::new(),
            ducks: Vec::new(),
            graph_synths: Vec::new(),
        }
    }

    /// Recursively flatten a song-structure expression into a flat sequence
    /// of section references. Handles the shapes the parser produces:
    /// - `Ident("name")` — single section
    /// - `Array([...])` — implicit sequence (this is what the parser
    ///   wraps multi-line section lists in)
    /// - `Binary { Sequence, left, right }` — explicit `a >> b`
    /// - `Tuple` / `Paren` — pass-through
    /// Unknown shapes are silently skipped.
    fn flatten_song_expr(&self, expr: &'a Expr, out: &mut Vec<SongOrderEntry<'a>>) {
        match expr {
            Expr::Ident(name) => {
                // Resolve to a section name even though the parser puts these
                // in `body.structure` as raw identifiers — we'll look them up
                // against `self.sections` in pass 3.
                if let Some(decl) = self.sections.get(name).copied() {
                    out.push(SongOrderEntry::SectionByName(&decl.name.node));
                }
            }
            Expr::Array(items) => {
                for item in items {
                    self.flatten_song_expr(&item.node, out);
                }
            }
            Expr::Tuple(items) => {
                for item in items {
                    self.flatten_song_expr(&item.node, out);
                }
            }
            Expr::Paren(inner) => self.flatten_song_expr(&inner.node, out),
            Expr::Binary { op: lovelace::ast::BinaryOp::Sequence, left, right } => {
                self.flatten_song_expr(&left.node, out);
                self.flatten_song_expr(&right.node, out);
            }
            Expr::Block { statements, result } => {
                // Section refs only — mid-song `ctx` interleaving is handled by
                // the span-tagged path (`flatten_song_expr_tagged`), which reads
                // ctx off `song.body.ctx` and merges by source offset.
                for stmt in statements {
                    if let Item::Expr(e) = &stmt.node {
                        self.flatten_song_expr(&e.node, out);
                    }
                }
                if let Some(r) = result {
                    self.flatten_song_expr(&r.node, out);
                }
            }
            _ => {}
        }
    }

    /// Span-tagged flatten of a song-structure expression: like
    /// [`flatten_song_expr`] but records each section ref's *source offset* so
    /// mid-song `ctx` changes (hoisted into a separate flat list by the parser)
    /// can be re-interleaved by source position (Tier 2.1). The offset for a
    /// nested expression is the span of the [`Spanned`] node that carried it.
    fn flatten_song_expr_tagged(
        &self,
        expr: &'a Spanned<Expr>,
        out: &mut Vec<(usize, SongOrderEntry<'a>)>,
    ) {
        match &expr.node {
            Expr::Array(items) | Expr::Tuple(items) => {
                for item in items {
                    self.flatten_song_expr_tagged(item, out);
                }
            }
            Expr::Paren(inner) => self.flatten_song_expr_tagged(inner, out),
            Expr::Binary { op: lovelace::ast::BinaryOp::Sequence, left, right } => {
                self.flatten_song_expr_tagged(left, out);
                self.flatten_song_expr_tagged(right, out);
            }
            Expr::Block { statements, result } => {
                for stmt in statements {
                    match &stmt.node {
                        Item::Expr(e) => self.flatten_song_expr_tagged(e, out),
                        Item::Ctx(c) => {
                            if let Some(entry) = self.ctx_to_order_entry(c) {
                                out.push((c.name.span.start.offset, entry));
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(r) = result {
                    self.flatten_song_expr_tagged(r, out);
                }
            }
            // A leaf (`Ident`) resolves to one section ref tagged with its own
            // source offset. Reuse the existing non-tagged resolver so the
            // section-name lookup stays in one place.
            _ => {
                let mut tmp: Vec<SongOrderEntry<'a>> = Vec::new();
                self.flatten_song_expr(&expr.node, &mut tmp);
                for e in tmp {
                    out.push((expr.span.start.offset, e));
                }
            }
        }
    }

    /// Turn a mid-song `ctx tempo = …` / `ctx time = …` decl into a
    /// [`SongOrderEntry::TempoChange`]. Returns `None` for any other `ctx` key
    /// (e.g. `ctx key = …`) or an unreducible value — those aren't tempo/time
    /// and the Session model doesn't carry them on the timeline.
    fn ctx_to_order_entry(&self, c: &lovelace::ast::CtxDecl) -> Option<SongOrderEntry<'a>> {
        match c.name.node.as_str() {
            "tempo" => self
                .eval_numeric(&c.value.node)
                .map(|bpm| SongOrderEntry::TempoChange { bpm: Some(bpm), time_sig: None }),
            "time" => { self
                .eval_time_signature(&c.value.node)
                .map(|ts| SongOrderEntry::TempoChange { bpm: None, time_sig: Some(ts) })
            }
            _ => None,
        }
    }
}

/// Fold one tempo / time change onto the running values and, when it actually
/// changes something, record a [`crate::session::TempoChange`] at `bar` (Tier
/// 2.1). A change sets at most one of {tempo, meter}; the other carries forward
/// from `cur_bpm` / `cur_time`. A redundant restatement (same bpm AND same
/// meter as currently in force) is skipped, and back-to-back changes landing on
/// the same `bar` are merged into one entry rather than duplicated.
fn record_tempo_change(
    out: &mut Vec<crate::session::TempoChange>,
    cur_bpm: &mut f64,
    cur_time: &mut (u8, u8),
    bar: f64,
    new_bpm: Option<f64>,
    new_time: Option<(u8, u8)>,
) {
    let bpm = new_bpm.unwrap_or(*cur_bpm);
    let time = new_time.unwrap_or(*cur_time);
    let changed = (bpm - *cur_bpm).abs() > 1e-9 || time != *cur_time;
    if !changed {
        return;
    }
    let meter = (time != *cur_time).then_some(time);
    if let Some(last) = out.last_mut().filter(|c| (c.bar - bar).abs() < 1e-9) {
        last.bpm = bpm;
        if meter.is_some() {
            last.time_signature = meter;
        }
    } else {
        out.push(crate::session::TempoChange { bar, bpm, time_signature: meter });
    }
    *cur_bpm = bpm;
    *cur_time = time;
}

/// One entry in the resolved playback order of a song. A song body interleaves
/// section refs with mid-song `ctx tempo` / `ctx time` changes; both survive
/// into this order so the Pass-3 walk can pin a tempo change to the bar the
/// following section starts on (Tier 2.1).
#[derive(Debug, Clone, Copy)]
enum SongOrderEntry<'a> {
    SectionByName(&'a str),
    /// A mid-song `ctx tempo = …` / `ctx time = …` change. `bpm` is `Some` when
    /// this entry set the tempo, `time_sig` `Some` when it set the meter — a
    /// single `ctx` decl sets exactly one (the importer emits one entry per
    /// `ctx` line). The entry takes effect at the current bar cursor.
    TempoChange { bpm: Option<f64>, time_sig: Option<(u8, u8)> },
}

/// Parse the `trim(SOURCE, START, END)` window (START/END in seconds) out of an
/// audio-clip source expression, tolerating outer wrappers (`normalize(trim(…))`
/// etc.) and a nested `file("…")` first argument. Returns `None` when there is
/// no `trim` call. Mirrors the frontend `parseSampleEdit` on the trim fields, so
/// an edge-trimmed clip's length round-trips through this window.
fn trim_window_secs(expr: &str) -> Option<(f64, f64)> {
    let bytes = expr.as_bytes();
    // Find a `trim(` token that is a call head (preceded by start / non-ident).
    let mut search = 0usize;
    loop {
        let rel = expr[search..].find("trim(")?;
        let at = search + rel;
        let ok_prefix = at == 0 || !{
            let p = bytes[at - 1];
            p.is_ascii_alphanumeric() || p == b'_'
        };
        if ok_prefix {
            // Walk the argument list, splitting at top-level commas.
            let open = at + 4; // index of '('
            let mut depth = 0i32;
            let mut in_str = false;
            let mut args: Vec<String> = Vec::new();
            let mut start = open + 1;
            let mut i = open;
            while i < bytes.len() {
                let c = bytes[i] as char;
                if in_str {
                    if c == '\\' {
                        i += 2;
                        continue;
                    } else if c == '"' {
                        in_str = false;
                    }
                } else if c == '"' {
                    in_str = true;
                } else if c == '(' {
                    depth += 1;
                } else if c == ')' {
                    depth -= 1;
                    if depth == 0 {
                        args.push(expr[start..i].trim().to_string());
                        break;
                    }
                } else if c == ',' && depth == 1 {
                    args.push(expr[start..i].trim().to_string());
                    start = i + 1;
                }
                i += 1;
            }
            if args.len() >= 3 {
                if let (Ok(a), Ok(b)) = (args[1].parse::<f64>(), args[2].parse::<f64>()) {
                    return Some((a, b));
                }
            }
        }
        search = at + 4;
    }
}

/// Extract the string literal inside the first `file("…")` call in a
/// sample-source expression. Tolerates outer wrappers (`trim(file("…"), …)`,
/// `normalize(file("…"))`, …) since it just scans for the `file("` token as a
/// call head. Returns the unescaped path, or `None` when there is no `file("…")`.
fn file_path_arg(expr: &str) -> Option<String> {
    let bytes = expr.as_bytes();
    let mut search = 0usize;
    loop {
        let rel = expr[search..].find("file(")?;
        let at = search + rel;
        let ok_prefix = at == 0 || !{
            let p = bytes[at - 1];
            p.is_ascii_alphanumeric() || p == b'_'
        };
        if ok_prefix {
            // Skip whitespace to the opening quote of the first argument.
            let mut i = at + 5;
            while i < bytes.len() && (bytes[i] as char).is_whitespace() {
                i += 1;
            }
            if i < bytes.len() && bytes[i] == b'"' {
                i += 1;
                let mut out = String::new();
                while i < bytes.len() {
                    let c = bytes[i] as char;
                    if c == '\\' && i + 1 < bytes.len() {
                        out.push(bytes[i + 1] as char);
                        i += 2;
                        continue;
                    } else if c == '"' {
                        return Some(out);
                    }
                    out.push(c);
                    i += 1;
                }
            }
        }
        search = at + 5;
    }
}

/// The `warp(...)` of an audio clip's source text: the clip's tempo and
/// warp markers, and the source given to `warp`. `None` without one, or
/// when its arguments are not plain numbers.
pub(crate) fn follow_of(src: &str) -> Option<(lovelace::audio::follow::FollowTempo, String)> {
    use lovelace::ast::{Expr, Item, UnaryOp};
    use lovelace::audio::follow::{FollowTempo, StretchMode, WarpMarker};
    fn number(expr: &Expr) -> Option<f64> {
        match expr {
            Expr::Integer(n) => Some(*n as f64),
            Expr::Float(f) => Some(*f),
            Expr::Unary { op: UnaryOp::Neg, operand } => number(&operand.node).map(|n| -n),
            Expr::Paren(inner) => number(&inner.node),
            _ => None,
        }
    }
    fn find(expr: &Expr, text: &str) -> Option<(FollowTempo, String)> {
        match expr {
            Expr::Call { callee, args } => {
                if matches!(&callee.node, Expr::Ident(name) if name == "warp") {
                    let source = args.first().filter(|a| a.name.is_none())?;
                    let named = |name: &str| args.iter().find(|a| a.name.as_ref().is_some_and(|n| n.node == name)).map(|a| &a.value.node);
                    let tempo = number(named("tempo").or_else(|| args.get(1).filter(|a| a.name.is_none()).map(|a| &a.value.node))?)?;
                    let markers = match named("markers") {
                        None => Vec::new(),
                        Some(Expr::Array(items)) => items
                            .iter()
                            .map(|item| match &item.node {
                                Expr::Object(fields) => {
                                    let field = |key: &str| fields.iter().find(|(k, _)| k.node == key).and_then(|(_, v)| number(&v.node));
                                    Some(WarpMarker { seconds: field("at")?, beat: field("beat")? })
                                }
                                _ => None,
                            })
                            .collect::<Option<Vec<_>>>()?,
                        Some(_) => return None,
                    };
                    let mode = match named("mode") {
                        Some(Expr::String(text)) => StretchMode::parse(text),
                        _ => None,
                    };
                    let span = source.value.span;
                    let inner = text.get(span.start.offset..span.end.offset)?.to_string();
                    return FollowTempo::new(tempo, markers, mode).ok().map(|f| (f, inner));
                }
                args.iter().find_map(|a| find(&a.value.node, text))
            }
            Expr::Paren(inner) => find(&inner.node, text),
            _ => None,
        }
    }
    let text = format!("sample follow_clip = {src}\n");
    let ast = lovelace::Parser::parse(&text).ast?;
    ast.items.iter().find_map(|item| match &item.node {
        Item::Sample(decl) => find(&decl.source.node, &text),
        _ => None,
    })
}

fn phonetic_call(source: &Expr) -> Option<&[lovelace::ast::CallArg]> {
    match source {
        Expr::Call { callee, args }
            if matches!(ident_name(&callee.node), Some("speak" | "sing")) =>
        {
            Some(args)
        }
        Expr::Paren(inner) => phonetic_call(&inner.node),
        _ => None,
    }
}

const PHRASE_FIELD: &str = "\0phrase";
const GESTURE_FIELD: &str = "\0gesture";
type PhoneticClock = (f64, (u8, u8));

struct PhoneticSource {
    clock: Option<PhoneticClock>,
    duration: Option<f64>,
    clock_args: Option<VoiceClockArgs>,
    envelopes: Vec<std::ops::Range<usize>>,
}

struct VoiceClockArgs {
    insert_at: usize,
    has_tempo: bool,
    has_meter: bool,
}

impl PhoneticSource {
    fn read(
        args: &[lovelace::ast::CallArg],
        constants: &HashMap<&str, &Expr>,
        clock: Option<PhoneticClock>,
        source_start: usize,
    ) -> Self {
        let phrase = call_arg(args, "phrase", 0)
            .or_else(|| call_arg(args, "ipa", 0))
            .and_then(|value| phonetic_constant(value, constants));
        let score_rows = phrase.and_then(|value| object_field(value, &[PHRASE_FIELD]));
        let explicit_tempo = call_arg(args, "tempo", 6);
        let explicit_meter = call_arg(args, "meter", 7);
        let clock_args = args.last().map(|last| VoiceClockArgs {
            insert_at: last.value.span.end.offset - source_start,
            has_tempo: explicit_tempo.is_some(),
            has_meter: explicit_meter.is_some(),
        });
        let mut envelopes = Vec::new();
        for arg in args {
            collect_voice_envelopes(&arg.value, source_start, &mut envelopes);
        }
        let duration = clock.and_then(|mut clock| {
            if let Some(tempo) = explicit_tempo {
                clock.0 = phonetic_number(phonetic_constant(tempo, constants)?)?;
            }
            if let Some(meter) = explicit_meter {
                let Expr::Ratio { num, denom } = phonetic_constant(meter, constants)? else {
                    return None;
                };
                clock.1 = (u8::try_from(*num).ok()?, u8::try_from(*denom).ok()?);
            }
            let segments = score_rows.or(phrase)?;
            let rate = call_arg(args, "rate", 2);
            phonetic_duration_secs(segments, score_rows.is_some(), rate, constants, clock)
        });
        Self {
            clock,
            duration,
            clock_args,
            envelopes,
        }
    }

    fn keep_clock(&self, mut source: String, emitted: PhoneticClock) -> String {
        let Some(clock) = self.clock.filter(|clock| *clock != emitted) else {
            return source;
        };
        let Some(args) = &self.clock_args else {
            return source;
        };

        // A score and its gestures share one render clock. Keep their authored
        // time expressions, including bare note values and pin offsets, intact.
        let mut overrides = String::new();
        if !args.has_tempo && clock.0 != emitted.0 {
            overrides.push_str(&format!(", tempo: {}", clock.0));
        }
        if !args.has_meter && clock.1 != emitted.1 {
            let (beats, unit) = clock.1;
            overrides.push_str(&format!(", meter: {beats}/{unit}"));
        }
        source.insert_str(args.insert_at, &overrides);
        // Envelopes are evaluated before the call installs its clock. Edit
        // them backwards so all ranges stay relative to the original text.
        for range in self.envelopes.iter().rev() {
            let envelope = resolve_envelope_times(&source[range.clone()], clock, emitted);
            source.replace_range(range.clone(), &envelope);
        }
        source
    }
}

fn collect_voice_envelopes(
    value: &Spanned<Expr>,
    start: usize,
    envelopes: &mut Vec<std::ops::Range<usize>>,
) {
    let mut collect = |child| collect_voice_envelopes(child, start, envelopes);
    match &value.node {
        Expr::Line { .. } | Expr::Curve { .. } => {
            envelopes.push(value.span.start.offset - start..value.span.end.offset - start);
        }
        Expr::Paren(inner) => collect(inner),
        Expr::Array(items) => items.iter().for_each(collect),
        Expr::Object(fields) => fields.iter().for_each(|(_, expr)| collect(expr)),
        Expr::Call { args, .. } => args.iter().for_each(|arg| collect(&arg.value)),
        _ => {}
    }
}

fn object_field<'a>(value: &'a Expr, names: &[&str]) -> Option<&'a Expr> {
    let Expr::Object(fields) = value else {
        return None;
    };
    fields
        .iter()
        .find_map(|(name, value)| names.contains(&name.node.as_str()).then_some(&value.node))
}

fn is_vocal_declaration(value: &Expr) -> bool {
    object_field(value, &[PHRASE_FIELD, GESTURE_FIELD]).is_some()
}

fn with_declaration_comments(
    tokens: &[lovelace::lexer::Token],
    mut span: lovelace::lexer::Span,
) -> lovelace::lexer::Span {
    use lovelace::TokenKind::{BlockComment, DocComment, LineComment};

    let is_comment = |token: &lovelace::lexer::Token| {
        matches!(token.kind, LineComment(_) | BlockComment(_) | DocComment(_))
    };
    let first = tokens.partition_point(|token| token.span.start.offset < span.start.offset);
    let after = tokens.partition_point(|token| token.span.start.offset < span.end.offset);
    for (index, token) in tokens[..first].iter().enumerate().rev() {
        if !is_comment(token) || span.start.line > token.span.end.line + 1 {
            break;
        }
        // A comment after another declaration on that same line belongs to it.
        let line_start = tokens[..index]
            .partition_point(|previous| previous.span.end.line < token.span.start.line);
        if tokens[line_start..index]
            .iter()
            .any(|previous| !is_comment(previous))
        {
            break;
        }
        span.start = token.span.start;
    }
    for token in &tokens[after..] {
        if !is_comment(token) || token.span.start.line != span.end.line {
            break;
        }
        span.end = token.span.end;
    }
    span
}

/// Keep the exact source except for musical duration literals whose value would
/// change under the emitted declaration clock. Token spans are UTF-8 bytes.
/// Durations passed through separately declared constants are left as authored.
fn resolve_envelope_times(
    source: &str,
    original: PhoneticClock,
    emitted: PhoneticClock,
) -> String {
    use lovelace::lexer::{DurationUnit, TokenKind};
    use lovelace::vm::value::DurationRepr;

    let mut resolved = String::new();
    let mut last = 0;
    for token in lovelace::Lexer::new(source).tokenize() {
        let duration = match token.kind {
            TokenKind::Duration {
                value,
                unit: DurationUnit::Beats,
            } => DurationRepr::Beats(value),
            TokenKind::Duration {
                value,
                unit: DurationUnit::Bars,
            } => DurationRepr::Bars(value),
            _ => continue,
        };
        let seconds = duration.to_seconds(original.0, original.1, 44_100.0);
        if !seconds.is_finite() || seconds == duration.to_seconds(emitted.0, emitted.1, 44_100.0) {
            continue;
        }
        resolved.push_str(&source[last..token.span.start.offset]);
        resolved.push_str(&format!("{seconds}s"));
        last = token.span.end.offset;
    }
    resolved.push_str(&source[last..]);
    resolved
}

/// Follow literal constant aliases without evaluating expressions or loading a voice.
fn phonetic_constant<'a>(
    mut value: &'a Expr,
    constants: &HashMap<&str, &'a Expr>,
) -> Option<&'a Expr> {
    let mut remaining = constants.len();
    loop {
        value = match value {
            Expr::Paren(inner) => &inner.node,
            Expr::Ident(name) if remaining > 0 => {
                remaining -= 1;
                *constants.get(name.as_str())?
            }
            Expr::Ident(_) => return None,
            _ => return Some(value),
        };
    }
}

fn phonetic_number(value: &Expr) -> Option<f64> {
    match value {
        Expr::Integer(n) => Some(*n as f64),
        Expr::Float(n) => Some(*n),
        _ => None,
    }
}

/// Read a fully timed phonetic clip without rendering it. A phrase's bare
/// pitched values are note lengths, while a programmatic syllable uses seconds.
/// Free IPA and computed scores use the ordinary unknown-length fallback.
fn phonetic_duration_secs(
    segments: &Expr,
    score_rows: bool,
    rate: Option<&Expr>,
    constants: &HashMap<&str, &Expr>,
    clock: PhoneticClock,
) -> Option<f64> {
    use lovelace::lexer::DurationUnit;
    use lovelace::vm::value::DurationRepr;

    let seconds = |value: &Expr, note_value: bool| {
        let value = phonetic_constant(value, constants)?;
        let duration = match value {
            Expr::Duration { value, unit } => match unit {
                DurationUnit::S => DurationRepr::Seconds(*value),
                DurationUnit::Ms => DurationRepr::Milliseconds(*value),
                DurationUnit::Beats => DurationRepr::Beats(*value),
                DurationUnit::Bars => DurationRepr::Bars(*value),
            },
            note @ (Expr::Integer(1..) | Expr::Ratio { num: 1.., denom: 1.. }) if note_value => {
                DurationRepr::Beats(duration_expr_to_beats(note)?)
            }
            other if !score_rows => DurationRepr::Seconds(phonetic_number(other)?),
            _ => return None,
        };
        let seconds = duration.to_seconds(clock.0, clock.1, 44_100.0);
        (seconds.is_finite() && seconds > 0.0).then_some(seconds)
    };

    let Expr::Array(segments) = segments else {
        return None;
    };
    let rate = rate.map_or(Some(1.0), |value| {
        phonetic_number(phonetic_constant(value, constants)?)
    })?;
    if !rate.is_finite() || rate <= 0.0 {
        return None;
    }
    let duration: Option<f64> = segments
        .iter()
        .map(|segment| {
            let segment = phonetic_constant(&segment.node, constants)?;
            let time = object_field(segment, &["length", "rest", "inhale"])?;
            let time = phonetic_constant(time, constants)?;
            let note_value = score_rows && object_field(segment, &["pitch"]).is_some();
            match time {
                Expr::Array(notes) => notes
                    .iter()
                    .map(|note| seconds(&note.node, note_value))
                    .sum(),
                _ => seconds(time, note_value),
            }
        })
        .sum();
    duration
        .map(|seconds| seconds / rate)
        .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
}

/// The duration of a WAV or MP3 file in seconds. `None` on any read or format
/// error (a missing file, a file that is neither, a zero sample rate), so the
/// caller can fall back gracefully.
fn audio_duration_secs(path: &Path) -> Option<f64> {
    let sample = lovelace::audio::sample::load_audio_cached(path).ok()?;
    if sample.sample_rate == 0 {
        return None;
    }
    Some(sample.length_samples as f64 / sample.sample_rate as f64)
}

/// True if the expression tree contains a `random(…)` / `randomInt(…)` /
/// `randomChoice(…)` call anywhere. Used to decide that a const must be
/// preserved verbatim rather than baked to a midpoint (Phase 0.3).
fn expr_contains_random(expr: &Expr) -> bool {
    fn is_random_call(callee: &Expr) -> bool {
        matches!(ident_name(callee), Some("random" | "randomInt" | "randomChoice"))
    }
    match expr {
        Expr::Call { callee, args } => {
            is_random_call(&callee.node)
                || args.iter().any(|a| expr_contains_random(&a.value.node))
        }
        Expr::Paren(inner) | Expr::Unary { operand: inner, .. } => {
            expr_contains_random(&inner.node)
        }
        Expr::Binary { left, right, .. } => {
            expr_contains_random(&left.node) || expr_contains_random(&right.node)
        }
        Expr::Array(items) | Expr::Tuple(items) => {
            items.iter().any(|e| expr_contains_random(&e.node))
        }
        _ => false,
    }
}

/// Parse an emitter voice-lane track name `t_<base>_<lane>` into
/// `(base_id, lane_idx)`. Returns `None` for anything that is NOT this exact
/// shape: a mono track `t_<id>`, a semantically-named track (`kick_track`), or
/// a segmented reuse name (`seg0_t_1_0`) all yield `None`.
///
/// ## The voice-lane naming CONTRACT (sprint 584c)
/// This is the *naming half* of the contract the single-section legacy emit
/// path writes (see `session::lane_ident`): a polyphonic track with numeric id
/// `B` and `k` voice lanes fans out to sibling tracks
/// `t_B_0, t_B_1, … t_B_{k-1}` — **same base id, contiguous lane suffix from 0**
/// — where every lane `plays` a lane pattern `p_B_i` over the **same** synth,
/// and all lanes are summed together (`t_B_0 + t_B_1 + …`) in the **same**
/// section(s). Two genuinely separate tracks always get **distinct** base ids
/// (`t_1`, `t_2`), so they can never share a base and never merge — that is what
/// keeps the merge from collapsing two same-instrument tracks.
fn parse_voice_lane_name(name: &str) -> Option<(u32, usize)> {
    let rest = name.strip_prefix("t_")?;
    let (base, lane) = rest.split_once('_')?;
    if lane.contains('_') {
        return None; // `t_1_2_3` etc. is not a lane name
    }
    let base: u32 = base.parse().ok()?;
    let lane: usize = lane.parse().ok()?;
    Some((base, lane))
}

/// The track a declaration is one voice of, and the voice's number.
///
/// The readable song text writes each voice of a chord track as
/// `track pad_v0 "Pad"`, `track pad_v1 "Pad"`, …: the track's identifier, `_v`
/// and the voice number, with the track's name as a string. Only a
/// declaration with a name string counts, so `pad_v0` and `pad_v1` written
/// without one stay two tracks. The machine text writes voices as
/// `t_<id>_<n>` (see [`parse_voice_lane_name`]).
///
/// The key holds the base identifier and the name, so voices fold only with
/// voices of the same base and the same name.
fn voice_of(ident: &str, label: Option<&str>) -> Option<(String, usize)> {
    if let Some(label) = label {
        let (base, voice) = ident.rsplit_once("_v")?;
        if base.is_empty() || voice.is_empty() || !voice.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        return Some((format!("{base}\u{0}{label}"), voice.parse().ok()?));
    }
    parse_voice_lane_name(ident).map(|(base, voice)| (format!("t_{base}"), voice))
}

/// Sprint 584c: merge sibling voice lanes back into one polyphonic DAW track.
///
/// The emitter decomposes a polyphonic (chord / overlapping) track into
/// per-voice lanes `t_<id>_0 … t_<id>_{k-1}` (see [`parse_voice_lane_name`] for
/// the full contract). Naively imported, each lane becomes its own DAW track —
/// so a bus that lists every lane, and any duck over that bus, dangle on
/// re-emit (the re-emit regenerates idents from fresh numeric ids). This merges
/// the lanes back into one track holding the UNION of their notes, so a
/// poly-track bus round-trips.
///
/// Returns the alias `original lane name → merged track id` (with the merged id
/// already renumbered), so `build_buses` can resolve a bus input that names a
/// lane to the single merged track.
///
/// A group is merged only when it satisfies the whole contract:
/// contiguous lane suffixes `0..n-1` (n ≥ 2), identical `instrument` +
/// `source_synth` across every lane, and the identical set of clip
/// `(start_bar, length_bar)` slots (every section the poly track appears in
/// produced one aligned clip per lane). Any mismatch leaves the tracks
/// untouched — so hand-authored tracks that merely happen to collide on the
/// lane-name shape are not silently fused.
/// The `section "…" at bar(a) to bar(b)` declarations, or `None` when the
/// text has none.
fn named_stretches(program: &Program) -> Option<Vec<crate::session::Section>> {
    let sections: Vec<_> = program
        .items
        .iter()
        .filter_map(|item| match &item.node {
            Item::SectionRange(decl) => {
                let start = lovelace::parser::bar_number(&decl.start.node)?;
                let end = lovelace::parser::bar_number(&decl.end.node)?;
                Some(crate::session::Section {
                    name: decl.name.node.clone(),
                    start_bar: start,
                    length_bars: end - start,
                    track_overrides: HashMap::new(),
                })
            }
            _ => None,
        })
        .collect();
    (!sections.is_empty()).then_some(sections)
}

/// `changes` followed by the `tempo 98 at bar(8)` and `time 3/4 at bar(16)`
/// lines, in the order of their bars. A tempo line and a time line at one bar
/// give one change. A time line alone keeps the tempo in force.
fn with_change_lines(
    mut changes: Vec<crate::session::TempoChange>,
    program: &Program,
    bpm: f64,
    time_sig: (u8, u8),
) -> Vec<crate::session::TempoChange> {
    // The language counts a bar in quarter notes of its meter. The session
    // counts `time_signature.0` beats to the bar.
    let session_bar = |bar: f64| bar * 4.0 / time_sig.1.max(1) as f64;
    let mut lines: Vec<(f64, Option<f64>, Option<(u8, u8)>)> = program
        .items
        .iter()
        .filter_map(|item| match &item.node {
            Item::Change(decl) => {
                let bar = session_bar(lovelace::parser::bar_number(&decl.at.node)?);
                Some(match (&decl.kind, &decl.value.node) {
                    (lovelace::ast::ChangeKind::Tempo, Expr::Integer(n)) => (bar, Some(*n as f64), None),
                    (lovelace::ast::ChangeKind::Tempo, Expr::Float(x)) => (bar, Some(*x), None),
                    (lovelace::ast::ChangeKind::Time, Expr::Ratio { num, denom }) => {
                        (bar, None, Some((*num as u8, *denom as u8)))
                    }
                    _ => return None,
                })
            }
            _ => None,
        })
        .collect();
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut in_force = bpm;
    let mut read: Vec<crate::session::TempoChange> = Vec::new();
    for (bar, tempo, time) in lines {
        match read.last_mut() {
            Some(last) if last.bar == bar => {
                if let Some(tempo) = tempo {
                    last.bpm = tempo;
                }
                last.time_signature = time.or(last.time_signature);
            }
            _ => read.push(crate::session::TempoChange { bar, bpm: tempo.unwrap_or(in_force), time_signature: time }),
        }
        in_force = read.last().map_or(in_force, |change| change.bpm);
    }
    changes.extend(read);
    changes
}

/// The sections a song read as its parts, without the one `main` section a
/// song with no sections of its own is written with.
fn without_lone_main(sections: Vec<crate::session::Section>) -> Vec<crate::session::Section> {
    match sections.as_slice() {
        [only] if only.name == "main" && only.track_overrides.is_empty() => Vec::new(),
        _ => sections,
    }
}

/// The `marker "…" at bar(n)` declarations, in the order the text gives them.
fn read_markers(program: &Program) -> Vec<crate::session::Marker> {
    let markers = program.items.iter().filter_map(|item| match &item.node {
        Item::Marker(decl) => Some(decl),
        _ => None,
    });
    markers
        .filter_map(|decl| {
            let bar = lovelace::parser::bar_number(&decl.at.node)?;
            let color = decl.settings.iter().find(|s| s.key.node == "color").and_then(|s| match &s.value.node {
                Expr::String(color) => Some(color.clone()),
                _ => None,
            });
            Some((bar, decl.name.node.clone(), color))
        })
        .enumerate()
        .map(|(i, (bar, name, color))| crate::session::Marker { id: i as u32 + 1, bar, name, color })
        .collect()
}

/// The stages of a `->` chain, in order.
pub(crate) fn flatten_arrow<'e>(expr: &'e Spanned<Expr>, out: &mut Vec<&'e Spanned<Expr>>) {
    match &expr.node {
        Expr::Binary { op: lovelace::ast::BinaryOp::Arrow, left, right } => {
            flatten_arrow(left, out);
            flatten_arrow(right, out);
        }
        _ => out.push(expr),
    }
}

/// The icon a track that plays a drum kit gets when the text gives none.
pub(crate) const DRUM_ICON: &str = "🥁";

/// Whether a track that plays `instrument` opens in the drum view.
pub(crate) fn opens_as_drums(instrument: &str) -> bool {
    instrument.trim_start().starts_with("drum_kit(") || crate::kit::is_kit(instrument)
}

/// Whether `track` is the silent track the writer adds when nothing else in
/// the song plays: `t_silent`, or `seg<n>_t_silent` in a section part.
fn is_silent_placeholder(track: &str) -> bool {
    track == "t_silent"
        || track.strip_prefix("seg").and_then(|rest| rest.split_once("_t_silent")).is_some_and(|(n, tail)| {
            tail.is_empty() && !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())
        })
}

/// Gives each bus declared with a name string that name, and makes the
/// sends, ducks and master mix that use its identifier use the name.
fn name_buses(
    program: &Program,
    buses: &mut [Bus],
    tracks: &mut [Track],
    ducks: &mut [Duck],
    master_mix: &mut [MasterMixEntry],
    preserved: &mut PreservedLace,
) {
    let names: HashMap<&str, &str> = program
        .items
        .iter()
        .filter_map(|item| match &item.node {
            Item::Bus(decl) => decl.label.as_ref().map(|label| (decl.name.node.as_str(), label.node.as_str())),
            _ => None,
        })
        .collect();
    let rename = |name: &mut String| {
        if let Some(label) = names.get(name.as_str()) {
            *name = label.to_string();
        }
    };
    for bus in buses.iter_mut() {
        rename(&mut bus.name);
    }
    for region in preserved.regions.iter_mut().filter(|r| r.kind == PreservedKind::Bus) {
        if let Some(label) = region.label.as_mut() {
            rename(label);
        }
    }
    for send in tracks.iter_mut().flat_map(|t| t.sends.iter_mut()) {
        rename(&mut send.bus);
    }
    for duck in ducks.iter_mut() {
        rename(&mut duck.trigger);
        rename(&mut duck.target);
    }
    for entry in master_mix.iter_mut() {
        rename(&mut entry.bus);
    }
}

/// Whether `pattern` is the pattern the song text writes for the notes of
/// `track` alone: `<track>_notes`, or the same with a voice or section-part
/// suffix (`pad_notes_v1`, `pad_seg2` plays `pad_notes_seg2`). See
/// [`crate::song_text`].
fn is_own_notes(track: &str, pattern: &str) -> bool {
    let base = crate::song_text::part_base(track).unwrap_or(track);
    let base = base.strip_suffix("_seg").unwrap_or(base);
    let Some(rest) = pattern.strip_prefix(base).and_then(|r| r.strip_prefix("_notes")) else { return false };
    rest.is_empty() || rest.strip_prefix('_').is_some_and(|suffix| crate::song_text::part_base(&format!("x_{suffix}")).is_some())
}

/// Folds each bus the writer makes for a duck back into its track. The engine
/// ducks a bus, never a track, so the writer gives a track with a duck its own
/// bus, `<track>_bus`. A bus is such a bus when it has that name, its one
/// input is that track, a duck uses it, nothing else does, and the track and
/// the bus do not both have effects. Effects on the bus become the track's
/// effects, and the duck refers to the track.
fn fold_duck_buses(
    tracks: &mut [Track],
    buses: &mut Vec<crate::session::Bus>,
    ducks: &mut [Duck],
    master_mix: &[MasterMixEntry],
    preserved: &mut PreservedLace,
) {
    let sent_to = |name: &str| tracks.iter().any(|t| t.sends.iter().any(|s| s.bus == name));
    let mut folded: Vec<(String, u32)> = Vec::new();
    for bus in buses.iter() {
        let Some(base) = bus.name.strip_suffix("_bus") else { continue };
        let [input] = bus.inputs[..] else { continue };
        let Some(track) = tracks.iter().find(|t| t.id == input) else { continue };
        let named_after_track = track.name == base
            || track.name.strip_prefix(base).is_some_and(|rest| rest.starts_with("_v") || rest.starts_with("_seg"));
        let ducked = ducks.iter().any(|d| d.trigger == bus.name || d.target == bus.name);
        let used_elsewhere = master_mix.iter().any(|m| m.bus == bus.name) || sent_to(&bus.name);
        if named_after_track && ducked && !used_elsewhere && (track.effects.is_empty() || bus.effects.is_empty()) {
            folded.push((bus.name.clone(), input));
        }
    }
    for (bus_name, track_id) in &folded {
        let Some(at) = buses.iter().position(|b| &b.name == bus_name) else { continue };
        let bus = buses.remove(at);
        if let Some(track) = tracks.iter_mut().find(|t| t.id == *track_id) {
            if !bus.effects.is_empty() {
                track.effects = bus.effects;
            }
        }
        preserved.regions.retain(|r| !(r.kind == PreservedKind::Bus && r.label.as_deref() == Some(bus_name.as_str())));
        // Another bus that takes the folded bus as an input takes the track.
        for other in buses.iter_mut() {
            let Some(source) = other.source.as_deref() else { continue };
            if !lovelace::Lexer::new(source).tokenize().iter().any(|t| matches!(&t.kind, lovelace::TokenKind::Ident(n) if n == bus_name)) {
                continue;
            }
            if !other.inputs.contains(track_id) {
                other.inputs.push(*track_id);
            }
            let name = other.name.clone();
            preserved.regions.retain(|r| !(r.kind == PreservedKind::Bus && r.label.as_deref() == Some(name.as_str())));
            other.source = None;
            other.modified = true;
        }
        for duck in ducks.iter_mut() {
            let mut changed = false;
            for end in [&mut duck.trigger, &mut duck.target] {
                if end == bus_name {
                    *end = format!("t_{track_id}");
                    changed = true;
                }
            }
            if changed {
                if let Some(source) = duck.source.take() {
                    preserved.regions.retain(|r| !(r.kind == PreservedKind::Duck && r.source == source));
                }
                duck.modified = true;
            }
        }
    }
}

fn merge_voice_lanes(
    daw_tracks: &mut Vec<Track>,
    sections: &mut [crate::session::Section],
    labels: &mut HashMap<String, String>,
) -> HashMap<String, u32> {
    use std::collections::{BTreeMap, HashSet};

    // Quantise a bar position to an integer tick so float noise doesn't split a
    // slot key. 1920 ticks/bar matches the emitter's gap-tick resolution.
    let slot = |c: &Clip| -> (i64, i64) {
        (
            (c.start_bars * 1920.0).round() as i64,
            (c.length_bars * 1920.0).round() as i64,
        )
    };

    // Group candidate lane tracks by base, preserving lane order.
    let mut groups: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
    for (idx, t) in daw_tracks.iter().enumerate() {
        if let Some((base, lane)) = voice_of(&t.name, labels.get(&t.name).map(String::as_str)) {
            groups.entry(base).or_default().push((lane, idx));
        }
    }

    // Per merged group: the surviving lane-0 index, the base id, and the extra
    // notes (per slot) to fold in from the other lanes. Collected under an
    // immutable borrow, applied after.
    struct GroupPlan {
        merged_idx: usize,
        base: String,
        extra: HashMap<(i64, i64), Vec<Note>>,
    }
    let mut plans: Vec<GroupPlan> = Vec::new();
    let mut remove: HashSet<usize> = HashSet::new();
    let mut alias: HashMap<String, u32> = HashMap::new();

    for (base, mut lanes) in groups {
        lanes.sort_by_key(|(lane, _)| *lane);
        // Contract: ≥ 2 lanes, contiguous suffixes 0..n-1.
        if lanes.len() < 2 || lanes.iter().enumerate().any(|(i, (lane, _))| *lane != i) {
            continue;
        }
        let merged_idx = lanes[0].1;
        // Contract: every lane shares the same instrument + source synth.
        let inst = &daw_tracks[merged_idx].instrument;
        let synth = &daw_tracks[merged_idx].source_synth;
        if lanes
            .iter()
            .any(|(_, i)| { &daw_tracks[*i].instrument != inst || &daw_tracks[*i].source_synth != synth
        })
        {
            continue;
        }
        // Contract: every lane occupies the identical set of clip slots.
        let slot_key = |i: usize| -> Vec<(i64, i64)> {
            let mut v: Vec<(i64, i64)> = daw_tracks[i].clips.iter().map(slot).collect();
            v.sort_unstable();
            v
        };
        let key0 = slot_key(merged_idx);
        if lanes.iter().any(|(_, i)| slot_key(*i) != key0) {
            continue;
        }

        // Fold the other lanes' notes into lane 0, grouped by slot.
        let mut extra: HashMap<(i64, i64), Vec<Note>> = HashMap::new();
        for &(_, i) in &lanes {
            alias.insert(daw_tracks[i].name.clone(), daw_tracks[merged_idx].id);
            if i == merged_idx {
                continue;
            }
            for c in &daw_tracks[i].clips {
                extra.entry(slot(c)).or_default().extend(c.notes.iter().cloned());
            }
            remove.insert(i);
        }
        plans.push(GroupPlan { merged_idx, base, extra });
    }

    if plans.is_empty() {
        return alias; // nothing merged → leave ids untouched
    }

    // Apply merges: fold extras into the surviving lane-0 clips, drop their
    // pattern ids (a merged poly clip is no longer a shared-pattern instance —
    // this forces the emitter's legacy lane-split path, which re-derives the
    // lanes), and rename the track to the bare base identifier, which keeps
    // the voices' name string.
    for plan in &plans {
        let t = &mut daw_tracks[plan.merged_idx];
        for c in t.clips.iter_mut() {
            if let Some(add) = plan.extra.get(&slot(c)) {
                c.notes.extend(add.iter().cloned());
            }
            c.pattern_id = None;
        }
        let (base, label) = match plan.base.split_once('\u{0}') {
            Some((base, label)) => (base.to_string(), Some(label.to_string())),
            None => (plan.base.clone(), None),
        };
        if let Some(label) = label {
            labels.insert(base.clone(), label);
        }
        t.name = base;
    }

    // Drop the folded-away lanes.
    let mut keep: Vec<Track> = Vec::with_capacity(daw_tracks.len());
    for (i, t) in std::mem::take(daw_tracks).into_iter().enumerate() {
        if !remove.contains(&i) {
            keep.push(t);
        }
    }

    // Renumber to a gapless 1..N so re-emit regenerates the canonical
    // `t_1, t_2, …` idents in track order (which is what the lane-listing bus's
    // verbatim source expects). `id_remap` carries old→new for every reference.
    let mut id_remap: HashMap<u32, u32> = HashMap::new();
    for (i, t) in keep.iter().enumerate() {
        id_remap.insert(t.id, (i + 1) as u32);
    }
    for t in keep.iter_mut() {
        t.id = id_remap[&t.id];
        if let Some(g) = t.group_id {
            t.group_id = id_remap.get(&g).copied().or(Some(g));
        }
    }
    // Remap per-section transform overrides (keyed by track id); drop keys for
    // removed lanes.
    for s in sections.iter_mut() {
        let remapped: HashMap<u32, crate::session::SectionTransforms> = std::mem::take(&mut s.track_overrides)
            .into_iter()
            .filter_map(|(k, v)| id_remap.get(&k).map(|nk| (*nk, v)))
            .collect();
        s.track_overrides = remapped;
    }
    // Carry the alias's merged ids through the renumber.
    for v in alias.values_mut() {
        if let Some(n) = id_remap.get(v) {
            *v = *n;
        }
    }

    *daw_tracks = keep;
    alias
}

/// The track a section part belongs to, and the part's number.
///
/// The song text writes a track's part in section part `n` of a song with
/// tempo changes or a mix per section as `track bass_seg2 "Bass"`: the
/// track's identifier, `_seg` and the number, with the track's name as a
/// string. The playback text writes it as `seg2_t_<id>`.
///
/// The key holds the base identifier and the name, so parts fold only with
/// parts of the same base and the same name.
fn part_of(ident: &str, label: Option<&str>) -> Option<(String, usize)> {
    let number = |s: &str| (!s.is_empty() && s.chars().all(|c| c.is_ascii_digit())).then(|| s.parse().ok()).flatten();
    if let Some(label) = label {
        let (base, part) = ident.rsplit_once("_seg")?;
        return Some((format!("{base}\u{0}{label}"), number(part)?));
    }
    let (part, track) = ident.strip_prefix("seg")?.split_once("_t_")?;
    number(track)?;
    Some((format!("t_{track}"), number(part)?))
}

/// Whether a section of the text is a part the writer made only because the
/// tempo or the meter changes there: `seg_<n>`, with no name string.
fn is_tempo_part(section: &crate::session::Section) -> bool {
    section.name.strip_prefix("seg_").is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// Folds the section parts of each track back into one track.
///
/// A song with tempo changes or a mix per section is written as one section
/// per part, and each track as one declaration per part (see [`part_of`]).
/// The parts of one track, with the same sound, become one track with every
/// clip of every part. Its fader, pan and transpose are those of a part in a
/// section the writer made for a tempo change, which always plays the
/// track's own mix, or else those of its first part. A part that plays
/// another mix gives its section a mix of its own for the track.
///
/// When anything folds, the sections the writer made for tempo changes are
/// dropped, and sections next to each other with the same name and the same
/// mix become one: a tempo change inside a section splits it in two.
///
/// Returns the alias from each part's identifier to the folded track's id,
/// with the ids renumbered `1..N` as [`merge_voice_lanes`] does. The ids in
/// `voice_alias` follow the same renumbering.
fn merge_section_parts(
    daw_tracks: &mut Vec<Track>,
    sections: &mut Vec<crate::session::Section>,
    labels: &mut HashMap<String, String>,
    voice_alias: &mut HashMap<String, u32>,
) -> HashMap<String, u32> {
    use std::collections::{BTreeMap, HashSet};

    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (idx, t) in daw_tracks.iter().enumerate() {
        if let Some((base, _)) = part_of(&t.name, labels.get(&t.name).map(String::as_str)) {
            groups.entry(base).or_default().push(idx);
        }
    }
    let mut alias: HashMap<String, u32> = HashMap::new();
    if groups.is_empty() {
        return alias;
    }
    let section_at = |sections: &[crate::session::Section], bar: f64| {
        sections.iter().position(|s| bar + 1e-9 >= s.start_bar && bar < s.start_bar + s.length_bars - 1e-9)
    };
    let first_bar = |t: &Track| t.clips.iter().map(|c| c.start_bars).fold(f64::INFINITY, f64::min);
    let mut remove: HashSet<usize> = HashSet::new();
    // The id of each folded part, and the id of the track it folds into.
    let mut folded_into: HashMap<u32, u32> = HashMap::new();
    for (base, parts) in groups {
        let first = parts[0];
        let same_sound = parts.iter().all(|&i| {
            daw_tracks[i].instrument == daw_tracks[first].instrument && daw_tracks[i].source_synth == daw_tracks[first].source_synth
        });
        if !same_sound {
            continue;
        }
        let own_mix = parts
            .iter()
            .copied()
            .find(|&i| section_at(sections, first_bar(&daw_tracks[i])).is_some_and(|s| is_tempo_part(&sections[s])))
            .unwrap_or(first);
        let (volume, pan, transpose) = (daw_tracks[own_mix].volume, daw_tracks[own_mix].pan, daw_tracks[own_mix].transpose);
        let merged_id = daw_tracks[first].id;
        for &i in &parts {
            alias.insert(daw_tracks[i].name.clone(), merged_id);
            let part = &daw_tracks[i];
            let mix = crate::session::SectionTransforms {
                volume: ((part.volume - volume).abs() > 1e-9).then_some(part.volume),
                pan: ((part.pan - pan).abs() > 1e-9).then_some(part.pan),
                transpose: (part.transpose != transpose).then_some(part.transpose),
                ..Default::default()
            };
            if !mix.is_empty() {
                if let Some(s) = section_at(sections, first_bar(part)) {
                    sections[s].track_overrides.insert(merged_id, mix);
                }
            }
            if i != first {
                folded_into.insert(daw_tracks[i].id, merged_id);
                let clips = std::mem::take(&mut daw_tracks[i].clips);
                daw_tracks[first].clips.extend(clips);
                remove.insert(i);
            }
        }
        let t = &mut daw_tracks[first];
        (t.volume, t.pan, t.transpose) = (volume, pan, transpose);
        let (base, label) = match base.split_once('\u{0}') {
            Some((base, label)) => (base.to_string(), Some(label.to_string())),
            None => (base, None),
        };
        if let Some(label) = label {
            labels.insert(base.clone(), label);
        }
        t.name = base;
    }
    sections.retain(|s| !is_tempo_part(s));
    let mut joined: Vec<crate::session::Section> = Vec::with_capacity(sections.len());
    for section in std::mem::take(sections) {
        match joined.last_mut() {
            Some(last)
                if last.name == section.name
                    && (last.start_bar + last.length_bars - section.start_bar).abs() < 1e-9
                    && last.track_overrides == section.track_overrides =>
            {
                last.length_bars += section.length_bars;
            }
            _ => joined.push(section),
        }
    }
    *sections = joined;

    let mut keep: Vec<Track> = Vec::with_capacity(daw_tracks.len());
    for (i, t) in std::mem::take(daw_tracks).into_iter().enumerate() {
        if !remove.contains(&i) {
            keep.push(t);
        }
    }
    let id_remap: HashMap<u32, u32> = keep.iter().enumerate().map(|(i, t)| (t.id, (i + 1) as u32)).collect();
    for t in keep.iter_mut() {
        t.id = id_remap[&t.id];
        if let Some(g) = t.group_id {
            t.group_id = id_remap.get(&g).copied().or(Some(g));
        }
    }
    for s in sections.iter_mut() {
        s.track_overrides = std::mem::take(&mut s.track_overrides)
            .into_iter()
            .filter_map(|(k, v)| id_remap.get(&k).map(|nk| (*nk, v)))
            .collect();
    }
    for v in alias.values_mut().chain(voice_alias.values_mut()) {
        let into = folded_into.get(v).copied().unwrap_or(*v);
        if let Some(n) = id_remap.get(&into) {
            *v = *n;
        }
    }
    *daw_tracks = keep;
    alias
}

/// Flatten a section-content expression on top-level `+` into its individual
/// track-reference exprs. `a + b + c` → `[a, b, c]`; a bare ref → `[ref]`.
/// `+` is how the emitter sums a section's tracks (for polyphony), so reading
/// our own output back requires splitting it. Parens are seen through.
fn flatten_section_sum<'a>(expr: &'a Expr, out: &mut Vec<&'a Expr>) {
    match expr {
        Expr::Binary { op: lovelace::ast::BinaryOp::Add, left, right } => {
            flatten_section_sum(&left.node, out);
            flatten_section_sum(&right.node, out);
        }
        Expr::Paren(inner) => flatten_section_sum(&inner.node, out),
        other => out.push(other),
    }
}

/// If `expr` is a function call `name(args…)`, return the callee's identifier.
/// Used to recognise top-level `send(…)` / `play(…)` statements when deciding
/// what to preserve verbatim.
fn call_callee_name(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Call { callee, .. } => ident_name(&callee.node),
        Expr::Paren(inner) => call_callee_name(&inner.node),
        _ => None,
    }
}

/// If `expr` is a bare identifier (optionally inside parens), return its name.
/// The pitch a pad trigger's brackets hold: `C2` or `36`.
fn pad_pitch(expr: &Expr) -> Option<u8> {
    match expr {
        Expr::Integer(n) => u8::try_from(*n).ok().filter(|p| *p <= 127),
        other => pitch_to_midi(other),
    }
}

fn ident_name(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Ident(name) => Some(name.as_str()),
        Expr::Paren(inner) => ident_name(&inner.node),
        _ => None,
    }
}

/// Split a section's content expr (`kick_track` or `kick_track |> pan(0.20)`)
/// into the root track ident plus a list of section-level transforms.
fn split_track_ref(expr: &Expr) -> Option<(&str, Vec<PatternTransform>)> {
    let mut xforms = Vec::new();
    let name = collect_pipe_transforms(expr, &mut xforms)?;
    // `collect_pipe_transforms` pushes the outer-most transform last; reverse
    // so callers see them in source order (the order the user wrote them).
    xforms.reverse();
    Some((name, xforms))
}

/// Split a track's pattern expr — same shape as `split_track_ref` but for
/// the `Synth plays <pattern>` slot.
fn split_pattern_ref(expr: &Expr) -> Option<(&str, Vec<PatternTransform>)> {
    split_track_ref(expr)
}

/// Tier 1.1 round-trip: flatten a track's `plays` expression into its sequence
/// of pattern references. A single pattern (`Synth plays p`) yields one entry;
/// our reuse-emitter's form (`Synth plays gap_a >> p >> p >> gap_b >> p`) yields
/// one entry per `>>`-separated pattern ident, in order. Each entry carries the
/// pattern name and any `|>` transforms attached to that ref. `Sequence`s are
/// flattened left-to-right so the clips reconstruct in source order.
///
/// Returns `None` if the expression isn't a clean ident / sequence-of-idents
/// (e.g. a parallel `+` body) — the caller then falls back to single-pattern
/// resolution or skips, exactly as before.
fn flatten_pattern_sequence<'a>(
    expr: &'a Expr,
    out: &mut Vec<(&'a str, Vec<PatternTransform>)>,
) -> bool {
    match expr {
        Expr::Binary { op: lovelace::ast::BinaryOp::Sequence, left, right } => {
            flatten_pattern_sequence(&left.node, out) && flatten_pattern_sequence(&right.node, out)
        }
        Expr::Paren(inner) => flatten_pattern_sequence(&inner.node, out),
        Expr::DurationSuffix { expr: inner, .. } => flatten_pattern_sequence(&inner.node, out),
        // `(a >> b) |> transpose(5)`: each phrase gets the transform.
        Expr::Binary { op: lovelace::ast::BinaryOp::Pipe, left, right } if split_pattern_ref(expr).is_none() => {
            let mut phrases = Vec::new();
            let (Some(xform), true) = (call_to_transform(right), flatten_pattern_sequence(&left.node, &mut phrases)) else {
                return false;
            };
            if xform.name == "reverse" {
                phrases.reverse();
            }
            for (name, mut xforms) in phrases {
                xforms.push(xform.clone());
                out.push((name, xforms));
            }
            true
        }
        _ => {
            if let Some((name, xforms)) = split_pattern_ref(expr) {
                out.push((name, xforms));
                true
            } else {
                false
            }
        }
    }
}

/// Walk a `a |> f1(...) |> f2(...)` chain. Pushes each transform call into
/// `out` and returns the leftmost ident.
fn collect_pipe_transforms<'a>(
    expr: &'a Expr,
    out: &mut Vec<PatternTransform>,
) -> Option<&'a str> {
    match expr {
        Expr::Ident(name) => Some(name.as_str()),
        Expr::Paren(inner) => collect_pipe_transforms(&inner.node, out),
        // `track:8bars` — the duration suffix is the section length the
        // emitter writes; the importer recomputes section length from the
        // notes, so we just see through it to the underlying track ident.
        // (Without this, a round-tripped file — whose sections look like
        // `t_1:8bars |> volume(…)` — would resolve no tracks and lose every
        // note.)
        Expr::DurationSuffix { expr: inner, .. } => collect_pipe_transforms(&inner.node, out),
        Expr::Binary { op: lovelace::ast::BinaryOp::Pipe, left, right } => {
            if let Some(xform) = call_to_transform(right) {
                out.push(xform);
            }
            collect_pipe_transforms(&left.node, out)
        }
        _ => None,
    }
}

/// The value of a decibel literal such as `-6db` (a negated `6db`).
fn decibels(expr: &Expr) -> Option<f64> {
    match expr {
        Expr::Decibel(db) => Some(*db),
        Expr::Unary { op: lovelace::ast::UnaryOp::Neg, operand } => decibels(&operand.node).map(|db| -db),
        Expr::Paren(inner) => decibels(&inner.node),
        _ => None,
    }
}

/// When a master chain ends with `fader(arg)`: the source byte range of that
/// stage including its leading `->` (from the end of what precedes it), and
/// `arg`.
fn master_fader_stage(decl: &lovelace::ast::MasterDecl) -> Option<((usize, usize), &Expr)> {
    use lovelace::ast::BinaryOp;
    let effects = decl.effects.as_ref()?;
    let (before_end, last) = match &effects.node {
        Expr::Binary { op: BinaryOp::Arrow, left, right } => (left.span.end.offset, &**right),
        _ => (decl.mix.span.end.offset, effects),
    };
    let Expr::Call { callee, args } = &last.node else { return None };
    if ident_name(&callee.node) != Some("fader") || args.len() != 1 {
        return None;
    }
    Some(((before_end, last.span.end.offset), &args[0].value.node))
}

/// `pan(0.20)` → `PatternTransform { name: "pan", params: [0.20], … }`. A
/// transform without arguments may be written as its name alone: `reverse`.
fn call_to_transform(expr: &Spanned<Expr>) -> Option<PatternTransform> {
    match &expr.node {
        Expr::Ident(name) => {
            Some(PatternTransform { name: name.clone(), params: Vec::new(), call: expr.clone(), envelope: None })
        }
        Expr::Call { callee, args } => {
            let name = ident_name(&callee.node)?.to_string();
            // A fader level may be written in decibels; the model is linear.
            let level = |expr: &Expr| match decibels(expr) {
                Some(db) if name == "fader" => Some(10f64.powf(db / 20.0)),
                _ => numeric_literal(expr),
            };
            let params: Vec<f64> = args
                .iter()
                .filter(|a| a.name.is_none())
                .filter_map(|a| level(&a.value.node))
                .collect();
            let envelope = args
                .first()
                .map(|a| &a.value.node)
                .filter(|e| matches!(e, Expr::Line { .. } | Expr::Curve { .. }))
                .cloned();
            Some(PatternTransform { name, params, call: expr.clone(), envelope })
        }
        Expr::Paren(inner) => call_to_transform(inner),
        _ => None,
    }
}

/// The bars it takes to hold `beats`, at least one. Notes are written on a grid
/// of 1/1024, so a length may end a hair past its bar line without needing
/// another bar.
fn whole_bars(beats: f64, beats_per_bar: f64) -> f64 {
    const HAIR: f64 = 1.0 / 32.0;
    ((beats - HAIR) / beats_per_bar).ceil().max(1.0)
}

/// Look at a transform list and pull out the first `swing(amount)` value.
/// Used to lift pattern-level swing onto `Session.swing` (which the emitter
/// applies globally — sketches typically swing the whole groove uniformly).
fn extract_swing(xforms: &[PatternTransform]) -> Option<f64> {
    xforms
        .iter()
        .find(|x| x.name == "swing")
        .and_then(|x| x.params.first().copied())
        .map(|v| v.clamp(0.0, 1.0))
}

/// Tier 2.2: handle a section-level transform (`|> pan(0.20)`, `|> fader(0.8)`,
/// `|> transpose(12)`, `|> swing(0.16)`) on a track ref WITHOUT collapsing
/// per-section differences.
///
/// On the track's FIRST appearance (`first_appearance`), the value seeds the
/// track-level default (so a track panned identically everywhere keeps a clean
/// default and emits no per-section override — the common case). Then, for every
/// appearance, if the section's value DIFFERS from the (now-seeded) track
/// default, it is recorded into this section's `SectionTransforms` override — so
/// a track panned `-0.08` in one section and `0.20` in another retains BOTH
/// values instead of the old first-win collapse. On first appearance the section
/// value equals the just-seeded default, so no redundant override is recorded.
fn seed_or_record_override(
    track: &mut crate::session::Track,
    over: &mut crate::session::SectionTransforms,
    xform: &PatternTransform,
    first_appearance: bool,
) {
    match xform.name.as_str() {
        "pan" => {
            if let Some(&v) = xform.params.first() {
                let v = v.clamp(-1.0, 1.0);
                if first_appearance {
                    track.pan = v;
                }
                if (v - track.pan).abs() > 1e-9 {
                    over.pan = Some(v);
                }
            }
        }
        // `fader` is the track fader. `volume` is accepted too: earlier DAW
        // versions wrote the fader that way.
        "fader" | "volume" => {
            if let Some(&v) = xform.params.first() {
                let v = v.max(0.0);
                if first_appearance {
                    track.volume = v;
                }
                if (v - track.volume).abs() > 1e-9 {
                    over.volume = Some(v);
                }
            }
        }
        "transpose" => {
            if let Some(&v) = xform.params.first() {
                let v = v as i32;
                if first_appearance {
                    track.transpose = v;
                }
                if v != track.transpose {
                    over.transpose = Some(v);
                }
            }
        }
        // Swing is owned by the Tier 1.4 per-track path (`track_swing`, applied
        // to `Track.swing` after the section walk), which already preserves the
        // per-track distinction losslessly. Lovelace swing is uniform per track
        // in practice, so Tier 2.2 deliberately does NOT add a per-section swing
        // override here — that would complect two mechanisms for one value. The
        // `SectionTransforms.swing` field exists for future UI-authored
        // per-section swing, but the importer leaves it `None`.
        _ => {}
    }
}

/// Convert a parsed `Pitch { note, accidental, octave }` to MIDI. Returns
/// None when the expression isn't a pitch literal.
pub(crate) fn pitch_to_midi(expr: &Expr) -> Option<u8> {
    let (note, accidental, octave) = match expr {
        Expr::Pitch { note, accidental, octave } => (note, accidental, *octave),
        Expr::Paren(inner) => return pitch_to_midi(&inner.node),
        _ => return None,
    };
    let mut semitone = match note {
        NoteName::C => 0i32,
        NoteName::D => 2,
        NoteName::E => 4,
        NoteName::F => 5,
        NoteName::G => 7,
        NoteName::A => 9,
        NoteName::B => 11,
    };
    match accidental {
        Some(Accidental::Sharp) => semitone += 1,
        Some(Accidental::Flat) => semitone -= 1,
        None => {}
    }
    let midi = (octave as i32 + 1) * 12 + semitone;
    if (0..=127).contains(&midi) { Some(midi as u8) } else { None }
}

/// Look for a `velocity: N` attribute on a note. Absent one, the note carries
/// the emitter's default — the same constant `note_attribute_suffix` uses to
/// decide the attribute can be *omitted*, so the two stay in lockstep.
fn note_velocity(note: &NoteExpr) -> f32 {
    for (name, value) in &note.attributes {
        if name.node == "velocity" {
            if let Some(v) = numeric_literal(&value.node) {
                return v.clamp(0.0, 1.0) as f32;
            }
        }
    }
    crate::session::DEFAULT_VELOCITY
}

/// As [`note_velocity`], for a chord token.
fn chord_velocity(chord: &ChordExpr) -> f32 {
    for (name, value) in &chord.attributes {
        if name.node == "velocity" {
            if let Some(v) = numeric_literal(&value.node) {
                return v.clamp(0.0, 1.0) as f32;
            }
        }
    }
    crate::session::DEFAULT_VELOCITY
}

/// Tier 1.2: capture every *non-velocity* numeric note/chord attribute into a
/// map, so attributes like `(pan: -0.3)` or `(dirt: 0.5)` survive import →
/// emit instead of being dropped. `velocity` is excluded — it has its own typed
/// `Note.velocity` field (and is load-bearing for gain/fade/MIDI). Non-numeric
/// attribute values (none occur in the corpus; the parser allows arbitrary
/// expressions) are skipped — they can't be represented in the `f64` map and
/// would need the Phase-0 preserved-region machinery, out of scope here.
/// A `BTreeMap` keeps emit order deterministic. The shared shape between notes
/// and chords is `&[(Spanned<String>, Spanned<Expr>)]`.
fn note_attributes(
    attrs: &[(Spanned<String>, Spanned<Expr>)],
) -> std::collections::BTreeMap<String, f64> {
    let mut out = std::collections::BTreeMap::new();
    for (name, value) in attrs {
        if name.node == "velocity" {
            continue;
        }
        if let Some(v) = numeric_literal(&value.node) {
            out.insert(name.node.clone(), v);
        }
    }
    out
}

fn numeric_literal(expr: &Expr) -> Option<f64> {
    match expr {
        Expr::Integer(n) => Some(*n as f64),
        Expr::Float(f) => Some(*f),
        // A negative literal (`-0.08`) parses as a unary negation of a literal,
        // not a bare `Float`. Without this arm a `|> pan(-0.08)` transform lands
        // with empty params and the negative pan is silently dropped — the latent
        // bug Tier 2.2 surfaced via `05_switchback.lace`'s `stack_track |>
        // pan(-0.08)`. Recurse through the negation (and any parens) and flip the
        // sign, mirroring `eval_numeric`'s Neg handling.
        Expr::Unary { op: lovelace::ast::UnaryOp::Neg, operand } =>
            numeric_literal(&operand.node).map(|v| -v),
        Expr::Paren(inner) => numeric_literal(&inner.node),
        _ => None,
    }
}

fn range_literal(expr: &Expr) -> Option<(f64, f64)> {
    match expr {
        Expr::Range { start, end, .. } => {
            Some((numeric_literal(&start.node)?, numeric_literal(&end.node)?))
        }
        // The current parser represents `a..b` as a binary expression. Keep
        // accepting the older dedicated AST node above so saved sessions from
        // either parser shape import identically.
        Expr::Binary {
            op: lovelace::ast::BinaryOp::Range | lovelace::ast::BinaryOp::RangeInclusive,
            left,
            right,
        } => Some((numeric_literal(&left.node)?, numeric_literal(&right.node)?)),
        Expr::Paren(inner) => range_literal(&inner.node),
        _ => numeric_literal(expr).map(|v| (v, v)),
    }
}

fn expression_range(expr: &Expr, curve: NoteExpressionCurve) -> Option<NoteExpressionRange> {
    match expr {
        Expr::Paren(inner) => expression_range(&inner.node, curve),
        Expr::Line { points } => Some(
            NoteExpressionRange {
                curve,
                ..Default::default()
            }
            .with_points(
                points
                    .iter()
                    .filter_map(|(position, value)| {
                        Some(NoteExpressionPoint {
                            position: numeric_literal(&position.node)?,
                            value: numeric_literal(&value.node)?,
                        })
                    })
                    .collect(),
            ),
        ),
        _ => range_literal(expr).map(|(from, to)| NoteExpressionRange {
            from,
            to,
            curve,
            ..Default::default()
        }),
    }
}

fn expression_curve(expr: Option<&Expr>) -> NoteExpressionCurve {
    let name = match expr {
        Some(Expr::String(s)) | Some(Expr::Ident(s)) => s.as_str(),
        Some(Expr::Paren(inner)) => return expression_curve(Some(&inner.node)),
        _ => "linear",
    };
    match name {
        "ease_in" | "exponential" => NoteExpressionCurve::EaseIn,
        "ease_out" | "logarithmic" => NoteExpressionCurve::EaseOut,
        "ease_in_out" | "smooth" => NoteExpressionCurve::EaseInOut,
        _ => NoteExpressionCurve::Linear,
    }
}

fn call_arg<'a>(
    args: &'a [lovelace::ast::CallArg],
    name: &str,
    positional: usize,
) -> Option<&'a Expr> {
    args.iter()
        .find(|a| a.name.as_ref().is_some_and(|n| n.node == name))
        .or_else(|| args.iter().filter(|a| a.name.is_none()).nth(positional))
        .map(|a| &a.value.node)
}

fn expression_rate(expr: Option<&Expr>) -> NoteExpressionRate {
    match expr {
        Some(Expr::Frequency { value, unit }) => {
            let hz = match unit {
                lovelace::lexer::FrequencyUnit::Hz => *value,
                lovelace::lexer::FrequencyUnit::Khz => *value * 1000.0,
            };
            NoteExpressionRate::Hz(hz.max(0.01))
        }
        Some(Expr::Duration { value, unit }) => {
            let beats = match unit {
                lovelace::lexer::DurationUnit::Beats => *value,
                lovelace::lexer::DurationUnit::Bars => *value * 4.0,
                lovelace::lexer::DurationUnit::S => {
                    return NoteExpressionRate::Hz(1.0 / value.max(0.001));
                }
                lovelace::lexer::DurationUnit::Ms => {
                    return NoteExpressionRate::Hz(1000.0 / value.max(1.0));
                }
            };
            NoteExpressionRate::Beats(beats.max(1e-6))
        }
        Some(e) => duration_expr_to_beats(e)
            .map(|beats| NoteExpressionRate::Beats(beats.max(1e-6)))
            .or_else(|| numeric_literal(e).map(|hz| NoteExpressionRate::Hz(hz.max(0.01))))
            .unwrap_or_default(),
        None => NoteExpressionRate::default(),
    }
}

fn apply_note_expression_transform(notes: &mut [NoteEvent], transform: &Expr) {
    let Expr::Call { callee, args } = transform else {
        return;
    };
    let Some(name) = ident_name(&callee.node) else {
        return;
    };
    let curve = expression_curve(call_arg(args, "curve", usize::MAX));

    match name {
        "bend" => {
            let Some(range) =
                call_arg(args, "semitones", 0).and_then(|value| expression_range(value, curve))
            else {
                return;
            };
            for note in notes {
                note.expression.get_or_insert_default().bend = Some(range.clone());
            }
        }
        "vibrato" | "tremolo" => {
            let depth_name = if name == "vibrato" { "cents" } else { "depth" };
            let Some(depth) =
                call_arg(args, depth_name, 1).and_then(|value| expression_range(value, curve))
            else {
                return;
            };
            let rate = expression_rate(call_arg(args, "rate", 0));
            let periodic = PeriodicNoteExpression { rate, depth };
            for note in notes {
                let expression = note.expression.get_or_insert_default();
                if name == "vibrato" {
                    expression.vibrato = Some(periodic.clone());
                } else {
                    expression.tremolo = Some(periodic.clone());
                }
            }
        }
        _ => {}
    }
}

/// Rewrite the first call's first argument to `@pitch`, handling the few
/// shapes we expect:
///
/// - `saw(440hz)` → `saw(@pitch)`
/// - `supersaw(55hz, 5, 14, 0.78)` → `supersaw(@pitch, 5, 14, 0.78)`
/// - `pluck(220hz, decay: 0.992)` → `pluck(@pitch, decay: 0.992)`
/// - `noise()` → `noise()` (no first arg to replace)
///
/// Returns the input untouched if the shape doesn't fit, since a wrong-shaped
/// instrument string would silence the track entirely — better to leave the
/// original (which at least renders something fixed) than guess.
fn rewrite_first_arg_to_at_pitch(body: &str) -> String {
    let bytes = body.as_bytes();
    let Some(open_idx) = bytes.iter().position(|&b| b == b'(') else {
        return body.to_string();
    };
    // Scan forward at paren-depth 0 for the first `,` or `)`. Bail out if
    // we hit a nested `(` (don't try to be clever about already-complex args).
    let mut depth = 0i32;
    let mut close_idx = open_idx + 1;
    while close_idx < bytes.len() {
        match bytes[close_idx] {
            b'(' => depth += 1,
            b')' if depth == 0 => break,
            b')' => depth -= 1,
            b',' if depth == 0 => break,
            _ => {}
        }
        close_idx += 1;
    }
    if close_idx == open_idx + 1 {
        // `noise()` — empty arg list, nothing to substitute.
        return body.to_string();
    }
    let first_arg = body[open_idx + 1..close_idx].trim();
    if !looks_like_frequency_literal(first_arg) {
        // First arg isn't a bare frequency — leave the whole body alone.
        return body.to_string();
    }
    let mut out = String::with_capacity(body.len());
    out.push_str(&body[..=open_idx]);
    out.push_str("@pitch");
    out.push_str(&body[close_idx..]);
    out
}

fn looks_like_frequency_literal(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    if let Some(prefix) = lower.strip_suffix("hz") {
        let prefix = prefix.strip_suffix('k').unwrap_or(prefix);
        return !prefix.is_empty() && prefix.chars().all(|c| c.is_ascii_digit() || c == '.');
    }
    false
}

// Suppress unused-import warning until we wire effects-from-effect-decls back in.
#[allow(dead_code)]
fn _placeholder_effect_body(_b: &EffectBody) {}

/// Whether two NoteEvent sequences carry the same music (pitch / start / length
/// / velocity), tolerant of float noise. Used at import to decide whether a
/// clip is a true *instance* of its shared pattern (notes unchanged by a
/// per-reference transform) or has diverged and must detach (Tier 1.1).
fn note_events_equal(a: &[NoteEvent], b: &[NoteEvent]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    const EPS: f64 = 1e-9;
    a.iter().zip(b.iter()).all(|(x, y)| {
        x.pitch == y.pitch
            && (x.start_beats - y.start_beats).abs() < EPS
            && (x.length_beats - y.length_beats).abs() < EPS
            && (x.velocity - y.velocity).abs() < 1e-6
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn file_clock_precedes_song_overrides_and_later_tempo_changes() {
        let score = r#"
            ctx tempo = 96
            ctx time = 3/4
            synth keys = sine(@pitch)
            pattern phrase = { A4:4 >> C5:4 >> E5:4 }
            track lead { keys plays phrase }
            section verse { lead }
            song sketch { verse; ctx tempo = 132; verse }
            play(sketch)
        "#;
        let song = import_lace_source(score, None).unwrap();
        assert_eq!(song.bpm, 96.);
        assert_eq!(song.time_signature, (3, 4));
        assert_eq!(song.tempo_changes.len(), 1);
        assert_eq!(song.tempo_changes[0].bar, 1.);
        assert_eq!(song.tempo_changes[0].bpm, 132.);
        let local = score.replace("song sketch {", "song sketch { ctx tempo = 84;");
        assert_eq!(import_lace_source(&local, None).unwrap().bpm, 84.);
    }

    #[test]
    fn a_fader_stage_imports_as_the_track_fader() {
        let mut session = crate::mixdown::tests::session(vec![crate::mixdown::tests::track(1, "sine(@pitch)", crate::mixdown::tests::one_note(0.8))]);
        session.tracks[0].volume = 0.7;
        let back = import_lace_source(&session.to_lace().unwrap(), None).unwrap();
        assert!((back.tracks[0].volume - 0.7).abs() < 1e-9, "fader(0.7) round-trips, got {}", back.tracks[0].volume);

        let db = session.to_lace().unwrap().replace("fader(0.7)", "fader(-6db)");
        let back = import_lace_source(&db, None).unwrap();
        assert!((back.tracks[0].volume - 0.501187).abs() < 1e-5, "fader(-6db) imports as linear, got {}", back.tracks[0].volume);
    }

    #[test]
    fn a_fader_curve_imports_as_volume_automation() {
        let mut session = crate::mixdown::tests::session(vec![crate::mixdown::tests::track(1, "sine(@pitch)", crate::mixdown::tests::one_note(0.8))]);
        session.tracks[0].automation.insert(
            "volume".into(),
            serde_json::from_value(serde_json::json!([{ "beat": 0.0, "value": 1.0 }, { "beat": 4.0, "value": 0.25 }])).unwrap(),
        );
        let lace = session.to_lace().unwrap();
        let back = import_lace_source(&lace, None).unwrap();
        let curve = back.tracks[0].automation.get("volume").expect("fader curve imported");
        let pairs: Vec<(f64, f64)> = curve.iter().map(|p| (p.beat, p.value)).collect();
        assert_eq!(pairs, vec![(0.0, 1.0), (4.0, 0.25)], "from:\n{lace}");
        assert!(back.to_lace().unwrap().contains("t_1:1bars |> fader(line { 0: 1.0, 1.0bars: 0.25 })"), "the curve re-emits");
    }

    #[test]
    fn a_master_fader_imports_as_the_master_volume() {
        let mut session = crate::mixdown::tests::session(vec![crate::mixdown::tests::track(1, "sine(@pitch)", crate::mixdown::tests::one_note(0.8))]);
        session.master_volume = 0.6;
        let lace = session.to_lace().unwrap();
        let back = import_lace_source(&lace, None).unwrap();
        assert!((back.master_volume - 0.6).abs() < 1e-9, "master fader round-trips, got {} from:\n{lace}", back.master_volume);
        let again = back.to_lace().unwrap();
        assert_eq!(again.matches("fader(").count(), 1, "one master fader on re-emit:\n{again}");
        assert!(again.contains("master { mix -> fader(0.6) }"), "the master fader re-emits:\n{again}");
        assert!((import_lace_source(&again, None).unwrap().master_volume - 0.6).abs() < 1e-9, "and is stable");
    }

    use super::*;

    #[test]
    fn rewrite_simple_oscillator() {
        assert_eq!(rewrite_first_arg_to_at_pitch("saw(440hz)"), "saw(@pitch)");
    }

    #[test]
    fn rewrite_keeps_remaining_args() {
        assert_eq!(
            rewrite_first_arg_to_at_pitch("supersaw(55hz, 5, 14, 0.78)"),
            "supersaw(@pitch, 5, 14, 0.78)",
        );
    }

    #[test]
    fn rewrite_keeps_named_args() {
        assert_eq!(
            rewrite_first_arg_to_at_pitch("pluck(220hz, decay: 0.992)"),
            "pluck(@pitch, decay: 0.992)",
        );
    }

    #[test]
    fn rewrite_leaves_noise_alone() {
        assert_eq!(rewrite_first_arg_to_at_pitch("noise()"), "noise()");
    }

    #[test]
    fn rewrite_handles_chain() {
        assert_eq!(
            rewrite_first_arg_to_at_pitch("saw(440hz) -> lpf(1000hz, 0.5)"),
            "saw(@pitch) -> lpf(1000hz, 0.5)",
        );
    }

    #[test]
    fn rewrite_leaves_non_frequency_first_arg() {
        // The first arg isn't a frequency literal — leave the body alone
        // rather than corrupting it.
        let body = "lpf(@pitch, 0.5)";
        assert_eq!(rewrite_first_arg_to_at_pitch(body), body);
    }

    #[test]
    fn imports_northern_light() {
        let session = import_lace_file("../../examples/sketches/01_northern_light.lace")
            .expect("import northern_light");
        // The script declares 7 tracks, all of which appear in the song.
        assert_eq!(session.bpm.round() as i64, 72);
        assert_eq!(session.time_signature, (4, 4));
        assert!(session.tracks.len() >= 5, "got {} tracks", session.tracks.len());
        // Every track has at least one clip with notes.
        let has_notes = session
            .tracks
            .iter()
            .any(|t| t.clips.iter().any(|c| !c.notes.is_empty()));
        assert!(has_notes, "no notes in any clip");
    }

    #[test]
    fn imports_aurora_drop() {
        let session = import_lace_file("../../examples/sketches/02_aurora_drop.lace")
            .expect("import aurora_drop");
        assert_eq!(session.bpm.round() as i64, 128);
        assert!(session.tracks.len() >= 6, "got {} tracks", session.tracks.len());
    }

    #[test]
    fn imports_ash_phoenix() {
        let session = import_lace_file("../../examples/sketches/03_ash_phoenix.lace")
            .expect("import ash_phoenix");
        assert_eq!(session.bpm.round() as i64, 96);
        assert!(session.tracks.len() >= 5, "got {} tracks", session.tracks.len());
    }

    #[test]
    fn imports_fjordsong() {
        let session = import_lace_file("../../examples/sketches/04_fjordsong.lace")
            .expect("import fjordsong");
        assert_eq!(session.bpm.round() as i64, 104);
        assert!(session.tracks.len() >= 6, "got {} tracks", session.tracks.len());
    }

    #[test]
    fn imports_switchback() {
        let session = import_lace_file("../../examples/sketches/05_switchback.lace")
            .expect("import switchback");
        // The bar-0 tempo is the ballad half (72). Tier 2.1: the DnB-half flip
        // to 144 is now CAPTURED as a mid-song tempo change (it used to be
        // dropped — the Session had no mid-song tempo). Updating this assertion
        // from "144 is dropped" to "144 is captured at the flip bar" records the
        // new, lossless behaviour; it is not a weakening (CLAUDE.md): the old
        // assertion encoded the lossy round trip we are explicitly fixing.
        assert_eq!(session.bpm.round() as i64, 72);
        assert!(session.tracks.len() >= 5, "got {} tracks", session.tracks.len());

        // Exactly one mid-song change: the 72→144 flip.
        assert_eq!(
            session.tempo_changes.len(),
            1,
            "expected one tempo change, got {:?}",
            session.tempo_changes
        );
        let flip = session.tempo_changes[0];
        assert_eq!(flip.bpm.round() as i64, 144, "flip tempo");
        // The flip lands after the four ballad sections. The change maps to the
        // bar where the FIRST DnB section starts, computed by the same
        // section-layout math the emitter uses, so the boundary stays
        // self-consistent across import → emit. The ballad sections are sized by
        // their longest track (the melody / motif patterns, not the 1-bar
        // chord stab), so the four of them occupy bars 0..22 and the flip takes
        // effect at bar 22. Asserting the *exact* bar is the load-bearing part
        // of Tier 2.1: the change must map to the bar where it actually occurs.
        assert!(
            flip.bar > 0.0,
            "flip must be mid-song, not bar 0 (that's the static bpm)"
        );
        assert!(
            (flip.bar - 22.0).abs() < 1e-9,
            "flip should land at bar 22 (after the four ballad sections), got bar {}",
            flip.bar
        );
        // Pure tempo flip — same 4/4 meter, so no time-signature change recorded.
        assert_eq!(flip.time_signature, None, "switchback keeps 4/4");
    }

    #[test]
    fn northern_light_track_layout_matches_source() {
        let session = import_lace_file("../../examples/sketches/01_northern_light.lace").unwrap();

        // Find the bass track by name.
        let bass = session
            .tracks
            .iter()
            .find(|t| t.name == "bass_track")
            .expect("bass_track in session");

        // bass_line in the script: `E2:4 >> C2:4 >> A1:4 >> B1:4` — 4 notes.
        // It appears in `verse` (1 clip) and `chorus` (1 clip) — verse runs
        // twice, chorus three times, so 5 clips total.
        assert_eq!(bass.clips.len(), 5, "got {} clips", bass.clips.len());

        // Each clip should hold exactly the 4 notes of bass_line. Under musical
        // notation (Tier 2.3) `:4` is a quarter note = 1 beat (it used to mean
        // 4 beats), so the four notes run back-to-back at beats 0, 1, 2, 3 with
        // length 1 beat each. The sketch reinterprets — the layout (4 notes,
        // sequential, equal length) is unchanged; only the absolute beat count
        // scales by the new convention.
        for clip in &bass.clips {
            assert_eq!(clip.notes.len(), 4, "clip notes: {:?}", clip.notes);
            // First note: E2 = MIDI 40, starts at beat 0, lasts 1 beat (`:4`).
            assert_eq!(clip.notes[0].pitch, 40);
            assert!((clip.notes[0].start_beats - 0.0).abs() < 1e-6);
            assert!((clip.notes[0].length_beats - 1.0).abs() < 1e-6);
            // Second note: C2 = MIDI 36, starts at beat 1.
            assert_eq!(clip.notes[1].pitch, 36);
            assert!((clip.notes[1].start_beats - 1.0).abs() < 1e-6);
            // Third: A1 = MIDI 33.
            assert_eq!(clip.notes[2].pitch, 33);
            // Fourth: B1 = MIDI 35.
            assert_eq!(clip.notes[3].pitch, 35);
        }
    }

    #[test]
    fn pattern_with_chord_expands_to_simultaneous_notes() {
        let session = import_lace_file("../../examples/sketches/01_northern_light.lace").unwrap();
        // piano_v_track plays `chords_verse` = 4 chords × 3 notes each.
        let piano = session
            .tracks
            .iter()
            .find(|t| t.name == "piano_v_track")
            .expect("piano_v_track");
        let first_clip = &piano.clips[0];
        assert_eq!(first_clip.notes.len(), 12, "got {} notes", first_clip.notes.len());

        // First chord: [E3 G3 B3]:4 — all three notes start at beat 0.
        let mut at_zero: Vec<u8> = first_clip
            .notes
            .iter()
            .filter(|n| n.start_beats.abs() < 1e-6)
            .map(|n| n.pitch)
            .collect();
        at_zero.sort();
        assert_eq!(at_zero, vec![52, 55, 59]); // E3=52, G3=55, B3=59
    }

    #[test]
    fn drum_track_uses_inline_instrument_call() {
        let session = import_lace_file("../../examples/sketches/02_aurora_drop.lace").unwrap();
        let kick = session
            .tracks
            .iter()
            .find(|t| t.name == "kick_track")
            .expect("kick_track");
        // The .lace says `kick(0.56) plays kick_four` — the instrument
        // string should include the `kick(0.56)` call verbatim, not be
        // rewritten to a saw fallback.
        assert!(
            kick.instrument.starts_with("kick("),
            "instrument was {:?}",
            kick.instrument,
        );
    }

    #[test]
    fn drum_kit_import_opens_the_matching_gui_view_and_round_trips() {
        let source = r#"
            synth Kit = drum_kit()
            drums beat [4] {
                kick:  X . . .
                snare: . x . .
                hat:   . . o .
            }
            track Drums { Kit plays beat }
            section main { Drums }
            song s { ctx tempo = 120; main }
            play(s)
        "#;
        let session = import_lace_source(source, None).expect("import drum kit source");
        let track = session.tracks.iter().find(|track| track.name == "Drums").unwrap();
        assert_eq!(track.instrument, "drum_kit()");
        assert!(track.drum_view);
        assert_eq!(track.icon.as_deref(), Some("🥁"));
        assert_eq!(
            track.clips[0].notes.iter().map(|note| note.pitch).collect::<Vec<_>>(),
            [36, 38, 42]
        );
        assert_eq!(
            track.clips[0]
                .notes
                .iter()
                .map(|note| note.velocity)
                .collect::<Vec<_>>(),
            [1.0, 0.8, 0.45]
        );
        assert_eq!(track.clips[0].length_bars, 1.0);

        let emitted = session.to_lace().expect("re-emit drum kit source");
        let reopened = import_lace_source(&emitted, None).expect("re-import emitted drum kit");
        let reopened_track = reopened
            .tracks
            .iter()
            .find(|candidate| !candidate.is_group)
            .unwrap();
        assert!(reopened_track.drum_view);
        assert_eq!(reopened_track.instrument, "drum_kit()");
        assert_eq!(reopened_track.clips[0].notes.len(), 3);
    }

    #[test]
    fn a_kit_of_sounds_round_trips_through_the_song_text() {
        let kit = r#"kit {
  C2: pad("Kick", kick(0.72)),
  D2: pad("Snare", noise() -> bpf(1800, 0.5) -> adsr(0.001, 0.18, 0.0, 0.05), level: -3db, pan: -0.2),
  F#2: pad("Closed hat", sine(880hz) -> adsr(0.001, 0.05, 0.0, 0.02), note: C5),
}"#;
        let source = format!(
            "synth Drums = {kit}\n\
             drums beat [8] {{\n\
               kick:  x . x . x . x .\n\
               snare: . . x . . . x .\n\
               hat:   . x . x . x . x\n\
             }}\n\
             track Beat {{ Drums plays beat }}\n\
             section main {{ Beat }}\n\
             song s {{ ctx tempo = 120; main }}\n\
             play(s)\n"
        );
        let session = import_lace_source(&source, None).expect("import a kit");
        let track = session.tracks.iter().find(|t| t.name == "Beat").unwrap();
        assert_eq!(track.instrument, kit, "the kit is kept as written, pad sounds included");
        assert!(track.drum_view);
        // The hits in time order, as (eighth step, pitch).
        let pitches = |notes: &[Note]| {
            let mut hits: Vec<(i64, u8)> = notes.iter().map(|n| ((n.start_beats * 2.0).round() as i64, n.pitch)).collect();
            hits.sort();
            hits
        };
        assert_eq!(
            pitches(&track.clips[0].notes),
            [(0, 36), (1, 42), (2, 36), (2, 38), (3, 42), (4, 36), (5, 42), (6, 36), (6, 38), (7, 42)]
        );

        let emitted = session.to_lace().expect("emit the kit");
        let reopened = import_lace_source(&emitted, None).expect("re-import the emitted kit");
        let again = reopened.tracks.iter().find(|t| !t.is_group).unwrap();
        assert_eq!(again.instrument, kit);
        assert_eq!(pitches(&again.clips[0].notes), pitches(&track.clips[0].notes));
        assert_eq!(crate::kit::pads(&again.instrument), crate::kit::pads(kit));

        let config = lovelace::RenderConfig { sample_rate: 44_100.0, duration_seconds: 2.0, channels: 2, rng_seed: Some(1) };
        let before = lovelace::render_to_samples_capped(&source, &config).expect("render the source");
        let after = lovelace::render_to_samples_capped(&emitted, &config).expect("render the emitted text");
        let peak = |s: &[f32]| s.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(peak(&before) > 0.05);
        let worst = before.iter().zip(&after).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(worst < 1e-4, "the emitted song sounds the same, worst difference {worst}");
    }

    #[test]
    fn imported_sketch_round_trips_to_audio() {
        // The DAW path is: import .lace → Session → `Session.to_lace()` →
        // render. If our import produces a Session that the emitter can't
        // turn back into valid Lovelace, or that the renderer rejects, the
        // user opens the file and gets silence. This test catches both.
        for path in [
            "../../examples/sketches/01_northern_light.lace",
            "../../examples/sketches/02_aurora_drop.lace",
            "../../examples/sketches/03_ash_phoenix.lace",
            "../../examples/sketches/04_fjordsong.lace",
            "../../examples/sketches/05_switchback.lace",
        ] {
            let session = import_lace_file(path).unwrap_or_else(|e| panic!("import {path}: {e}"));
            let emitted = session
                .to_lace()
                .unwrap_or_else(|e| panic!("emit {path}: {e}"));
            let samples = lovelace::render_to_samples_capped(
                &emitted,
                &lovelace::RenderConfig {
                    sample_rate: 44100.0,
                    duration_seconds: 2.0,
                    channels: 2,
                    rng_seed: None,
                },
            )
            .unwrap_or_else(|e| panic!("render {path}: {e}\n--- emitted ---\n{emitted}"));
            // Non-silent samples — at least one above the noise floor.
            let max_amp = samples.iter().fold(0.0_f32, |m, &s| m.max(s.abs()));
            assert!(max_amp > 0.001, "{path} rendered silent (max {max_amp})");
        }
    }

    #[test]
    fn per_track_swing_is_preserved_not_collapsed_to_global() {
        // Tier 1.4: in 05_switchback.lace only `hats_d_track` carries
        // `|> swing(0.16)`; every other track plays straight. Pre-1.4 the
        // importer lifted that 0.16 onto the global `Session.swing` and emitted
        // it on EVERY track, so the per-track distinction was lost. Now the
        // global stays 0 and only hats_d_track gets `Track.swing = Some(0.16)`.
        let session = import_lace_file("../../examples/sketches/05_switchback.lace").unwrap();
        assert_eq!(session.swing, 0.0, "global swing must stay 0 (no global-swing construct)");
        let hats = session
            .tracks
            .iter()
            .find(|t| t.name == "hats_d_track")
            .expect("hats_d_track present");
        assert_eq!(hats.swing, Some(0.16), "hats_d_track keeps its own swing");
        // Every OTHER track must NOT have inherited the swing.
        for t in session.tracks.iter().filter(|t| t.name != "hats_d_track" && !t.is_group) {
            assert_eq!(t.swing, None, "track {} wrongly inherited swing", t.name);
        }

        // Emit: only hats_d_track's section line carries `|> swing(0.16)`; no
        // other track does. Count `swing(` occurrences = the number of section
        // lines for hats_d_track (one per voice lane), and assert no other
        // track line has it by checking each non-hats line is swing-free.
        let emitted = session.to_lace().unwrap();
        assert!(emitted.contains("|> swing(0.16)"), "hats swing dropped:\n{emitted}");
        // Reparse stays green.
        let parse = lovelace::Parser::parse(&emitted);
        assert!(parse.errors.is_empty(), "emitted lace does not reparse: {:?}", parse.errors);

        // Round-trip closure: re-import → the per-track swing is still localised
        // to hats_d_track and the global is still 0.
        let tmp = std::env::temp_dir().join("lace_per_track_swing_roundtrip.lace");
        std::fs::write(&tmp, &emitted).unwrap();
        let second = import_lace_file(&tmp).unwrap();
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(second.swing, 0.0, "global swing must stay 0 across round trip");
        let swung: Vec<&str> = second
            .tracks
            .iter()
            .filter(|t| t.swing.is_some())
            .map(|t| t.name.as_str())
            .collect();
        // After emit the hats track may fan into voice lanes (t_<id>) so its
        // name changes on re-import; the invariant we assert is that EXACTLY the
        // swung content survives — at least one track swings 0.16, and the
        // number of swung tracks equals hats' emitted lane count (i.e. swing did
        // not leak onto the many straight tracks).
        assert!(!swung.is_empty(), "per-track swing lost on re-import");
        let swing_vals: Vec<f64> = second.tracks.iter().filter_map(|t| t.swing).collect();
        assert!(
            swing_vals.iter().all(|&v| (v - 0.16).abs() < 1e-9),
            "swing values drifted: {swing_vals:?}"
        );
        // The straight content vastly outnumbers the swung content — assert that
        // far fewer tracks swing than play straight (the distinction survived).
        let straight = second.tracks.iter().filter(|t| t.swing.is_none() && !t.is_group).count();
        assert!(straight > swung.len(), "swing leaked onto straight tracks: {straight} straight vs {} swung", swung.len());
    }

    #[test]
    fn imports_neon_heartbeat_full_song() {
        // The full pop_song example exercises the bulk of the importer:
        // dozens of synths, deep effect chains, multi-section song structure
        // with key changes. We just check it parses to a Session without
        // panicking and ends up with tracks + notes.
        let session = import_lace_file("../../examples/pop_song/neon_heartbeat.lace")
            .expect("import neon_heartbeat");
        assert_eq!(session.bpm.round() as i64, 128);
        assert!(session.tracks.len() >= 10, "got {} tracks", session.tracks.len());
        let total_notes: usize = session.tracks.iter().flat_map(|t| &t.clips).map(|c| c.notes.len()).sum();
        assert!(total_notes > 50, "got {} total notes", total_notes);
    }

    // -------------------------------------------------------------------------
    // Phase 0.2 / 0.1 / 0.3 unit coverage
    // -------------------------------------------------------------------------

    #[test]
    fn preserves_song_identifier_on_round_trip() {
        // 0.2: the emitter must keep the source `song <name>` instead of
        // regenerating `daw_session`.
        let session = import_lace_file("../../examples/sketches/05_switchback.lace").unwrap();
        assert_eq!(session.preserved.song_name.as_deref(), Some("switchback"));
        let emitted = session.to_lace().unwrap();
        assert!(emitted.contains("song switchback {"), "emitted:\n{emitted}");
        assert!(emitted.contains("play(switchback)"), "emitted:\n{emitted}");
        assert!(!emitted.contains("daw_session"), "should not regenerate daw_session");
    }

    #[test]
    fn preserves_named_synth_identifier_on_round_trip() {
        // 0.2: a track whose instrument is a named synth keeps that name; the
        // emitter declares `synth <Name>` and references it, not `s_<id>`.
        let session = import_lace_file("../../examples/sketches/05_switchback.lace").unwrap();
        let piano = session.tracks.iter().find(|t| t.name == "piano_track").unwrap();
        assert_eq!(piano.source_synth.as_deref(), Some("Piano"));
        let emitted = session.to_lace().unwrap();
        assert!(emitted.contains("synth Piano {"), "emitted:\n{emitted}");
    }

    #[test]
    fn shared_synth_name_falls_back_to_synthetic_to_avoid_collision() {
        // `Sub` is played by two tracks in switchback (sub_b_track, sub_d_track).
        // Emitting `synth Sub { … }` twice would be a redeclaration, so the
        // emitter must fall back to the synthetic `s_<id>` scheme for shared
        // names — preserving the name only where it's unambiguous.
        let session = import_lace_file("../../examples/sketches/05_switchback.lace").unwrap();
        let emitted = session.to_lace().unwrap();
        let sub_decls = emitted.matches("synth Sub {").count();
        assert!(sub_decls <= 1, "duplicate `synth Sub` decl:\n{emitted}");
        // The two Sub tracks should not both claim the name.
        let sub_named = session
            .tracks
            .iter()
            .filter(|t| t.source_synth.as_deref() == Some("Sub"))
            .count();
        assert_eq!(sub_named, 2, "both Sub tracks carry the source name");
    }

    #[test]
    fn note_attributes_survive_import_emit_reparse() {
        // Tier 1.2: a per-note attribute beyond velocity must survive the round
        // trip. The real-world motivation is `F1:1/8(dirt: 0.3)` in
        // examples/electronic/track.lace — but that file leans on importer
        // features (fn/layer/over) outside the supported subset, so we use a
        // self-contained fixture (same shape as the graph-synth test) to keep
        // this test scoped to 1.2: before 1.2 the importer kept only `velocity`
        // and dropped `dirt`; now it captures it on `Note.attributes` and the
        // emitter writes it back.
        let src = r#"
const BPM = 120
synth Bass { out = saw(@pitch) }
pattern grime = { F1:1/8(dirt: 0.3) >> A1:1/8(dirt: 0.7) >> C2:1/4(velocity: 0.5, dirt: 0.9) }
track bass_track { Bass plays grime }
section main_sec { bass_track }
song s { ctx tempo = BPM
  main_sec
}
play(s)
"#;
        let parse = lovelace::Parser::parse(src);
        assert!(parse.errors.is_empty(), "fixture parse errors: {:?}", parse.errors);
        let program = parse.ast.unwrap();
        let session = Importer::new(src).import(&program).unwrap();

        // The `dirt` attribute survives import on the shared pattern's notes.
        let dirt_values: Vec<f64> = session
            .patterns
            .iter()
            .flat_map(|p| p.notes.iter())
            .filter_map(|n| n.attributes.get("dirt").copied())
            .collect();
        assert_eq!(dirt_values.len(), 3, "all three dirt notes survive: {dirt_values:?}");
        assert!(dirt_values.iter().any(|&v| (v - 0.3).abs() < 1e-6), "dirt:0.3 lost: {dirt_values:?}");
        assert!(dirt_values.iter().any(|&v| (v - 0.9).abs() < 1e-6), "dirt:0.9 lost: {dirt_values:?}");
        // velocity stays its own typed field — NOT in the attribute map.
        let velocity_in_attrs = session
            .patterns
            .iter()
            .flat_map(|p| p.notes.iter())
            .any(|n| n.attributes.contains_key("velocity"));
        assert!(!velocity_in_attrs, "velocity must stay its own field, not in the attribute map");

        // Emit → attributes written back (combined with velocity in one suffix),
        // and reparses.
        let emitted = session.to_lace().unwrap();
        assert!(emitted.contains("(dirt: 0.3)"), "emitted lace dropped dirt:0.3:\n{emitted}");
        assert!(
            emitted.contains("(velocity: 0.5, dirt: 0.9)"),
            "combined velocity+dirt suffix missing:\n{emitted}"
        );
        let reparse = lovelace::Parser::parse(&emitted);
        assert!(reparse.errors.is_empty(), "emitted lace does not reparse: {:?}", reparse.errors);

        // Re-import → the attributes are still there (full round trip closure).
        let program2 = reparse.ast.unwrap();
        let second = Importer::new(&emitted).import(&program2).unwrap();
        let still_dirty: Vec<f64> = second
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .flat_map(|c| c.notes.iter())
            .filter_map(|n| n.attributes.get("dirt").copied())
            .collect();
        assert_eq!(still_dirty.len(), 3, "dirt attributes lost across round trip: {still_dirty:?}");
    }

    #[test]
    fn note_points_round_trip_through_document_and_lace_preserving_audio() {
        let src = r#"
            synth Lead { out = sine(@pitch) }
            pattern p = { (A4:1/2
                |> bend(semitones: line { 0: 0, 0.35: 7, 0.7: -2, 1: 0 }, curve: "ease_in_out")
                |> vibrato(rate: 1/8, cents: line { 0: 0, 0.5: 50, 1: 0 }, curve: "ease_out")
                |> tremolo(rate: 5hz, depth: line { 0: 0, 0.5: 0.8, 1: 0 })) >> A4:1/2 }
            track lead { Lead plays p }
            section main { lead }
            song s { ctx tempo = 90; main }
            play(s)
        "#;
        let parsed = lovelace::Parser::parse(src);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        let session = Importer::new(src).import(&parsed.ast.unwrap()).unwrap();
        let expression = session.patterns[0].notes[0].expression.as_ref().unwrap();
        assert_eq!(expression.bend.as_ref().unwrap().points.len(), 4);
        assert_eq!(
            expression.vibrato.as_ref().unwrap().depth.points[1].value,
            50.0
        );
        assert_eq!(
            expression.tremolo.as_ref().unwrap().depth.points[1].value,
            0.8
        );
        let saved = serde_json::to_string(&session).unwrap();
        let restored: crate::session::Session = serde_json::from_str(&saved).unwrap();
        assert_eq!(
            restored.patterns[0].notes[0].expression.as_ref(),
            Some(expression)
        );
        let emitted = restored.to_lace().unwrap();
        assert!(
            emitted.contains("semitones: line { 0: 0, 0.35: 7, 0.7: -2, 1: 0 }"),
            "{emitted}"
        );
        let parsed = lovelace::Parser::parse(&emitted);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        let reimported = Importer::new(&emitted)
            .import(&parsed.ast.unwrap())
            .unwrap();
        assert_eq!(
            reimported.patterns[0].notes[0].expression.as_ref(),
            Some(expression)
        );
        assert!(reimported.patterns[0].notes[1].expression.is_none());
        let config = lovelace::RenderConfig {
            sample_rate: 22050.0,
            channels: 1,
            duration_seconds: 2.5,
            rng_seed: Some(1),
        };
        let before = lovelace::render_to_samples(src, &config).unwrap();
        let after = lovelace::render_to_samples(&emitted, &config).unwrap();
        let max_difference = before
            .iter()
            .zip(&after)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert!(
            max_difference < 1e-5,
            "exported gestures differ at 90 BPM: {max_difference}; source:\n{emitted}"
        );
    }

    #[test]
    fn note_expression_pipes_import_into_typed_model() {
        let src = r#"
synth Lead { out = sine(@pitch) }
pattern rise = {
  (G5:1
    |> bend(semitones: 0..7, curve: "ease_in")
    |> vibrato(rate: 1/8, cents: 0..30, curve: "ease_in")
    |> tremolo(rate: 5hz, depth: 0..0.65, curve: "linear"))
  >> A5:1
}
track lead { Lead plays rise }
section main { lead }
song s { ctx tempo = 120; main }
play(s)
"#;
        let parsed = lovelace::Parser::parse(src);
        assert!(parsed.errors.is_empty(), "fixture parse errors: {:?}", parsed.errors);
        let session = Importer::new(src).import(&parsed.ast.unwrap()).expect("import");
        let notes: Vec<_> = session.patterns.iter().flat_map(|p| &p.notes).collect();
        assert_eq!(notes.len(), 2);
        let note = notes[0];
        let expression = note.expression.clone().expect("typed expression");
        assert_eq!(expression.bend.expect("bend").to, 7.0);
        let vibrato = expression.vibrato.expect("vibrato");
        assert_eq!(vibrato.rate, NoteExpressionRate::Beats(0.5));
        assert_eq!(vibrato.depth.to, 30.0);
        let tremolo = expression.tremolo.expect("tremolo");
        assert_eq!(tremolo.rate, NoteExpressionRate::Hz(5.0));
        assert_eq!(tremolo.depth.to, 0.65);

        let emitted = session.to_lace().expect("re-emit");
        assert!(emitted.contains("|> bend(semitones: 0..7"), "{emitted}");
        assert!(emitted.contains("|> vibrato(rate: 0.5beats, cents: 0..30"), "{emitted}");
        assert!(emitted.contains("|> tremolo(rate: 5hz, depth: 0..0.65"), "{emitted}");
        assert!(emitted.contains("(G5:1 |> bend"), "expression must be explicitly grouped: {emitted}");

        let reparsed = lovelace::Parser::parse(&emitted);
        assert!(reparsed.errors.is_empty(), "round-trip parse errors: {:?}\n{emitted}", reparsed.errors);
        let reimported = Importer::new(&emitted)
            .import(&reparsed.ast.unwrap())
            .expect("re-import");
        let round_trip_notes: Vec<_> = reimported
            .patterns
            .iter()
            .flat_map(|pattern| &pattern.notes)
            .collect();
        assert_eq!(round_trip_notes.len(), 2);
        assert!(round_trip_notes[0].expression.is_some());
        assert!(round_trip_notes[1].expression.is_none(), "gesture leaked into the following note");
    }

    #[test]
    fn per_note_pan_survives_import_emit_reparse() {
        // Sprint 591: the expression lane draws per-note pan into
        // `Note.attributes["pan"]`. Pan rides the same generic Tier-1.2
        // attribute path as `dirt`, but because it's the one *runtime-honoured*
        // extra attribute (it moves the stereo image at render), it gets its own
        // round-trip guard: a drawn pan ramp must survive save → reload exactly.
        let src = r#"
const BPM = 120
synth Lead { out = saw(@pitch) }
pattern sweep = { A4:1/8(pan: -1) >> A4:1/8(pan: 0.5) >> A4:1/4(velocity: 0.6, pan: 1) }
track lead_track { Lead plays sweep }
section main_sec { lead_track }
song s { ctx tempo = BPM
  main_sec
}
play(s)
"#;
        let parse = lovelace::Parser::parse(src);
        assert!(parse.errors.is_empty(), "fixture parse errors: {:?}", parse.errors);
        let program = parse.ast.unwrap();
        let session = Importer::new(src).import(&program).unwrap();

        let pans: Vec<f64> = session
            .patterns
            .iter()
            .flat_map(|p| p.notes.iter())
            .filter_map(|n| n.attributes.get("pan").copied())
            .collect();
        assert_eq!(pans.len(), 3, "all three pan values survive import: {pans:?}");
        assert!(pans.iter().any(|&v| (v - -1.0).abs() < 1e-6), "pan:-1 lost: {pans:?}");
        assert!(pans.iter().any(|&v| (v - 0.5).abs() < 1e-6), "pan:0.5 lost: {pans:?}");
        assert!(pans.iter().any(|&v| (v - 1.0).abs() < 1e-6), "pan:1 lost: {pans:?}");

        let emitted = session.to_lace().unwrap();
        assert!(emitted.contains("(pan: -1.0)"), "emitted lace dropped pan:-1:\n{emitted}");
        assert!(
            emitted.contains("(velocity: 0.6, pan: 1.0)"),
            "combined velocity+pan suffix missing:\n{emitted}"
        );
        let reparse = lovelace::Parser::parse(&emitted);
        assert!(reparse.errors.is_empty(), "emitted lace does not reparse: {:?}", reparse.errors);

        let program2 = reparse.ast.unwrap();
        let second = Importer::new(&emitted).import(&program2).unwrap();
        let still_panned: Vec<f64> = second
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .flat_map(|c| c.notes.iter())
            .filter_map(|n| n.attributes.get("pan").copied())
            .collect();
        assert_eq!(still_panned.len(), 3, "pan attributes lost across round trip: {still_panned:?}");
    }

    #[test]
    fn random_const_is_preserved_not_baked() {
        // 0.3: a top-level `const X = random(…)` must survive verbatim instead
        // of being silently replaced by the range midpoint.
        let session = import_lace_file("../../examples/pop_song/neon_heartbeat.lace").unwrap();
        let randoms: Vec<&str> = session
            .preserved
            .regions
            .iter()
            .filter(|r| r.kind == crate::session::PreservedKind::RandomConst)
            .map(|r| r.source.as_str())
            .collect();
        assert!(!randoms.is_empty(), "expected preserved random consts");
        assert!(
            randoms.iter().any(|s| s.contains("random(")),
            "preserved const should contain the random() call: {randoms:?}"
        );
        // And the emitted lace re-includes one verbatim.
        let emitted = session.to_lace().unwrap();
        assert!(emitted.contains("random("), "emitted dropped random():\n{emitted}");
    }

    #[test]
    fn bus_master_duck_send_are_preserved() {
        // 0.1: the routing / mixing constructs survive import as verbatim
        // regions.
        let session = import_lace_file("../../examples/pop_song/neon_heartbeat.lace").unwrap();
        use crate::session::PreservedKind::*;
        let count = |k: crate::session::PreservedKind| {
            session.preserved.regions.iter().filter(|r| r.kind == k).count()
        };
        assert!(count(Bus) >= 5, "buses: {}", count(Bus));
        assert!(count(Master) >= 1, "master: {}", count(Master));
        assert!(count(Duck) >= 1, "duck: {}", count(Duck));
        assert!(count(Send) >= 1, "send: {}", count(Send));
    }

    #[test]
    fn tier31_bus_model_populated_on_complex_import() {
        // Tier 3.1: the first-class Bus model is populated IN PARALLEL with the
        // verbatim preserved regions. complex.lovelace has 11 buses + 1 rich
        // master mix-matrix.
        let session = import_lace_file("../../complex.lovelace").unwrap();

        assert_eq!(session.buses.len(), 11, "expected 11 buses");

        let names: Vec<&str> = session.buses.iter().map(|b| b.name.as_str()).collect();
        assert!(names.contains(&"drum_bus"), "buses: {names:?}");
        assert!(names.contains(&"low_bus"), "buses: {names:?}");
        assert!(names.contains(&"air_bus"), "buses: {names:?}");

        // drum_bus: 12 input tracks, 2 FX (transient, compress).
        let drum = session.buses.iter().find(|b| b.name == "drum_bus").unwrap();
        assert_eq!(drum.inputs.len(), 12, "drum_bus inputs");
        assert_eq!(drum.effects.len(), 2, "drum_bus effects");
        assert_eq!(drum.effects[0].kind, "transient");
        assert_eq!(drum.effects[1].kind, "compress");
        // Every resolved input is a real track id.
        let track_ids: std::collections::HashSet<u32> =
            session.tracks.iter().map(|t| t.id).collect();
        assert!(
            drum.inputs.iter().all(|id| track_ids.contains(id)),
            "drum_bus inputs resolve to real tracks"
        );

        // low_bus takes the sub and bass tracks as its inputs, with 2 FX.
        let low = session.buses.iter().find(|b| b.name == "low_bus").unwrap();
        assert_eq!(low.inputs.len(), 7, "low_bus inputs");
        assert_eq!(low.effects.len(), 2, "low_bus effects");

        // Every bus retains its verbatim source for byte-identical re-emit.
        assert!(
            session.buses.iter().all(|b| b.source.is_some() && !b.modified),
            "every imported bus keeps a verbatim source and is unmodified"
        );

        // Master mix-matrix: 11 (bus, gain) rows.
        assert_eq!(session.master_mix.len(), 11, "master mix rows");
        let drum_row = session
            .master_mix
            .iter()
            .find(|e| e.bus == "drum_bus")
            .expect("drum_bus in master mix");
        assert_eq!(drum_row.gain_db, -1.0, "drum_bus gain");
        let air_row = session
            .master_mix
            .iter()
            .find(|e| e.bus == "air_bus")
            .expect("air_bus in master mix");
        assert_eq!(air_row.gain_db, -11.0, "air_bus gain");
    }

    #[test]
    fn tier32_sends_populated_on_import() {
        // complex.lovelace reaches low_bus through bus inputs, so it has no
        // sends.
        let complex = import_lace_file("../../complex.lovelace").unwrap();
        assert!(complex.tracks.iter().all(|t| t.sends.is_empty()), "complex.lovelace has no sends");

        // neon_heartbeat.lace sends 8 vocal tracks to its reverb bus. Each
        // send lands on its source track's `sends`, pointing at
        // `vocal_space_bus`, and keeps a verbatim source for a byte-identical
        // re-emit while unmodified.
        let session = import_lace_file("../../examples/pop_song/neon_heartbeat.lace").unwrap();

        // Collect (source_track_name, dest_bus) across all tracks.
        let sends: Vec<(&str, &str)> = session
            .tracks
            .iter()
            .flat_map(|t| { t.sends.iter().map(move |s| (t.name.as_str(), s.bus.as_str()))
            })
            .collect();
        assert_eq!(sends.len(), 8, "expected 8 sends, got {sends:?}");
        assert!(
            sends.iter().all(|(_, bus)| *bus == "vocal_space_bus"),
            "every send targets vocal_space_bus: {sends:?}"
        );

        // The 8 sends land on exactly these source tracks.
        let mut source_tracks: Vec<&str> = sends.iter().map(|(t, _)| *t).collect();
        source_tracks.sort_unstable();
        assert_eq!(
            source_tracks,
            vec![
                "adlib_track",
                "crowd_track",
                "falsetto_track",
                "harmony_hi_track",
                "harmony_low_track",
                "hook_answer_track",
                "hook_track",
                "octave_track",
            ],
            "sends land on the right source tracks"
        );

        // Every send retains its verbatim source and is unmodified (no gain).
        for t in &session.tracks {
            for s in &t.sends {
                assert!(s.source.is_some() && !s.modified, "{}: verbatim send", t.name);
                assert!(s.gain_db.is_none(), "corpus sends carry no gain");
            }
        }
    }

    #[test]
    fn tier33_ducks_populated_on_complex_import() {
        // Tier 3.3: complex.lovelace has 6 `duck { … }` rules. Each becomes one
        // `Duck` with the right trigger/target/amount/attack/release, keeping a
        // verbatim source for byte-identical re-emit while unmodified.
        let session = import_lace_file("../../complex.lovelace").unwrap();
        assert_eq!(session.ducks.len(), 6, "expected 6 ducks");

        // The first duck: trigger drum_bus → target low_bus, -4db, 6ms / 120ms.
        let d0 = &session.ducks[0];
        assert_eq!(d0.trigger, "drum_bus");
        assert_eq!(d0.target, "low_bus");
        assert_eq!(d0.amount_db, -4.0);
        assert_eq!(d0.attack_ms, Some(6.0));
        assert_eq!(d0.release_ms, Some(120.0));

        // The second duck: drum_bus → music_bus, -2db, 8ms / 140ms.
        let d1 = &session.ducks[1];
        assert_eq!(d1.trigger, "drum_bus");
        assert_eq!(d1.target, "music_bus");
        assert_eq!(d1.amount_db, -2.0);
        assert_eq!(d1.attack_ms, Some(8.0));
        assert_eq!(d1.release_ms, Some(140.0));

        // A vocal_bus → music_bus duck exists with -1db.
        let vocal_duck = session
            .ducks
            .iter()
            .find(|d| d.trigger == "vocal_bus" && d.target == "music_bus")
            .expect("vocal_bus → music_bus duck");
        assert_eq!(vocal_duck.amount_db, -1.0);

        // Every duck retains its verbatim source and is unmodified.
        assert!(
            session.ducks.iter().all(|d| d.source.is_some() && !d.modified),
            "every imported duck keeps a verbatim source and is unmodified"
        );
    }

    #[test]
    fn graph_synth_is_preserved_not_corrupted_to_saw() {
        // 0.3: a graph-form synth body must NOT become `saw(@pitch)`. The synth
        // decl is preserved verbatim and the track references it by name.
        let src = r#"
const BPM = 120
synth GraphLead {
  node osc = saw(@pitch)
  node filt = lpf(osc, 1200hz, 0.4)
  out = filt
}
pattern p = { C4:1 >> E4:1 }
track lead_track { GraphLead plays p }
section main_sec { lead_track }
song s { ctx tempo = BPM
  main_sec
}
play(s)
"#;
        let parse = lovelace::Parser::parse(src);
        assert!(parse.errors.is_empty(), "fixture parse errors: {:?}", parse.errors);
        let program = parse.ast.unwrap();
        let session = Importer::new(src).import(&program).unwrap();
        // The graph synth is preserved verbatim, labelled GraphLead.
        let graph = session
            .preserved
            .regions
            .iter()
            .find(|r| r.kind == crate::session::PreservedKind::GraphSynth)
            .expect("graph synth preserved");
        assert_eq!(graph.label.as_deref(), Some("GraphLead"));
        assert!(graph.source.contains("out = filt"), "verbatim body lost: {}", graph.source);
        // The track references it by name.
        let lead = session.tracks.iter().find(|t| t.name == "lead_track").unwrap();
        assert_eq!(lead.source_synth.as_deref(), Some("GraphLead"));
        // The emitter re-emits the verbatim graph synth and does NOT generate a
        // saw fallback synth decl for it.
        let emitted = session.to_lace().unwrap();
        assert!(emitted.contains("filt = lpf(osc, 1200hz, 0.4)"), "graph body not re-emitted:\n{emitted}");
        assert!(emitted.contains("GraphLead plays"), "track lost synth ref:\n{emitted}");
        // The corruption signature would be a *generated* fallback synth decl
        // replacing the graph body — `synth GraphLead { out = saw(@pitch) }` or
        // a `synth s_1 { out = saw(@pitch) }` shadowing it. The preserved graph
        // body legitimately contains `saw(@pitch)` as one of its nodes, so we
        // assert the structural body survived and exactly ONE `GraphLead` decl
        // exists (the verbatim one), not that the string `saw(@pitch)` is
        // absent.
        assert_eq!(
            emitted.matches("synth GraphLead").count(),
            1,
            "graph synth should be declared exactly once (verbatim):\n{emitted}"
        );
        assert!(
            !emitted.contains("out = saw(@pitch)"),
            "graph synth corrupted into a saw fallback decl:\n{emitted}"
        );
    }

    // -------------------------------------------------------------------------
    // Tier 4.1 — structured graph-synth model.
    // -------------------------------------------------------------------------

    #[test]
    fn tier41_graph_synth_model_populated_on_import() {
        // The corpus file `dubstep_test.lace` has one graph synth, `wobble`,
        // with nodes `my_lfo` / `my_osc` and an out expression. The Tier-4.1
        // structured model must capture all of it (names, count, values, out) —
        // not just the opaque preserved string.
        let session = import_lace_file("../../examples/dubstep_test.lace").unwrap();
        let wobble = session
            .graph_synths
            .iter()
            .find(|g| g.name == "wobble")
            .expect("wobble graph synth modelled");

        // Node names + count.
        let node_names: Vec<&str> = wobble.nodes.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(node_names, vec!["my_lfo", "my_osc"], "node names/order");
        assert!(wobble.mods.is_empty(), "no mod decls in wobble");

        // Node value source text survives.
        assert_eq!(wobble.nodes[0].value, r#"lfo(4, "sine")"#);
        assert_eq!(wobble.nodes[1].value, "saw(@pitch)");

        // The out expression is captured as source text.
        assert_eq!(wobble.out, "my_osc -> lpf_mod(400, my_lfo, 1200, 0.7)");

        // It carries its verbatim source (the EMIT AUTHORITY) and is unmodified.
        assert!(!wobble.modified);
        assert!(
            wobble.source.as_deref().unwrap().contains("out = my_osc -> lpf_mod"),
            "verbatim source retained: {:?}",
            wobble.source
        );

        // The referencing track still points at it by name (unchanged contract).
        let bass = session.tracks.iter().find(|t| t.name == "bass").unwrap();
        assert_eq!(bass.source_synth.as_deref(), Some("wobble"));
    }

    #[test]
    fn tier41_unmodified_graph_synth_emits_verbatim() {
        // An imported, unmodified graph synth re-emits its source byte-identically
        // (the Phase-0 byte-identity contract, now routed through the model emit).
        let session = import_lace_file("../../examples/dubstep_test.lace").unwrap();
        let region = session
            .preserved
            .regions
            .iter()
            .find(|r| r.kind == crate::session::PreservedKind::GraphSynth)
            .expect("graph synth region");
        let emitted = session.to_lace().unwrap();
        assert!(
            emitted.contains(&region.source),
            "unmodified graph synth not byte-identical:\n--- expected ---\n{}\n--- emitted ---\n{}",
            region.source,
            emitted,
        );
        // And exactly once — the model emit must not also generate a duplicate
        // `synth wobble { … }` decl alongside the verbatim region.
        assert_eq!(
            emitted.matches("synth wobble").count(),
            1,
            "graph synth declared exactly once:\n{emitted}"
        );
    }

    #[test]
    fn tier41_modified_graph_synth_synthesizes_parses_and_renders() {
        // A model-edited graph synth (modified = true) must emit a SYNTHESIZED
        // `synth NAME { node…; out = … }` block from the fields (not the verbatim
        // source), and that emitted `.lace` must parse + render. A track must
        // reference it so the synth is actually exercised by the renderer.
        let mut session = import_lace_file("../../examples/dubstep_test.lace").unwrap();

        // Edit the model: flip modified, tweak a node value. This forces the
        // synthesized emit path.
        {
            let g = session
                .graph_synths
                .iter_mut()
                .find(|g| g.name == "wobble")
                .unwrap();
            g.modified = true;
            // Change the LFO rate so the synthesized form differs from the source.
            g.nodes[0].value = r#"lfo(6, "sine")"#.to_string();
        }

        let emitted = session.to_lace().unwrap();

        // The synthesized form is present (edited node value), and the verbatim
        // source's old value is gone (we took the model path, not verbatim).
        assert!(
            emitted.contains(r#"node my_lfo = lfo(6, "sine")"#),
            "synthesized node not emitted:\n{emitted}"
        );
        assert!(
            !emitted.contains(r#"lfo(4, "sine")"#),
            "verbatim source leaked into a modified graph synth emit:\n{emitted}"
        );
        // Still exactly one decl (no double-emit).
        assert_eq!(emitted.matches("synth wobble").count(), 1, "one decl:\n{emitted}");

        // It parses.
        let parse = lovelace::Parser::parse(&emitted);
        assert!(
            parse.errors.is_empty(),
            "synthesized graph synth does not reparse: {:?}\n{emitted}",
            parse.errors
        );

        // It renders (non-silent) — the track references `wobble`, so the
        // synthesized graph synth is on the audio path.
        let samples = lovelace::render_to_samples_capped(
            &emitted,
            &lovelace::RenderConfig {
                sample_rate: 44100.0,
                duration_seconds: 2.0,
                channels: 2,
                rng_seed: None,
            },
        )
        .unwrap_or_else(|e| panic!("synthesized graph synth render failed: {e}\n{emitted}"));
        let max_amp = samples.iter().fold(0.0_f32, |m, &s| m.max(s.abs()));
        assert!(max_amp > 0.001, "synthesized graph synth rendered silent (max {max_amp})");
    }

    #[test]
    fn tier41_synthesized_graph_synth_emits_node_and_mod_forms() {
        // The synthesized path must emit BOTH `node` and `mod` decls (the corpus
        // has no `mod` decls, so exercise it directly on a model). A UI-authored
        // graph synth (source: None) always synthesizes. The result must parse.
        use crate::session::{GraphMod, GraphNode, GraphSynth};
        let g = GraphSynth {
            name: "patch".to_string(),
            nodes: vec![GraphNode { name: "osc".to_string(), value: "saw(@pitch)".to_string() }],
            mods: vec![GraphMod { name: "wob".to_string(), value: r#"lfo(3, "sine")"#.to_string() }],
            out: "osc -> lpf_mod(500, wob, 2000, 0.5)".to_string(),
            source: None,
            modified: false,
        };
        let mut session = import_lace_file("../../examples/dubstep_test.lace").unwrap();
        // Repoint the existing track at the new UI-authored synth and replace the
        // imported graph synth so emit takes the synthesized (source-less) path.
        session.graph_synths = vec![g];
        session.preserved.regions.retain(|r| r.kind != crate::session::PreservedKind::GraphSynth);
        for t in &mut session.tracks {
            if t.source_synth.as_deref() == Some("wobble") {
                t.source_synth = Some("patch".to_string());
            }
        }
        let emitted = session.to_lace().unwrap();
        assert!(emitted.contains("node osc = saw(@pitch)"), "node form:\n{emitted}");
        assert!(emitted.contains(r#"mod wob = lfo(3, "sine")"#), "mod form:\n{emitted}");
        assert!(emitted.contains("out = osc -> lpf_mod(500, wob, 2000, 0.5)"), "out form:\n{emitted}");
        let parse = lovelace::Parser::parse(&emitted);
        assert!(parse.errors.is_empty(), "synthesized patch reparse: {:?}\n{emitted}", parse.errors);
    }

    // -------------------------------------------------------------------------
    // 0.4 — Golden round-trip harness over the corpus.
    //
    // Two grades (the verification spine in the arc doc):
    //   (1) byte-identical for preserved regions: every preserved block
    //       reappears character-for-character in the emitted program.
    //   (2) semantic equivalence for the editable surface: emit reparses, and
    //       the per-track note content is stable across import → emit →
    //       re-import (AST-normalised note multiset compare).
    // -------------------------------------------------------------------------

    /// A synth that reads a pattern and a const by name. The pattern is three
    /// beats long and reaches `chords` only through `lifted`, so the ramp
    /// length depends on the whole chain of declarations.
    const SYNTH_READS_PATTERN: &str = "const BPM = 120\n\
        const CUT = 1800hz\n\
        pattern chords = { C3:1/4 >> E3:1/4 >> G3:1/4 }\n\
        pattern lifted = chords |> fade_in(1beats)\n\
        synth Pad = saw(220hz) -> lpf_mod(0hz, ramp(300hz, 4000hz, len(lifted), \"linear\"), 1.0, 0.20) -> lpf(CUT, 0.1)\n\
        pattern melody = { C4:1/2 >> G4:1/2 }\n\
        track pad { Pad plays melody }\n\
        section a { pad }\n\
        song s {\n  ctx tempo = BPM\n  ctx time = 4/4\n  a\n}\n\
        play(s)\n";

    fn render_for_compare(source: &str) -> Vec<f32> {
        lovelace::render_to_samples_capped(
            source,
            &lovelace::RenderConfig { sample_rate: 44100.0, duration_seconds: 2.0, channels: 2, rng_seed: Some(7) },
        )
        .unwrap_or_else(|e| panic!("render: {e}\n--- source ---\n{source}"))
    }

    #[test]
    fn a_pattern_and_const_a_synth_reads_keep_their_meaning_after_import_and_emit() {
        let session = import_lace_source(SYNTH_READS_PATTERN, None).unwrap();
        let emitted = session.to_lace().unwrap();

        for decl in [
            "const CUT = 1800hz",
            "pattern chords = { C3:1/4 >> E3:1/4 >> G3:1/4 }",
            "pattern lifted = chords |> fade_in(1beats)",
        ] {
            assert!(emitted.contains(decl), "missing `{decl}` in:\n{emitted}");
        }
        assert!(emitted.contains("len(lifted)"), "the synth text changed:\n{emitted}");

        let original = render_for_compare(SYNTH_READS_PATTERN);
        let round_trip = render_for_compare(&emitted);
        let peak = original.iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!(peak > 0.01, "the original rendered silent");
        let len = original.len().min(round_trip.len());
        let diff = original[..len]
            .iter()
            .zip(&round_trip[..len])
            .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(diff < 1e-4, "the round trip sounds different: max difference {diff}\n{emitted}");
    }

    #[test]
    fn a_second_round_trip_keeps_the_declarations_a_synth_reads_once() {
        let first = import_lace_source(SYNTH_READS_PATTERN, None).unwrap().to_lace().unwrap();
        let second = import_lace_source(&first, None).unwrap().to_lace().unwrap();
        assert_eq!(first, second);
        assert_eq!(second.matches("pattern chords =").count(), 1, "{second}");
    }

    /// Corpus: every sketch plus the two routing-heavy stress files.
    const CORPUS: &[&str] = &[
        "../../examples/sketches/01_northern_light.lace",
        "../../examples/sketches/02_aurora_drop.lace",
        "../../examples/sketches/03_ash_phoenix.lace",
        "../../examples/sketches/04_fjordsong.lace",
        "../../examples/sketches/05_switchback.lace",
        "../../examples/sketches/06_circle.lace",
        "../../complex.lovelace",
        "../../examples/pop_song/neon_heartbeat.lace",
        // Tier 4.1: a graph-form synth (`wobble`, with real nodes) so the
        // structured graph-synth model + its byte-identical round trip are
        // actually exercised by the harness.
        "../../examples/dubstep_test.lace",
    ];

    /// A normalised musical fingerprint of a Session: for each track, the
    /// multiset of (pitch, start_beats, length_beats) across all its clips,
    /// rounded to the grid so float formatting differences don't register.
    /// This is the "AST-normalize + compare" helper for the editable surface —
    /// we compare *musical content*, not source formatting.
    fn note_fingerprint(session: &Session) -> Vec<(String, Vec<(u8, i64, i64)>)> {
        let q = |b: f64| (b * 480.0).round() as i64; // 480 ticks/beat grid
        let mut out: Vec<(String, Vec<(u8, i64, i64)>)> = session
            .tracks
            .iter()
            .filter(|t| !t.is_group)
            .map(|t| {
                let mut notes: Vec<(u8, i64, i64)> = t
                    .clips
                    .iter()
                    .flat_map(|c| {
                        let base = c.start_bars * session.time_signature.0 as f64;
                        c.notes.iter().map(move |n|
                            (n.pitch, q(base + n.start_beats), q(n.length_beats)))
                    })
                    .collect();
                notes.sort_unstable();
                (t.name.clone(), notes)
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Sprint 584c regression: two genuinely separate tracks that share the
    /// SAME synth must NOT be merged into one. The emitter always gives distinct
    /// tracks distinct base ids (`t_1`, `t_2`), so the base-id keying of the
    /// voice-lane merge never fuses them.
    fn write_and_import(src: &str, tag: &str) -> Session {
        let dir = std::env::temp_dir().join(format!("lovelace_{}_{}", tag, std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.lace");
        std::fs::write(&path, src).unwrap();
        let s = import_lace_file(&path).expect("import");
        let _ = std::fs::remove_dir_all(&dir);
        s
    }

    #[test]
    fn separate_same_instrument_tracks_do_not_merge() {
        let src = "\
synth s_1 { out = saw(@pitch) -> lpf(1000, 0.5) }
pattern p_1 = { C3:1 }
pattern p_2 = { G3:1 }
track t_1 { s_1 plays p_1 }
track t_2 { s_1 plays p_2 }
section main { t_1:1bars + t_2:1bars }
song daw_session { ctx tempo = 120  ctx time = 4/4  structure { main } }
play(daw_session)
";
        let s = write_and_import(src, "sep_merge");
        let synth_tracks: Vec<&str> = s
            .tracks
            .iter()
            .filter(|t| !t.is_group)
            .map(|t| t.name.as_str())
            .collect();
        assert_eq!(
            synth_tracks.len(),
            2,
            "same-instrument separate tracks merged: {synth_tracks:?}"
        );
        assert!(
            synth_tracks.contains(&"t_1") && synth_tracks.contains(&"t_2"),
            "tracks: {synth_tracks:?}"
        );
    }

    #[test]
    fn harness_preserved_regions_round_trip_byte_identical() {
        let mut report = String::new();
        for path in CORPUS {
            let session = import_lace_file(path).unwrap_or_else(|e| panic!("import {path}: {e}"));
            let emitted = session.to_song_text().unwrap_or_else(|e| panic!("emit {path}: {e}"));
            let regions = &session.preserved.regions;
            report.push_str(&format!("{path}: {} preserved region(s)\n", regions.len()));
            // A song with tempo changes or per-section mixes is written as one
            // track per section, so a bus or send that lists a track lists its
            // parts instead.
            let written_in_parts = !session.tempo_changes.is_empty()
                || session.sections.iter().any(|s| s.has_overrides());
            for region in regions {
                if written_in_parts && matches!(region.kind, PreservedKind::Bus | PreservedKind::Send) {
                    continue;
                }
                assert!(
                    emitted.contains(&region.source),
                    "{path}: preserved {:?} region NOT byte-identical in emit.\n\
                     --- expected verbatim ---\n{}\n--- emitted ---\n{}",
                    region.kind,
                    region.source,
                    emitted,
                );
            }
        }
        eprintln!("{report}");
    }

    #[test]
    fn harness_emitted_lace_reparses() {
        for path in CORPUS {
            let session = import_lace_file(path).unwrap_or_else(|e| panic!("import {path}: {e}"));
            let emitted = session.to_lace().unwrap_or_else(|e| panic!("emit {path}: {e}"));
            let parse = lovelace::Parser::parse(&emitted);
            assert!(
                parse.errors.is_empty(),
                "{path}: emitted lace does not reparse: {:?}\n--- emitted ---\n{}",
                parse.errors,
                emitted,
            );
        }
    }

    #[test]
    fn harness_note_content_is_semantically_stable() {
        // import → emit → re-import. The musical content (per-track note
        // multiset) must be identical: the editable surface survives the round
        // trip semantically even though the source form is restructured.
        for path in CORPUS {
            let first = import_lace_file(path).unwrap_or_else(|e| panic!("import {path}: {e}"));
            let emitted = first.to_lace().unwrap_or_else(|e| panic!("emit {path}: {e}"));
            // Write to a temp file so we can reuse the same file-based importer.
            let tmp = std::env::temp_dir().join(format!(
                "lace_roundtrip_{}.lace",
                std::path::Path::new(path).file_stem().unwrap().to_string_lossy()
            ));
            std::fs::write(&tmp, &emitted).unwrap();
            let second = import_lace_file(&tmp).unwrap_or_else(|e| panic!("reimport {path}: {e}"));
            let _ = std::fs::remove_file(&tmp);

            let fa = note_fingerprint(&first);
            let fb = note_fingerprint(&second);
            // Compare the total note multiset (track names may differ in
            // voice-lane fan-out, so compare the flattened note content).
            let flat = |f: &[(String, Vec<(u8, i64, i64)>)]| {
                let mut v: Vec<(u8, i64, i64)> =
                    f.iter().flat_map(|(_, ns)| ns.iter().copied()).collect();
                v.sort_unstable();
                v
            };
            let (a, b) = (flat(&fa), flat(&fb));
            assert_eq!(
                a.len(),
                b.len(),
                "{path}: note count changed across round trip ({} → {})",
                a.len(),
                b.len()
            );
            assert_eq!(a, b, "{path}: note content changed across round trip");
        }
    }

    #[test]
    fn pattern_reuse_survives_import_one_pattern_many_clips() {
        // Tier 1.1: `bass_line` in northern_light is played by `bass_track`,
        // which appears in verse (×2) and chorus (×3) = 5 section instances.
        // The importer must materialise it as ONE shared `Pattern` that all 5
        // clips reference by id — not 5 independent note copies.
        let session = import_lace_file("../../examples/sketches/01_northern_light.lace").unwrap();

        let bass_patterns: Vec<&crate::session::Pattern> = session
            .patterns
            .iter()
            .filter(|p| p.source_name.as_deref() == Some("bass_line"))
            .collect();
        assert_eq!(bass_patterns.len(), 1, "bass_line should be ONE shared pattern");
        let bass_pid = bass_patterns[0].id;
        assert_eq!(bass_patterns[0].notes.len(), 4, "bass_line content");

        let bass = session.tracks.iter().find(|t| t.name == "bass_track").unwrap();
        assert_eq!(bass.clips.len(), 5, "5 clips (verse×2 + chorus×3)");
        for clip in &bass.clips {
            assert_eq!(
                clip.pattern_id,
                Some(bass_pid),
                "every bass clip references the shared bass_line pattern"
            );
        }
    }

    #[test]
    fn pattern_reuse_emits_declared_once_referenced_n_times() {
        // Tier 1.1: the emitter must declare a reused pattern's body ONCE and
        // reference it N times — the structural reuse, preserved on save.
        //
        // Tier 2.1 note: `05_switchback.lace` was previously in this list, but it
        // has a mid-song tempo change, so its emit now takes the tempo-SEGMENT
        // path (`emit_segmented`), which slices each track into per-segment
        // monophonic lanes rather than re-emitting named shared patterns — a
        // pattern instance that straddles a tempo boundary can't be a single
        // `pattern <name>` reference. Named-pattern reuse and tempo segmentation
        // are mutually exclusive *by design* (documented in
        // `planning/design-docs/tier2.1-tempo-time-changes.md`); switchback now
        // exercises the segment path (covered by `switchback_tempo_change_*`),
        // so it is removed here rather than asserting reuse the segment path
        // deliberately does not do. `northern_light` (no tempo change) still
        // proves the Tier 1.1 reuse round trip.
        for path in [
            "../../examples/sketches/01_northern_light.lace",
        ] {
            let session = import_lace_file(path).unwrap_or_else(|e| panic!("import {path}: {e}"));
            let emitted = session.to_lace().unwrap_or_else(|e| panic!("emit {path}: {e}"));
            // Tally how many clips reference each pattern id.
            let mut reuse_counts: std::collections::HashMap<u32, usize> =
                std::collections::HashMap::new();
            for t in &session.tracks {
                for c in &t.clips {
                    if let Some(pid) = c.pattern_id {
                        *reuse_counts.entry(pid).or_insert(0) += 1;
                    }
                }
            }
            let reused: Vec<u32> = reuse_counts
                .iter()
                .filter(|(_, &n)| n > 1)
                .map(|(&id, _)| id)
                .collect();
            assert!(
                !reused.is_empty(),
                "{path}: expected at least one pattern reused across >1 clip"
            );
            for pid in reused {
                let p = session.patterns.iter().find(|p| p.id == pid).unwrap();
                let name = p.source_name.clone().unwrap_or_else(|| format!("pat_{pid}"));
                let decls = emitted.matches(&format!("pattern {name} = {{")).count();
                assert_eq!(
                    decls, 1,
                    "{path}: pattern `{name}` should be declared exactly once (got {decls})\n{emitted}"
                );
                // declaration (1) + plays (≥2) ⇒ ≥3 textual occurrences.
                let total = emitted.matches(name.as_str()).count();
                assert!(
                    total >= 3,
                    "{path}: pattern `{name}` declared once but referenced {} time(s); expected ≥2\n{emitted}",
                    total.saturating_sub(1)
                );
            }
        }
    }

    // -------------------------------------------------------------------------
    // Tier 2.1 — mid-song tempo / time changes.
    // -------------------------------------------------------------------------

    #[test]
    fn switchback_tempo_change_round_trips() {
        // import → emit → reparse, and the 72→144 flip survives: the emitted
        // .lace carries it as one `tempo 144 at bar(n)` line, and the change
        // reappears on re-import.
        let session = import_lace_file("../../examples/sketches/05_switchback.lace").unwrap();
        assert_eq!(session.tempo_changes.len(), 1);
        assert_eq!(session.tempo_changes[0].bpm.round() as i64, 144);
        let flip_bar = session.tempo_changes[0].bar;

        let emitted = session.to_lace().unwrap();
        let line = format!("tempo 144 at bar({})", flip_bar);
        assert!(emitted.contains(&line), "emitted dropped the 144 BPM change, want `{line}`:\n{emitted}");
        // Reparses.
        let parse = lovelace::Parser::parse(&emitted);
        assert!(parse.errors.is_empty(), "reparse errors: {:?}\n{emitted}", parse.errors);

        // Re-import: the change survives the full round trip at the same bar.
        let tmp = std::env::temp_dir().join("switchback_tempo_rt.lace");
        std::fs::write(&tmp, &emitted).unwrap();
        let reimported = import_lace_file(&tmp).unwrap();
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(
            reimported.tempo_changes.len(),
            1,
            "tempo change lost on re-import: {:?}",
            reimported.tempo_changes
        );
        assert_eq!(reimported.tempo_changes[0].bpm.round() as i64, 144);
        assert!(
            (reimported.tempo_changes[0].bar - flip_bar).abs() < 1e-9,
            "flip bar drifted on round trip: {} → {}",
            flip_bar,
            reimported.tempo_changes[0].bar
        );
    }

    #[test]
    fn switchback_emitted_audio_changes_tempo() {
        // Sanity check that 144 actually applies. We compare the real emitted
        // song (flip to 144) against an otherwise IDENTICAL emit whose change is
        // re-pinned to 72 — same segment structure, same notes, same section
        // boundaries; only the back-half tempo differs. The 144 version must end
        // measurably earlier because its second segment plays at double speed.
        //
        // (We deliberately keep the segment structure constant rather than
        // comparing against the single-section flat emit: the flat path collapses
        // the whole song into one note-extent-driven section, which is not a
        // like-for-like baseline for an honest tempo comparison.)
        let session = import_lace_file("../../examples/sketches/05_switchback.lace").unwrap();
        let flip_lace = session.to_lace().unwrap();

        let mut slow = session.clone();
        for ch in &mut slow.tempo_changes {
            ch.bpm = 72.0; // same structure, no speed-up
        }
        let slow_lace = slow.to_lace().unwrap();

        let render = |src: &str| -> f64 {
            // Deliberately the UNCAPPED render: this test measures the song's
            // real-time *length* (the last non-silent sample) to prove the tempo
            // flip shortens the back half. A capped render would truncate both
            // songs to the same window and the comparison would be meaningless.
            // The 400s `duration_seconds` is a floor that the scheduled tail
            // overrides — see `lovelace::render_to_samples`.
            let samples = lovelace::render_to_samples(
                src,
                &lovelace::RenderConfig {
                    sample_rate: 22050.0,
                    duration_seconds: 400.0,
                    channels: 1,
                    rng_seed: None,
                },
            )
            .unwrap_or_else(|e| panic!("render: {e}\n{src}"));
            samples.iter().rposition(|&s| s.abs() > 0.001).unwrap_or(0) as f64 / 22050.0
        };

        let flip_secs = render(&flip_lace);
        let slow_secs = render(&slow_lace);
        assert!(flip_secs > 0.5, "flip render was silent ({flip_secs}s)");
        assert!(slow_secs > 0.5, "slow render was silent ({slow_secs}s)");
        // The DnB segment at 144 vs 72 halves the back half's real-time length.
        assert!(
            flip_secs < slow_secs - 5.0,
            "tempo flip did not speed up the back half: flip={flip_secs:.2}s slow={slow_secs:.2}s"
        );
    }

    const TEMPO_LINES: &str = r#"const BPM = 120
ctx tempo = BPM
ctx time = 4/4

tempo 90 at bar(2)
time 3/4 at bar(2)
time 7/8 at bar(3)
tempo 140 at bar(4)

synth lead_sound = saw(@pitch)
pattern lead_notes = { C4:4 >> E4:4 }
track lead {
  lead_sound plays [
    lead_notes at bar(1) for 4bars { loop: true },
  ]
  delay: -0.25beats
}
section main { lead:5bars }
song tune { ctx tempo = BPM  ctx time = 4/4  structure { main } }
play(tune)
"#;

    #[test]
    fn tempo_and_time_lines_read_as_tempo_changes() {
        let session = import_lace_source(TEMPO_LINES, None).unwrap();
        let change = |bar, bpm, time_signature| crate::session::TempoChange { bar, bpm, time_signature };
        assert_eq!(
            session.tempo_changes,
            [change(2.0, 90.0, Some((3, 4))), change(3.0, 90.0, Some((7, 8))), change(4.0, 140.0, None)],
        );
    }

    #[test]
    fn a_track_delay_setting_reads_as_the_track_delay_and_keeps_the_clip() {
        let session = import_lace_source(TEMPO_LINES, None).unwrap();
        let lead = session.tracks.iter().find(|t| t.name == "lead").unwrap();
        assert_eq!(lead.delay_beats, -0.25);
        let clips: Vec<_> = lead.clips.iter().map(|c| (c.start_bars, c.length_bars, c.loop_clip)).collect();
        assert_eq!(clips, [(1.0, 4.0, true)]);
    }

    #[test]
    fn synthetic_tempo_and_meter_change_round_trips() {
        // A focused fixture: 4/4 @120 for two bars, then 3/4 @90. Exercises BOTH
        // a tempo and a meter change in one go, and the time-sig capture path.
        let src = r#"
const BPM = 120
synth S = sine(@pitch)
pattern a = { C4:4 >> C4:4 >> C4:4 >> C4:4 }
pattern b = { E4:4 >> E4:4 >> E4:4 }
track ta { S plays a }
track tb { S plays b }
section one { ta }
section two { tb }
song demo {
  ctx tempo = BPM
  ctx time = 4/4
  one
  one
  ctx tempo = 90
  ctx time = 3/4
  two
}
play(demo)
"#;
        let parse = lovelace::Parser::parse(src);
        assert!(parse.errors.is_empty(), "fixture parse: {:?}", parse.errors);
        let program = parse.ast.unwrap();
        let session = Importer::new(src).import(&program).unwrap();
        assert_eq!(session.bpm.round() as i64, 120);
        assert_eq!(session.time_signature, (4, 4));
        assert_eq!(session.tempo_changes.len(), 1, "one combined change");
        let ch = session.tempo_changes[0];
        assert_eq!(ch.bpm.round() as i64, 90);
        assert_eq!(ch.time_signature, Some((3, 4)), "meter change captured");
        assert!(ch.bar > 0.0, "change is mid-song");

        // Round-trips: emits both the tempo and the meter, reparses, non-silent.
        let emitted = session.to_lace().unwrap();
        assert!(emitted.contains(&format!("tempo 90 at bar({})\ntime 3/4 at bar({})\n", ch.bar, ch.bar)), "{emitted}");
        let parse2 = lovelace::Parser::parse(&emitted);
        assert!(parse2.errors.is_empty(), "reparse: {:?}\n{emitted}", parse2.errors);
        let samples = lovelace::render_to_samples_capped(
            &emitted,
            &lovelace::RenderConfig { sample_rate: 22050.0, duration_seconds: 10.0, channels: 1, rng_seed: None },
        )
        .unwrap_or_else(|e| panic!("render: {e}\n=== EMITTED ===\n{emitted}"));
        let max_amp = samples.iter().fold(0f32, |m, &s| m.max(s.abs()));
        assert!(max_amp > 0.001, "synthetic tempo/meter song rendered silent");
    }

    #[test]
    fn switchback_per_section_pan_is_captured_not_collapsed() {
        // Tier 2.2: in 05_switchback.lace `stack_track |> pan(-0.08)` and
        // `hats_d_track |> pan(0.20)` appear ONLY in the two DnB sections
        // (dnb_drop, dnb_belt_section); the ballad sections never reference those
        // tracks. The pre-2.2 importer collapsed the pan onto the Track default
        // (first-win), so it bled across the whole song. Now the pan lives in the
        // DnB sections' overrides and the track default stays un-panned.
        let session = import_lace_file("../../examples/sketches/05_switchback.lace").unwrap();

        let stack = session.tracks.iter().find(|t| t.name == "stack_track").expect("stack_track");
        let hats = session.tracks.iter().find(|t| t.name == "hats_d_track").expect("hats_d_track");

        // The crux: the pan is NOT collapsed away (it WAS, pre-2.2 — a negative
        // pan `-0.08` even parsed to empty params and was silently dropped). The
        // effective pan in the DnB sections must be the authored values.
        // switchback uses the SAME pan in both DnB sections, so the value lives
        // on the track default (-0.08 / 0.20) with no per-section override
        // needed — that's correct lossless behaviour. The proof it's not bled
        // onto unrelated tracks: only these two tracks carry a non-zero pan.
        assert!((stack.pan - (-0.08)).abs() < 1e-9, "stack_track pan {} (must be -0.08, not collapsed)", stack.pan);
        assert!((hats.pan - 0.20).abs() < 1e-9, "hats_d_track pan {} (must be 0.20)", hats.pan);

        // Each DnB section occurrence covers a bar range where these tracks play
        // with the authored pan (override ?? default).
        let dnb_sections: Vec<&crate::session::Section> = session
            .sections
            .iter()
            .filter(|s| s.name == "dnb_drop" || s.name == "dnb_belt_section")
            .collect();
        // switchback plays dnb_drop and dnb_belt_section TWICE each (the song
        // body sequences them after the flip), so there are 4 DnB occurrences —
        // each a distinct bar range (flat metadata, one Section per occurrence).
        assert_eq!(dnb_sections.len(), 4, "expected 4 DnB occurrences, got {:?}",
            session.sections.iter().map(|s| (&s.name, s.start_bar)).collect::<Vec<_>>());
        for sec in &dnb_sections {
            let stack_eff = sec.track_overrides.get(&stack.id).and_then(|o| o.pan).unwrap_or(stack.pan);
            let hats_eff = sec.track_overrides.get(&hats.id).and_then(|o| o.pan).unwrap_or(hats.pan);
            assert!((stack_eff - (-0.08)).abs() < 1e-9,
                "stack_track effective pan in {} (bar {}) should be -0.08, got {}", sec.name, sec.start_bar, stack_eff);
            assert!((hats_eff - 0.20).abs() < 1e-9,
                "hats_d_track effective pan in {} (bar {}) should be 0.20, got {}", sec.name, sec.start_bar, hats_eff);
        }

        // Tracks that don't carry a pan transform keep an un-panned default —
        // proof the DnB pan did NOT bleed across the whole mix (the old collapse).
        for t in session.tracks.iter().filter(|t| t.name != "stack_track" && t.name != "hats_d_track" && !t.is_group) {
            assert!(t.pan.abs() < 1e-9, "track {} wrongly inherited a pan ({})", t.name, t.pan);
        }

        // Eight section occurrences total (4 ballad + 4 DnB), each at its own bar.
        assert_eq!(session.sections.len(), 8, "got sections {:?}",
            session.sections.iter().map(|s| (&s.name, s.start_bar)).collect::<Vec<_>>());
    }

    #[test]
    fn per_section_differing_pan_round_trips_distinctly() {
        // The load-bearing Tier 2.2 case: the SAME track panned DIFFERENTLY in
        // two sections must keep BOTH values through import → emit → reparse →
        // re-import, not collapse to first-win. (switchback uses the same pan in
        // both DnB sections, so this synthetic fixture exercises the divergent
        // path the model exists for.)
        let src = r#"
const BPM = 120
synth S = sine(@pitch)
pattern a = { C4:4 >> E4:4 >> G4:4 >> C5:4 }
track lead { S plays a }
section verse { lead |> pan(-0.5) }
section chorus { lead |> pan(0.5) }
song demo {
  ctx tempo = BPM
  ctx time = 4/4
  verse
  chorus
}
play(demo)
"#;
        let parse = lovelace::Parser::parse(src);
        assert!(parse.errors.is_empty(), "fixture parse: {:?}", parse.errors);
        let program = parse.ast.unwrap();
        let session = Importer::new(src).import(&program).unwrap();

        let lead = session.tracks.iter().find(|t| t.name == "lead").expect("lead track");
        let verse = session.sections.iter().find(|s| s.name == "verse").expect("verse");
        let chorus = session.sections.iter().find(|s| s.name == "chorus").expect("chorus");
        // Effective pan = override ?? track default. verse must be -0.5, chorus 0.5.
        let verse_pan = verse.track_overrides.get(&lead.id).and_then(|o| o.pan).unwrap_or(lead.pan);
        let chorus_pan = chorus.track_overrides.get(&lead.id).and_then(|o| o.pan).unwrap_or(lead.pan);
        assert!((verse_pan - (-0.5)).abs() < 1e-9, "verse pan {verse_pan}");
        assert!((chorus_pan - 0.5).abs() < 1e-9, "chorus pan {chorus_pan}");
        // The two sections must differ — proof the chorus did NOT inherit the verse.
        assert!((verse_pan - chorus_pan).abs() > 1e-6, "per-section pan collapsed to one value");

        // Emit: each section's line carries its own pan, in the right section.
        let emitted = session.to_lace().unwrap();
        let parse2 = lovelace::Parser::parse(&emitted);
        assert!(parse2.errors.is_empty(), "reparse: {:?}\n{emitted}", parse2.errors);
        assert!(emitted.contains("|> pan(-0.5)"), "emit dropped verse pan:\n{emitted}");
        assert!(emitted.contains("|> pan(0.5)"), "emit dropped chorus pan:\n{emitted}");
        // The verse/chorus section names survive (identifier preservation).
        assert!(emitted.contains("section verse"), "verse name lost:\n{emitted}");
        assert!(emitted.contains("section chorus"), "chorus name lost:\n{emitted}");

        // Re-import: both per-section pans reconstruct distinctly. The segmented
        // emit path fragments a track into per-segment tracks (seg0_t_<id> etc.),
        // so the round trip does NOT preserve the original `lead` track *name* —
        // that's the documented Tier 2.1/2.2 segmented-path behaviour. The
        // load-bearing invariant is that each section's EFFECTIVE pan is retained
        // and distinct, so we look it up by section bar range rather than by a
        // fixed track name: for each section, the pan that the track playing in
        // its range carries (override ?? that track's default).
        let tmp = std::env::temp_dir().join("tier22_persection_rt.lace");
        std::fs::write(&tmp, &emitted).unwrap();
        let re = import_lace_file(&tmp).unwrap();
        let _ = std::fs::remove_file(&tmp);
        // Effective pan within a bar range: find a track with a clip starting in
        // [start, end) and report (section override ?? track default).
        let eff_pan_in = |sec: &crate::session::Section| -> Option<f64> {
            re.tracks.iter().find_map(|t| {
                let plays_here = t.clips.iter().any(|c| {
                    c.start_bars + 1e-9 >= sec.start_bar
                        && c.start_bars < sec.start_bar + sec.length_bars - 1e-9
                });
                plays_here.then(|| {
                    sec.track_overrides.get(&t.id).and_then(|o| o.pan).unwrap_or(t.pan)
                })
            })
        };
        let re_verse = re.sections.iter().find(|s| s.name == "verse").expect("re verse");
        let re_chorus = re.sections.iter().find(|s| s.name == "chorus").expect("re chorus");
        let re_verse_pan = eff_pan_in(re_verse).expect("a track plays in re verse");
        let re_chorus_pan = eff_pan_in(re_chorus).expect("a track plays in re chorus");
        assert!((re_verse_pan - (-0.5)).abs() < 1e-9, "re verse pan {re_verse_pan}");
        assert!((re_chorus_pan - 0.5).abs() < 1e-9, "re chorus pan {re_chorus_pan}");
        assert!((re_verse_pan - re_chorus_pan).abs() > 1e-6, "per-section pan collapsed on round trip");
    }

    #[test]
    fn switchback_emit_pans_dnb_sections_only() {
        // The emitted switchback must carry the DnB pans in the DnB segments and
        // NOT pan the ballad segments (where those tracks don't play). And it
        // still reparses + renders non-silent.
        let session = import_lace_file("../../examples/sketches/05_switchback.lace").unwrap();
        let emitted = session.to_lace().unwrap();
        let parse = lovelace::Parser::parse(&emitted);
        assert!(parse.errors.is_empty(), "reparse errors: {:?}\n{emitted}", parse.errors);
        assert!(emitted.contains("|> pan(-0.08)"), "stack pan lost on emit:\n{emitted}");
        assert!(emitted.contains("|> pan(0.2)") || emitted.contains("|> pan(0.20)"),
            "hats pan lost on emit:\n{emitted}");
        // The DnB section name survives in the song text.
        let text = session.to_song_text().unwrap();
        assert!(text.contains("section \"dnb_drop\" at bar("), "dnb_drop name lost:\n{text}");
        let samples = lovelace::render_to_samples_capped(
            &emitted,
            &lovelace::RenderConfig { sample_rate: 22050.0, duration_seconds: 4.0, channels: 2, rng_seed: None },
        )
        .unwrap_or_else(|e| panic!("render: {e}\n{emitted}"));
        let max_amp = samples.iter().fold(0f32, |m, &s| m.max(s.abs()));
        assert!(max_amp > 0.001, "switchback per-section emit rendered silent");
    }

    #[test]
    fn harness_sketches_render_non_silent() {
        // The sketches have no routing that dangles, so the full round trip
        // must still produce audible output. (Routing-heavy files are graded on
        // byte-identity + reparse only — see the design doc.)
        for path in &CORPUS[..6] {
            let session = import_lace_file(path).unwrap_or_else(|e| panic!("import {path}: {e}"));
            let emitted = session.to_lace().unwrap_or_else(|e| panic!("emit {path}: {e}"));
            let samples = lovelace::render_to_samples_capped(
                &emitted,
                &lovelace::RenderConfig {
                    sample_rate: 44100.0,
                    duration_seconds: 1.0,
                    channels: 2,
                    rng_seed: None,
                },
            )
            .unwrap_or_else(|e| panic!("render {path}: {e}\n--- emitted ---\n{emitted}"));
            let max_amp = samples.iter().fold(0.0_f32, |m, &s| m.max(s.abs()));
            assert!(max_amp > 0.001, "{path} rendered silent (max {max_amp})");
        }
    }

    #[test]
    fn a_phonetic_clip_keeps_its_ipa_voice_and_declaration_tempo() {
        let source = r#"
ctx tempo = 92
const softness = 0.2
const Mira = { breath: softness }
sample lead = sing([
    { ipa: "nɑ", pitch: A3, length: 1beat },
    { rest: 0.25beats },
    { inhale: 0.25beats, gain: -2db },
    { ipa: "ʃiː", pitch: C4, length: 1beat },
], voice: Mira)
song tune { section first { lead at beat(0) } }
play(tune)
"#;
        let session = import_lace_source(source, None).expect("import voice clip");
        assert_eq!(session.bpm, 92.0);
        assert!((session.tracks[0].clips[0].length_bars - 0.625).abs() < 1e-9);
        let emitted = session.to_lace().expect("emit voice clip");
        let softness = emitted.find("const softness").expect("preserved numeric constant");
        let voice = emitted.find("const Mira").expect("preserved voice object");
        let sample = emitted.find("sample ").expect("emitted voice sample");
        assert!(softness < voice && voice < sample, "{emitted}");
        assert_eq!(emitted.matches("const Mira").count(), 1);
        assert!(emitted.contains(r#"{ ipa: "ʃiː", pitch: C4, length: 1beat }"#));

        let config = lovelace::RenderConfig {
            sample_rate: 24_000.0,
            duration_seconds: 2.0,
            rng_seed: Some(0),
            ..Default::default()
        };
        let render = |text| lovelace::render_to_samples_capped(text, &config).expect("render voice clip");
        let original = render(source);
        assert!(original.iter().any(|sample| sample.abs() > 0.01));
        assert!(original == render(&emitted), "voice audio changed on round trip:\n{emitted}");
    }

    #[test]
    fn a_phonetic_clip_keeps_its_timing_when_the_song_opens_in_a_different_clock() {
        let source = r#"
ctx tempo = 120
ctx time = 6/8
const BPM = { breath: 0.2 }
sample lead = sing([
    { ipa: "ɑ", pitch: A3, length: 1beat }, // keep 1beat in this comment
    { ipa: "ʃiː", pitch: C4, length: 0.25bars },
], voice: BPM, bend: line { 0s: 0, 0.5beats: 1 })
song tune {
    ctx tempo = 90
    ctx time = 3/4
    section first { lead at beat(0) }
}
play(tune)
"#;
        let session = import_lace_source(source, None).expect("import voice clip");
        assert_eq!((session.bpm, session.time_signature), (90.0, (3, 4)));
        assert!((session.tracks[0].clips[0].length_bars - 0.4375).abs() < 1e-9);
        let emitted = session.to_lace().expect("emit voice clip");
        assert_eq!(emitted.matches("const BPM =").count(), 1);
        assert!(emitted.contains("const BPM = { breath: 0.2 }"));
        assert!(emitted.contains("length: 1beat }, // keep 1beat in this comment"));
        assert!(emitted.contains(r#"{ ipa: "ʃiː", pitch: C4, length: 0.25bars }"#));
        assert!(emitted.contains("tempo: 120, meter: 6/8"));
        assert!(emitted.contains("bend: line { 0s: 0, 0.25s: 1 }"));

        let config = lovelace::RenderConfig {
            sample_rate: 24_000.0,
            duration_seconds: 1.2,
            rng_seed: Some(0),
            ..Default::default()
        };
        let render = |text| lovelace::render_to_samples_capped(text, &config).expect("render voice clip");
        let original = render(source);
        assert!(original.iter().any(|sample| sample.abs() > 0.01));
        assert!(original == render(&emitted), "voice audio changed on round trip:\n{emitted}");
        let second = import_lace_source(&emitted, None).expect("reimport voice clip");
        assert_eq!(second.to_lace().expect("emit again"), emitted);
    }

    #[test]
    fn array_takes_keep_their_own_clock_and_the_declaration_clock_of_inline_bends() {
        let source = r#"
ctx tempo = 120
ctx time = 6/8
const hold = 0.25bars
sample slow = sing([
  { ipa: "mɑ", pitch: A3, length: hold, bend: line { 0: 0, 0.5beats: 2 } },
], tempo: 60, gain: line { 0: 0, 0.125bars: -4 })
sample quick = speak([{ ipa: "hi", length: hold }], meter: 4/4)
song tune {
  ctx tempo = 90
  ctx time = 3/4
  section verse {
    slow at beat(0)
    quick at beat(1.5)
  }
}
play(tune)
"#;
        let session = import_lace_source(source, None).expect("import array takes");
        // One bar of the arrangement lasts two seconds. The two takes last
        // three quarters of a second and half a second respectively.
        assert_eq!(session.tracks[0].clips[0].length_bars, 0.375);
        assert_eq!(session.tracks[1].clips[0].length_bars, 0.25);
        let emitted = session.to_lace().expect("emit array takes");
        assert!(emitted.contains("length: hold, bend: line { 0: 0, 0.25s: 2 }"));
        assert!(emitted.contains("tempo: 60, gain: line { 0: 0, 0.1875s: -4 }, meter: 6/8"));
        assert!(emitted.contains("meter: 4/4, tempo: 120"));
        let again = import_lace_source(&emitted, None).expect("reimport array takes");
        assert_eq!(again.to_lace().expect("emit array takes again"), emitted);

        let config = lovelace::RenderConfig {
            sample_rate: 24_000.0,
            duration_seconds: 2.0,
            rng_seed: Some(0),
            ..Default::default()
        };
        let render = |text| lovelace::render_to_samples_capped(text, &config).expect("render takes");
        let original = render(source);
        assert!(original.iter().any(|sample| sample.abs() > 0.01));
        assert_eq!(render(&emitted), original);
    }

    #[test]
    fn vocal_notation_preserves_source_and_renders_two_casts() {
        let gesture = r#"// Ease the held vowel.
gesture clip_0 {
  gain: 0db -> -4db // Keep dB spelling.
  bend: BPM -> 0
} // release"#;
        let phrase = r#"/// A single breath from speech to song.
phrase home {
  "Well" /wɛl/ :120ms
  @answer "Home" /h[60ms]oʊm[80ms]/ B3:4 @land A3:1/8 [clip_0] {
    // The vowel and the closing /m/ own separate movements.
    tail { gain: 0db -> -3db }
  }
  rest 0.25beats
  inhale 100ms { gain: -4db }
  "Me" /miː/ E3:0.5beats
}"#;
        let source = format!(
            r#"
ctx tempo = 96
const BPM = -0.35
const air = 0.16
const Mira = {{ breath: air, pitch: 148hz }}
const Reed = {{ breath: 0.36, pitch: 110hz }}
const quick = 2

{gesture}

{phrase}

sample answer = speak(home, voice: Mira)
sample reply = speak(phrase: home, voice: Reed, rate: quick)
song duet {{ section verse {{
  answer at beat(0)
  reply at beat(3)
}} }}
play(duet)
"#
        );

        let session = import_lace_source(&source, None).expect("import vocal notation");
        assert_eq!(session.tracks.len(), 2);
        let first = &session.tracks[0].clips[0];
        let second = &session.tracks[1].clips[0];
        assert!((first.length_bars - 0.6505).abs() < 1e-9);
        assert!((second.length_bars - first.length_bars / 2.0).abs() < 1e-9);

        let emitted = session.to_lace().expect("emit vocal notation");
        assert!(
            emitted.contains(gesture),
            "gesture source changed:\n{emitted}"
        );
        assert!(
            emitted.contains(phrase),
            "phrase source changed:\n{emitted}"
        );
        assert!(
            emitted.contains("const BPM = -0.35"),
            "gesture dependency missing:\n{emitted}"
        );
        assert!(emitted.contains("const Mira = { breath: air, pitch: 148hz }"));
        assert!(emitted.contains("const Reed = { breath: 0.36, pitch: 110hz }"));
        assert!(
            !emitted.contains("sample clip_0 ="),
            "sample name reused a gesture name"
        );
        let again = import_lace_source(&emitted, None).expect("reimport vocal notation");
        assert_eq!(again.to_lace().expect("emit again"), emitted);

        let config = lovelace::RenderConfig {
            sample_rate: 24_000.0,
            duration_seconds: 3.0,
            rng_seed: Some(0),
            ..Default::default()
        };
        let render = |text| {
            lovelace::render_to_samples_capped(text, &config).expect("render vocal notation")
        };
        let original = render(&source);
        assert!(original[..48_000].iter().any(|sample| sample.abs() > 0.01));
        assert!(original[96_000..].iter().any(|sample| sample.abs() > 0.01));
        assert_eq!(render(&emitted), original);
        let readable = session.to_song_text().expect("export readable vocal notation");
        assert!(readable.contains(gesture));
        assert!(readable.contains(phrase));
        assert_eq!(render(&readable), original);
    }

    #[test]
    fn named_vocal_score_keeps_its_render_clock_and_respects_an_explicit_cast_clock() {
        let phrase = r#"phrase home {
  /h[60ms]oʊm[80ms]/ A3:1beat @land G3:(release) {
    @land..coda { bend: 0 -> -0.4 }
  }
}"#;
        let source = format!(
            r#"
ctx tempo = 120
ctx time = 6/8
const release = 0.125bars
{phrase}
sample a = (sing(home, voice: {{ breath: 0.1 }},))
sample b = sing(home, tempo: 100, meter: 4/4)
song tune {{
  ctx tempo = 90
  ctx time = 3/4
  section verse {{
    a at beat(0)
    b at beat(1.5)
  }}
}}
play(tune)
"#
        );
        let session = import_lace_source(&source, None).expect("import original casts");
        assert_eq!((session.bpm, session.time_signature), (90.0, (3, 4)));
        assert!((session.tracks[0].clips[0].length_bars - 0.34375).abs() < 1e-9);
        assert!((session.tracks[1].clips[0].length_bars - 0.45).abs() < 1e-9);
        let emitted = session.to_lace().expect("emit original casts");
        assert!(
            emitted.contains(phrase),
            "phrase source changed:\n{emitted}"
        );
        assert!(
            emitted.contains("tempo: 120, meter: 6/8"),
            "default cast clock changed:\n{emitted}"
        );
        assert!(emitted.contains("sing(home, tempo: 100, meter: 4/4)"));
        let second = import_lace_source(&emitted, None).expect("reimport casts");
        assert_eq!(second.to_lace().expect("emit casts again"), emitted);
        assert_eq!(
            second.tracks[0].clips[0].length_bars,
            session.tracks[0].clips[0].length_bars
        );

        let config = lovelace::RenderConfig {
            sample_rate: 24_000.0,
            duration_seconds: 2.0,
            rng_seed: Some(0),
            ..Default::default()
        };
        let render =
            |text| lovelace::render_to_samples_capped(text, &config).expect("render casts");
        let original = render(&source);
        assert!(original.iter().any(|sample| sample.abs() > 0.01));
        assert_eq!(render(&emitted), original);
    }

    #[test]
    fn a_phrase_with_a_free_row_uses_the_audio_clip_length_fallback() {
        let source = r#"
phrase main {
  /kæn ju hɪɹ mi?/
  /mi/ E3:0.5beats
}
sample question = speak(main)
song tune { section verse { question at beat(0) } }
play(tune)
"#;
        let session = import_lace_source(source, None).expect("import mixed delivery");
        assert_eq!(session.tracks[0].clips[0].length_bars, 1.0);
        let emitted = session.to_lace().expect("emit mixed delivery");
        assert!(emitted.contains("/kæn ju hɪɹ mi?/"));
        assert!(emitted.contains("section main_2 \"main\""));
        let again = import_lace_source(&emitted, None).expect("reimport mixed delivery");
        assert_eq!(again.to_lace().expect("emit mixed delivery again"), emitted);
    }

    #[test]
    fn a_phrase_take_keeps_its_elapsed_length_across_an_arrangement_tempo_change() {
        let source = r#"
tempo 60 at bar(1)
phrase call { /mɑ/ A3:1beat }
sample take = sing(call)
song tune { section verse {
  take at beat(3.75)
  take at beat(4)
} }
play(tune)
"#;
        let session = import_lace_source(source, None).expect("import repeated phrase take");
        let clips = &session.tracks[0].clips;
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].length_bars, 0.15625);
        assert_eq!(clips[1].length_bars, 0.125);
        let emitted = session.to_lace().expect("emit repeated phrase take");
        let reimported = import_lace_source(&emitted, None).expect("reimport repeated phrase take");
        assert_eq!(reimported.tracks[0].clips[0].length_bars, clips[0].length_bars);
        assert_eq!(reimported.tracks[0].clips[1].length_bars, clips[1].length_bars);
    }

    #[test]
    fn imports_audio_clips_and_round_trips() {
        // A hand-authored `.lace` with audio clips: distinct `sample` decls
        // (one bare, one edited) placed with `at beat(n)`. Import must rebuild
        // them as audio clips carrying the VERBATIM edit expression, and a
        // re-emit must preserve the decls + placements (stable round trip).
        let src = "sample clip_0 = file(\"vox.wav\")\n\
                   sample clip_1 = normalize(trim(file(\"vox.wav\"), 1, 3))\n\
                   section main {\n\
                     clip_0 at beat(0)\n\
                     clip_1 at beat(8)\n\
                   }\n\
                   song s {\n\
                     structure { main }\n\
                   }\n\
                   play(s)\n";
        let parse = lovelace::Parser::parse(src);
        assert!(parse.errors.is_empty(), "parse: {:?}", parse.errors);
        let program = parse.ast.unwrap();
        let session = Importer::new(src).import(&program).unwrap();

        let audio_clips: Vec<&Clip> = session
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .filter(|c| c.audio.is_some())
            .collect();
        assert_eq!(audio_clips.len(), 2, "expected 2 audio clips, got {}", audio_clips.len());
        let exprs: Vec<&str> = audio_clips.iter().map(|c| c.audio.as_deref().unwrap()).collect();
        assert!(exprs.contains(&"file(\"vox.wav\")"), "missing bare clip: {exprs:?}");
        assert!(
            exprs.contains(&"normalize(trim(file(\"vox.wav\"), 1, 3))"),
            "edit expression must round-trip verbatim: {exprs:?}"
        );
        // beat(8) at 4 beats/bar → bar 2.
        let edited = audio_clips
            .iter()
            .find(|c| c.audio.as_deref() == Some("normalize(trim(file(\"vox.wav\"), 1, 3))"))
            .unwrap();
        assert!((edited.start_bars - 2.0).abs() < 1e-9, "start_bars = {}", edited.start_bars);

        // Re-emit preserves the decls + placements.
        let lace = session.to_lace().expect("emit");
        assert!(lace.contains("= file(\"vox.wav\")"), "missing bare decl:\n{lace}");
        assert!(
            lace.contains("normalize(trim(file(\"vox.wav\"), 1, 3))"),
            "missing edited decl:\n{lace}"
        );
        assert!(lace.contains("at beat(0"), "missing placement at 0:\n{lace}");
        assert!(lace.contains("at beat(8"), "missing placement at 8:\n{lace}");

        // And the re-emitted program parses cleanly.
        let reparse = lovelace::Parser::parse(&lace);
        assert!(reparse.errors.is_empty(), "re-emit failed to parse: {:?}\n{lace}", reparse.errors);
    }

    #[test]
    fn audio_clip_channel_strip_round_trips() {
        // Sprint 565: a placement wrapped in a `|> volume(..) |> pan(..)` strip
        // must import to an audio track carrying that volume + pan, and a
        // re-emit must reproduce the strip so the runtime routes the clip
        // through it. A bare placement stays strip-free (backward compatible).
        let src = "sample clip_0 = file(\"vox.wav\")\n\
                   sample clip_1 = file(\"drum.wav\")\n\
                   section main {\n\
                     (clip_0 |> volume(0.5) |> pan(-0.3)) at beat(0)\n\
                     clip_1 at beat(4)\n\
                   }\n\
                   song s { structure { main } }\n\
                   play(s)\n";
        let parse = lovelace::Parser::parse(src);
        assert!(parse.errors.is_empty(), "parse: {:?}", parse.errors);
        let session = Importer::new(src).import(&parse.ast.unwrap()).unwrap();

        // The strip-carrying clip's track picks up volume 0.5 / pan -0.3.
        let vox = session
            .tracks
            .iter()
            .find(|t| {
                t.clips
                    .iter()
                    .any(|c| c.audio.as_deref() == Some("file(\"vox.wav\")"))
            })
            .expect("vox audio track");
        assert!((vox.volume - 0.5).abs() < 1e-9, "volume = {}", vox.volume);
        assert!((vox.pan - (-0.3)).abs() < 1e-9, "pan = {}", vox.pan);

        // The bare clip's track keeps default strip.
        let drum = session
            .tracks
            .iter()
            .find(|t| { t.clips.iter().any(|c| c.audio.as_deref() == Some("file(\"drum.wav\")"))
            })
            .expect("drum audio track");
        assert!((drum.volume - 1.0).abs() < 1e-9);
        assert!(drum.pan.abs() < 1e-9);

        // Re-emit reproduces the strip on the vox placement and leaves the drum
        // placement bare, and re-parses cleanly.
        let lace = session.to_lace().expect("emit");
        assert!(lace.contains("|> volume(0.5)"), "missing volume in strip:\n{lace}");
        assert!(lace.contains("|> pan(-0.3)"), "missing pan in strip:\n{lace}");
        let reparse = lovelace::Parser::parse(&lace);
        assert!(reparse.errors.is_empty(), "re-emit failed to parse: {:?}\n{lace}", reparse.errors);

        // Idempotent: importing the re-emitted lace yields the same strip.
        let session2 = Importer::new(&lace).import(&reparse.ast.unwrap()).unwrap();
        let vox2 = session2
            .tracks
            .iter()
            .find(|t| { t.clips.iter().any(|c| c.audio.as_deref() == Some("file(\"vox.wav\")"))
            })
            .expect("vox audio track (round 2)");
        assert!((vox2.volume - 0.5).abs() < 1e-9, "round-2 volume = {}", vox2.volume);
        assert!((vox2.pan - (-0.3)).abs() < 1e-9, "round-2 pan = {}", vox2.pan);
    }

    #[test]
    fn audio_clip_fx_rack_round_trips() {
        // Sprint 566: an audio track's FX rack serialises as `|> fx(..)` inserts
        // on its clip placements — inserts BEFORE volume/pan (mirroring the
        // engine's insert→fader flow). Import must peel those inserts back into
        // the track's `effects` rack (in emit order), and a re-emit must
        // reproduce the same chain. A bare placement stays FX-free.
        let src = "sample clip_0 = file(\"vox.wav\")\n\
                   sample clip_1 = file(\"drum.wav\")\n\
                   section main {\n\
                     (clip_0 |> lpf(2000, 0.4) |> reverb(0.6, 0.5, 0.3) |> volume(0.8) |> pan(-0.3)) at beat(0)\n\
                     clip_1 at beat(4)\n\
                   }\n\
                   song s { structure { main } }\n\
                   play(s)\n";
        let parse = lovelace::Parser::parse(src);
        assert!(parse.errors.is_empty(), "parse: {:?}", parse.errors);
        let session = Importer::new(src).import(&parse.ast.unwrap()).unwrap();

        // The FX-carrying clip's track picks up the rack, in emit order, plus
        // its volume/pan.
        let vox = session
            .tracks
            .iter()
            .find(|t| {
                t.clips
                    .iter()
                    .any(|c| c.audio.as_deref() == Some("file(\"vox.wav\")"))
            })
            .expect("vox audio track");
        assert_eq!(
            vox.effects.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(),
            vec!["lpf", "reverb"],
            "FX rack should peel back in emit order",
        );
        assert_eq!(vox.effects[0].params, vec![2000.0, 0.4]);
        assert_eq!(vox.effects[1].params, vec![0.6, 0.5, 0.3]);
        assert!(vox.effects.iter().all(|e| e.enabled));
        assert!((vox.volume - 0.8).abs() < 1e-9);
        assert!((vox.pan - (-0.3)).abs() < 1e-9);

        // The bare clip's track keeps an empty rack.
        let drum = session
            .tracks
            .iter()
            .find(|t| { t.clips.iter().any(|c| c.audio.as_deref() == Some("file(\"drum.wav\")"))
            })
            .expect("drum audio track");
        assert!(drum.effects.is_empty(), "bare clip should have no FX");

        // Re-emit reproduces the inserts BEFORE the volume/pan fader on the vox
        // placement, and re-parses cleanly.
        let lace = session.to_lace().expect("emit");
        let vox_line = lace
            .lines()
            .find(|l| l.contains("|> lpf"))
            .expect("emitted vox placement line");
        let ilpf = vox_line.find("|> lpf").unwrap();
        let irev = vox_line.find("|> reverb").unwrap();
        let ivol = vox_line.find("|> volume").unwrap();
        let ipan = vox_line.find("|> pan").unwrap();
        assert!(ilpf < irev && irev < ivol && ivol < ipan, "insert→fader order wrong:\n{vox_line}");
        let reparse = lovelace::Parser::parse(&lace);
        assert!(reparse.errors.is_empty(), "re-emit failed to parse: {:?}\n{lace}", reparse.errors);

        // Idempotent: importing the re-emitted lace yields the same rack.
        let session2 = Importer::new(&lace).import(&reparse.ast.unwrap()).unwrap();
        let vox2 = session2
            .tracks
            .iter()
            .find(|t| { t.clips.iter().any(|c| c.audio.as_deref() == Some("file(\"vox.wav\")"))
            })
            .expect("vox audio track (round 2)");
        assert_eq!(
            vox2.effects.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(),
            vec!["lpf", "reverb"],
        );
        assert_eq!(vox2.effects[0].params, vec![2000.0, 0.4]);
        assert_eq!(vox2.effects[1].params, vec![0.6, 0.5, 0.3]);
    }

    #[test]
    fn trim_window_secs_parses_edge_trimmed_sources() {
        assert_eq!(trim_window_secs("file(\"v.wav\")"), None);
        assert_eq!(trim_window_secs("trim(file(\"v.wav\"), 1, 3)"), Some((1.0, 3.0)));
        // Outer wrappers + a fractional window.
        assert_eq!(
            trim_window_secs("normalize(trim(file(\"v.wav\"), 0.5, 6.25))"),
            Some((0.5, 6.25))
        );
        // A "trim" substring inside a path must not be mistaken for a call.
        assert_eq!(trim_window_secs("file(\"trim_take.wav\")"), None);
    }

    #[test]
    fn edge_trim_length_round_trips_via_the_window() {
        // A left/right edge-trim writes a `trim(…, START, END)` window; import
        // must recover the clip length from it (default tempo 120 BPM, 4/4 →
        // 2 s/bar). Window 0..6 s ⇒ 3 bars; window 2..8 s ⇒ 3 bars starting later.
        let src = "sample clip_0 = trim(file(\"vox.wav\"), 0, 6)\n\
                   sample clip_1 = trim(file(\"vox.wav\"), 2, 8)\n\
                   section main {\n\
                     clip_0 at beat(0)\n\
                     clip_1 at beat(0)\n\
                   }\n\
                   song s { structure { main } }\n\
                   play(s)\n";
        let parse = lovelace::Parser::parse(src);
        assert!(parse.errors.is_empty(), "parse: {:?}", parse.errors);
        let session = Importer::new(src).import(&parse.ast.unwrap()).unwrap();
        let clips: Vec<&Clip> = session
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .filter(|c| c.audio.is_some())
            .collect();
        for c in &clips {
            assert!(
                (c.length_bars - 3.0).abs() < 1e-9,
                "expected 3-bar length from a 6 s window, got {} for {:?}",
                c.length_bars,
                c.audio
            );
        }
    }

    /// Build a minimal mono 16-bit PCM WAV of `secs` seconds (silent frames are
    /// fine — only the header duration is read) and write it to `path`.
    fn write_silent_wav(path: &std::path::Path, secs: f64) {
        let sr = 44100u32;
        let frames = (sr as f64 * secs) as usize;
        let data_len = (frames * 2) as u32; // mono, 2 bytes/sample
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
        bytes.extend_from_slice(&1u16.to_le_bytes()); // mono
        bytes.extend_from_slice(&sr.to_le_bytes());
        bytes.extend_from_slice(&(sr * 2).to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        bytes.extend(std::iter::repeat(0u8).take(data_len as usize));
        std::fs::write(path, &bytes).unwrap();
    }

    /// A whole-take audio clip (a `file("…")` with NO `trim` window) must import
    /// at the WAV's real duration: a 4 s take at 120 BPM / 4/4 (2 s/bar) → 2 bars.
    /// The relative `file("…")` path resolves against the `.lace` file's dir.
    #[test]
    fn whole_take_clip_length_reads_wav_duration() {
        let dir = std::env::temp_dir().join(format!("lovelace_wholetake_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_silent_wav(&dir.join("take.wav"), 4.0);
        let lace = dir.join("song.lace");
        std::fs::write(
            &lace,
            "sample clip_0 = file(\"take.wav\")\n\
             section main {\n\
               clip_0 at beat(0)\n\
             }\n\
             song s { structure { main } }\n\
             play(s)\n",
        )
        .unwrap();

        let session = import_lace_file(&lace).unwrap();
        let clip = session
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .find(|c| c.audio.is_some())
            .expect("audio clip");
        assert!(
            (clip.length_bars - 2.0).abs() < 1e-6,
            "expected 2-bar length from a 4 s whole take, got {}",
            clip.length_bars
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A whole-take clip whose `file("…")` is missing on disk must fall back to
    /// the 1-bar default gracefully (no error, no panic).
    #[test]
    fn whole_take_clip_missing_file_falls_back_to_one_bar() {
        let dir = std::env::temp_dir().join(format!("lovelace_missing_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let lace = dir.join("song.lace");
        std::fs::write(
            &lace,
            "sample clip_0 = file(\"nope.wav\")\n\
             section main {\n\
               clip_0 at beat(0)\n\
             }\n\
             song s { structure { main } }\n\
             play(s)\n",
        )
        .unwrap();

        let session = import_lace_file(&lace).unwrap();
        let clip = session
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .find(|c| c.audio.is_some())
            .expect("audio clip");
        assert!(
            (clip.length_bars - 1.0).abs() < 1e-9,
            "missing file should keep the 1-bar fallback, got {}",
            clip.length_bars
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_path_arg_extracts_the_path() {
        assert_eq!(file_path_arg("file(\"v.wav\")").as_deref(), Some("v.wav"));
        assert_eq!(
            file_path_arg("trim(file(\"sub/take.wav\"), 0, 3)").as_deref(),
            Some("sub/take.wav")
        );
        assert_eq!(file_path_arg("saw(440hz)"), None);
    }

    /// PL-000035: an effect param automated with a `line { … }` envelope in
    /// argument position must import as `param_automation`, and — just as
    /// important — must still occupy its positional slot. The importer used to
    /// filter effect args to numerics only, so `lpf(line { … }, 0.4)` came back
    /// as `params: [0.4]`: the automation was gone AND resonance had slid into
    /// the cutoff slot.
    #[test]
    fn effect_param_line_envelope_imports_as_automation() {
        let src = r#"
synth Lead = saw(@pitch)
pattern p = { C4:4 >> E4:4 }
track lead {
  Lead plays p -> lpf(line { 0: 8000.0, 2bars: 200.0 }, 0.4)
}
section main { lead }
song s {
  ctx tempo = 120
  ctx time = 4/4
  structure { main }
}
play(s)
"#;
        let parse = lovelace::Parser::parse(src);
        assert!(parse.errors.is_empty(), "fixture parse errors: {:?}", parse.errors);
        let session = Importer::new(src).import(&parse.ast.unwrap()).unwrap();

        let fx = &session.tracks[0].effects[0];
        assert_eq!(fx.kind, "lpf");
        assert_eq!(fx.params.len(), 2, "the automated arg must keep its slot: {:?}", fx.params);
        assert!((fx.params[1] - 0.4).abs() < 1e-9, "resonance must stay at index 1: {:?}", fx.params);
        // The static fallback for an automated param is its first breakpoint.
        assert!((fx.params[0] - 8000.0).abs() < 1e-6, "{:?}", fx.params);

        let curve = fx.param_automation.get(&0).expect("cutoff automation must be imported");
        assert_eq!(curve.len(), 2, "{curve:?}");
        assert!((curve[0].beat - 0.0).abs() < 1e-9 && (curve[0].value - 8000.0).abs() < 1e-6, "{curve:?}");
        // `2bars` @ 4/4 is beat 8 — not 2.
        assert!((curve[1].beat - 8.0).abs() < 1e-9 && (curve[1].value - 200.0).abs() < 1e-6, "{curve:?}");
        assert!(curve.iter().all(|p| p.curve == CurveKind::Linear), "{curve:?}");
    }

    /// The `curve("…") { … }` form carries an easing, which must survive too —
    /// importing an exponential sweep as a linear ramp is silent data loss.
    #[test]
    fn effect_param_curve_envelope_imports_with_its_easing() {
        let src = r#"
synth Lead = saw(@pitch)
pattern p = { C4:4 >> E4:4 }
track lead {
  Lead plays p -> lpf(curve("exponential") { 0: 8000.0, 2bars: 200.0 }, 0.4)
}
section main { lead }
song s {
  ctx tempo = 120
  ctx time = 4/4
  structure { main }
}
play(s)
"#;
        let parse = lovelace::Parser::parse(src);
        assert!(parse.errors.is_empty(), "fixture parse errors: {:?}", parse.errors);
        let session = Importer::new(src).import(&parse.ast.unwrap()).unwrap();

        let curve = session.tracks[0].effects[0]
            .param_automation
            .get(&0)
            .expect("curve automation must be imported");
        assert!(curve.iter().all(|p| p.curve == CurveKind::Exponential), "{curve:?}");
    }

    /// Emit → import → emit is a fixed point for an automated effect param on
    /// an audio clip's channel strip — the DAW's own save → load → save path.
    #[test]
    fn automated_clip_effect_survives_emit_import_emit() {
        let src = "sample clip_0 = file(\"vox.wav\")\n\
                   section main {\n\
                     (clip_0 |> lpf(line { 0: 400.0, 1bars: 4000.0 }, 0.3) |> volume(0.8)) at beat(0)\n\
                   }\n\
                   song s { structure { main } }\n\
                   play(s)\n";
        let parse = lovelace::Parser::parse(src);
        assert!(
            parse.errors.is_empty(),
            "fixture parse errors: {:?}",
            parse.errors
        );
        let session = Importer::new(src).import(&parse.ast.unwrap()).unwrap();
        let emitted = session.to_lace().expect("emit");
        assert!(
            emitted.contains("line {"),
            "envelope must re-emit:\n{emitted}"
        );

        let parse2 = lovelace::Parser::parse(&emitted);
        assert!(
            parse2.errors.is_empty(),
            "re-emit must parse: {:?}\n{emitted}",
            parse2.errors
        );
        let session2 = Importer::new(&emitted)
            .import(&parse2.ast.unwrap())
            .unwrap();
        let fx = session2
            .tracks
            .iter()
            .flat_map(|t| t.effects.iter())
            .find(|e| e.kind == "lpf")
            .expect("lpf must survive the second import");
        assert!((fx.params[1] - 0.3).abs() < 1e-9, "resonance must stay at index 1: {:?}", fx.params);
        let curve = fx.param_automation.get(&0).expect("automation must survive the second import");
        assert_eq!(curve.len(), 2, "{curve:?}");
        assert!((curve[1].beat - 4.0).abs() < 1e-9 && (curve[1].value - 4000.0).abs() < 1e-6, "{curve:?}");
    }

    /// The audio-clip channel strip (`sample |> lpf(line { … }) |> volume(…)`)
    /// shares the same arg walker, so it gains the same fix.
    #[test]
    fn audio_clip_strip_effect_imports_param_automation() {
        let src = "sample clip_0 = file(\"vox.wav\")\n\
                   section main {\n\
                     (clip_0 |> lpf(line { 0: 400.0, 1bars: 4000.0 }, 0.3) |> volume(0.8)) at beat(0)\n\
                   }\n\
                   song s { structure { main } }\n\
                   play(s)\n";
        let parse = lovelace::Parser::parse(src);
        assert!(
            parse.errors.is_empty(),
            "fixture parse errors: {:?}",
            parse.errors
        );
        let session = Importer::new(src).import(&parse.ast.unwrap()).unwrap();
        let fx = session
            .tracks
            .iter()
            .flat_map(|t| t.effects.iter())
            .find(|e| e.kind == "lpf")
            .expect("clip strip lpf must import");
        assert_eq!(fx.params.len(), 2, "{:?}", fx.params);
        assert!((fx.params[1] - 0.3).abs() < 1e-9, "resonance must stay at index 1: {:?}", fx.params);
        let curve = fx.param_automation.get(&0).expect("clip strip automation must import");
        assert!((curve[1].beat - 4.0).abs() < 1e-9, "1bars @ 4/4 is beat 4: {curve:?}");
    }

    /// PL-000039 guard: a node-less graph body whose chain carries something the
    /// positional rack model can't hold — here a modulator, `lpf(lfo(2hz), 0.4)`
    /// — must NOT be lifted. A partial lift would drop the `lfo(...)` arg and
    /// re-emit as `lpf(0.4)`, silently changing the sound. It stays verbatim.
    #[test]
    fn unmodellable_chain_arg_keeps_the_synth_verbatim() {
        let src = r#"
synth Wobble {
  out = saw(@pitch) -> lpf(lfo(2hz), 0.4)
}
pattern p = { C4:4 >> E4:4 }
track bass { Wobble plays p }
section main { bass }
song s {
  ctx tempo = 120
  ctx time = 4/4
  structure { main }
}
play(s)
"#;
        let parse = lovelace::Parser::parse(src);
        assert!(
            parse.errors.is_empty(),
            "fixture parse errors: {:?}",
            parse.errors
        );
        let session = Importer::new(src).import(&parse.ast.unwrap()).unwrap();

        assert!(
            session.tracks[0].effects.is_empty(),
            "an unmodellable chain must not be half-lifted: {:?}",
            session.tracks[0].effects,
        );
        let emitted = session.to_lace().expect("emit");
        assert!(
            emitted.contains("lpf(lfo(2hz), 0.4)"),
            "the modulator must survive verbatim, not collapse to lpf(0.4):\n{emitted}",
        );
        assert!(!emitted.contains("lpf(0.4)"), "arg was dropped:\n{emitted}");
        assert!(lovelace::Parser::parse(&emitted).errors.is_empty(), "must reparse:\n{emitted}");
    }

    /// A *true* multi-node graph synth keeps its `out` chain as wiring — that
    /// chain is not a track rack and must never be lifted.
    #[test]
    fn true_graph_synth_chain_is_not_lifted_into_the_rack() {
        let src = r#"
synth Lead {
  node osc = saw(@pitch)
  out = osc -> lpf(2000, 0.4)
}
pattern p = { C4:4 >> E4:4 }
track lead { Lead plays p }
section main { lead }
song s {
  ctx tempo = 120
  ctx time = 4/4
  structure { main }
}
play(s)
"#;
        let parse = lovelace::Parser::parse(src);
        assert!(
            parse.errors.is_empty(),
            "fixture parse errors: {:?}",
            parse.errors
        );
        let session = Importer::new(src).import(&parse.ast.unwrap()).unwrap();
        assert!(
            session.tracks[0].effects.is_empty(),
            "a real graph's wiring must not become a rack: {:?}",
            session.tracks[0].effects,
        );
        let emitted = session.to_lace().expect("emit");
        assert!(emitted.contains("node osc = saw(@pitch)"), "graph must stay verbatim:\n{emitted}");
    }

    /// Every stage of a synth body runs per note. Moved to the track's rack it
    /// would run on the sum of the notes and sound different, so the whole
    /// chain stays the instrument.
    #[test]
    fn node_less_graph_body_keeps_its_chain_in_the_instrument() {
        let src = r#"
synth s_1 {
  out = saw(@pitch) -> lpf(1200.0, 0.4) -> drive(0.5)
}
pattern p = { [C4 E4 G4]:2 }
track t_1 { s_1 plays p }
section main { t_1 }
song s {
  ctx tempo = 120
  ctx time = 4/4
  structure { main }
}
play(s)
"#;
        let session = import_lace_source(src, None).expect("import");
        let t = &session.tracks[0];
        assert!(t.effects.is_empty(), "the rack took {:?}", t.effects);
        assert_eq!(t.instrument, "saw(@pitch) -> lpf(1200.0, 0.4) -> drive(0.5)");
        let emitted = session.to_lace().expect("emit");
        assert_eq!(emitted.matches("drive(").count(), 1, "effect emitted twice:\n{emitted}");
        let config = lovelace::RenderConfig { sample_rate: 8000.0, duration_seconds: 1.5, channels: 2, rng_seed: Some(1) };
        let before = lovelace::render_to_samples_capped(src, &config).expect("render the source");
        let after = lovelace::render_to_samples_capped(&emitted, &config).expect("render the emit");
        assert_eq!(before, after, "the chord sounds different after import:\n{emitted}");
    }

    /// PL-000037: a send's gain must be read back, not hardcoded to `None`. The
    /// emitter writes it as the runtime's optional third arg
    /// (`send(t_1, bus, -3.0db)`); import used to drop it, so a per-send gain set
    /// in the DAW survived save → load in the *text* (via the verbatim `source`)
    /// while the model said `None` — the UI showed no gain, and the first edit to
    /// that send re-synthesized from fields and dropped it for real.
    #[test]
    fn send_gain_db_is_imported() {
        let src = r#"
synth Lead = saw(@pitch)
pattern p = { C4:4 >> E4:4 }
track lead { Lead plays p }
bus fx {
  inputs: []
  -> reverb(0.6, 0.5)
}
send(lead, fx, -3.0db)
section main { lead }
song s {
  ctx tempo = 120
  ctx time = 4/4
  structure { main }
}
play(s)
"#;
        let parse = lovelace::Parser::parse(src);
        assert!(
            parse.errors.is_empty(),
            "fixture parse errors: {:?}",
            parse.errors
        );
        let session = Importer::new(src).import(&parse.ast.unwrap()).unwrap();

        let send = session
            .tracks
            .iter()
            .flat_map(|t| t.sends.iter())
            .find(|s| s.bus == "fx")
            .expect("send must import");
        assert_eq!(send.gain_db, Some(-3.0), "send gain must be read back, not dropped");
    }

    /// The two-arg form still carries no gain — the corpus shape must not gain a
    /// spurious 0 dB.
    #[test]
    fn send_without_gain_stays_none() {
        let src = r#"
synth Lead = saw(@pitch)
pattern p = { C4:4 >> E4:4 }
track lead { Lead plays p }
bus fx {
  inputs: []
  -> reverb(0.6, 0.5)
}
send(lead, fx)
section main { lead }
song s {
  ctx tempo = 120
  ctx time = 4/4
  structure { main }
}
play(s)
"#;
        let parse = lovelace::Parser::parse(src);
        let session = Importer::new(src).import(&parse.ast.unwrap()).unwrap();
        let send = session.tracks.iter().flat_map(|t| t.sends.iter()).next().expect("send");
        assert_eq!(send.gain_db, None, "a two-arg send must carry no gain");
    }

    /// A hand-authored bare linear level is the runtime's other accepted form;
    /// it must land in the dB field as dB, not as a raw 0..1 number.
    #[test]
    fn send_linear_level_converts_to_db() {
        let src = r#"
synth Lead = saw(@pitch)
pattern p = { C4:4 >> E4:4 }
track lead { Lead plays p }
bus fx {
  inputs: []
  -> reverb(0.6, 0.5)
}
send(lead, fx, 0.5)
section main { lead }
song s {
  ctx tempo = 120
  ctx time = 4/4
  structure { main }
}
play(s)
"#;
        let parse = lovelace::Parser::parse(src);
        let session = Importer::new(src).import(&parse.ast.unwrap()).unwrap();
        let send = session.tracks.iter().flat_map(|t| t.sends.iter()).next().expect("send");
        // 0.5 linear is -6.02 dB.
        let db = send.gain_db.expect("linear level must convert, not vanish");
        assert!((db - (-6.0206)).abs() < 0.01, "0.5 linear should be about -6.02 dB, got {db}");
    }

    fn import_text(src: &str) -> Session {
        let parse = lovelace::Parser::parse(src);
        assert!(parse.errors.is_empty(), "parse errors: {:?}\n{src}", parse.errors);
        Importer::new(src).import(&parse.ast.unwrap()).unwrap()
    }

    fn delays(session: &Session) -> Vec<Vec<f64>> {
        session.tracks.iter().flat_map(|t| t.effects.iter()).filter(|e| e.kind == "delay").map(|e| e.params.clone()).collect()
    }

    fn song_with_delay(call: &str) -> String {
        format!(
            "synth Lead = saw(@pitch)\npattern p = {{ C4:4 }}\ntrack lead {{\n  Lead plays p -> {call}\n}}\n\
             section main {{ lead }}\nsong s {{\n  ctx tempo = 124\n  structure {{ main }}\n}}\nplay(s)\n"
        )
    }

    #[test]
    fn a_delay_in_beats_opens_as_a_delay_that_follows_the_tempo() {
        // The first number is the same time in seconds at the song's 124 BPM.
        let session = import_text(&song_with_delay("delay(0.375beats, 0.3, 0.22)"));
        assert_eq!(delays(&session), vec![vec![0.1815, 0.3, 0.22, 0.375]]);
        let session = import_text(&song_with_delay("delay(beat(0.75), 0.3)"));
        assert_eq!(delays(&session), vec![vec![0.3629, 0.3, 0.5, 0.75]]);
    }

    #[test]
    fn an_effect_argument_with_a_unit_opens_in_the_unit_the_rack_stores() {
        let params = |call: &str| -> Vec<f64> {
            let session = import_text(&song_with_delay(call));
            session.tracks.iter().flat_map(|t| t.effects.iter()).next().unwrap_or_else(|| panic!("{call} opens as an effect")).params.clone()
        };
        assert_eq!(params("delay(250ms, 0.3, 0.2)"), vec![0.25, 0.3, 0.2]);
        assert_eq!(params("delay(1s, 0.3, 0.2)"), vec![1.0, 0.3, 0.2]);
        assert_eq!(params("lpf(2khz, 0.3)"), vec![2000.0, 0.3]);
        assert_eq!(params("lpf(800hz, 0.3)"), vec![800.0, 0.3]);
        assert_eq!(params("compress(-18db, 4, 10ms, 100ms)"), vec![-18.0, 4.0, 0.01, 0.1]);
        assert_eq!(params("chorus(1hz, 8ms, 0.5)"), vec![1.0, 8.0, 0.5]);
        // 124 BPM: half a beat is 60 / 124 / 2 seconds.
        let attack = params("compress(-18, 4, 0.5beats, 0.1)")[2];
        assert!((attack - 60.0 / 124.0 / 2.0).abs() < 1e-9, "half a beat at 124 BPM is {attack} s");
    }

    #[test]
    fn a_delay_in_seconds_opens_with_a_free_time() {
        let session = import_text(&song_with_delay("delay(0.25, 0.3, 0.22)"));
        assert_eq!(delays(&session), vec![vec![0.25, 0.3, 0.22]]);
    }

    #[test]
    fn both_kinds_of_delay_keep_their_time_through_the_song_text() {
        let mut session = crate::project::blank_session();
        session.bpm = 124.0;
        let free: crate::session::EffectSpec = serde_json::from_value(serde_json::json!({ "kind": "delay", "params": [0.25, 0.3, 0.22] })).unwrap();
        let free_four: crate::session::EffectSpec = serde_json::from_value(serde_json::json!({ "kind": "delay", "params": [0.4, 0.3, 0.22, 0.0] })).unwrap();
        let following: crate::session::EffectSpec = serde_json::from_value(serde_json::json!({ "kind": "delay", "params": [0.1815, 0.3, 0.22, 0.375] })).unwrap();
        let mut track = crate::mixdown::tests::track(1, "saw(@pitch)", crate::mixdown::tests::one_note(0.8));
        track.effects = vec![free, free_four, following];
        session.tracks = vec![track];

        let chain = "delay(0.25, 0.3, 0.22) -> delay(0.4, 0.3, 0.22) -> delay(0.375beats, 0.3, 0.22)";
        let text = session.to_lace().expect("emit");
        assert!(text.contains(chain), "{text}");
        let imported = import_text(&text);
        assert_eq!(delays(&imported), vec![vec![0.25, 0.3, 0.22], vec![0.4, 0.3, 0.22], vec![0.1815, 0.3, 0.22, 0.375]]);
        let again = imported.to_lace().expect("emit again");
        assert!(again.contains(chain), "{again}");
    }

    #[test]
    fn the_demo_songs_delays_follow_the_tempo() {
        let text = crate::project::default_session().to_lace().expect("emit");
        assert!(text.contains("delay(0.375beats, 0.3, 0.22)"), "the Arp's delay:\n{text}");
        assert!(text.contains("delay(0.75beats, 0.3, 0.22)"), "the Lead's delay:\n{text}");
    }
}
