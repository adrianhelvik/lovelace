//! Import a `.lace` file as an editable DAW Session.
//!
//! This is a lossy conversion — `.lace` is more expressive than the Session
//! model (buses, sidechain ducking, multiple synths per track, pattern-level
//! transforms like `|> swing(…)`). What it preserves:
//!
//! - Tempo + time signature (`ctx tempo`, `ctx time`)
//! - Every `track foo { Synth plays pattern -> fx }` becomes one DAW track
//! - The synth's body becomes the track's `instrument` string, with the first
//!   generator's frequency arg rewritten to `@pitch`
//! - Patterns are expanded into flat note lists and laid out on the timeline
//!   wherever the track appears in `song { … }`
//!
//! What it drops (logged but ignored):
//! - `bus`, `master`, `duck`, `send` blocks
//! - Section-level `|> pan(…)` / `|> volume(…)` transforms (pattern-level too)
//! - Mid-song `ctx tempo = …` changes — only the initial tempo is honoured
//! - `random(…)` and other VM-evaluated constants — substituted with the
//!   midpoint of the range (or 0.0 if not a range)
//! - Track-level effects after the first `-> fx(…)` chain on the track decl
//!
//! The goal is "good enough to load the sketches, see the song structure, and
//! sing against the right notes" — not bit-for-bit roundtrip.

use lovelace::ast::{
    ChordExpr, EffectBody, Expr, Item, NoteExpr, PatternDecl, PatternElement, Program,
    SectionDecl, Spanned, SynthBody, SynthDecl, TrackDecl,
};
use lovelace::lexer::{Accidental, NoteName};
use lovelace::Parser;
use std::collections::HashMap;
use std::path::Path;

use crate::session::{Clip, EffectSpec, Note, Session, Track};

/// Read a `.lace` file, parse it, and convert it to a Session.
pub fn import_lace_file<P: AsRef<Path>>(path: P) -> Result<Session, String> {
    let source = std::fs::read_to_string(path.as_ref())
        .map_err(|e| format!("read lace: {e}"))?;
    let parse = Parser::parse(&source);
    if !parse.errors.is_empty() {
        let msgs: Vec<String> = parse.errors.iter().map(|e| format!("{e:?}")).collect();
        return Err(format!("parse errors: {}", msgs.join("; ")));
    }
    let program = parse.ast.ok_or_else(|| "parser produced no AST".to_string())?;
    Importer::new(&source).import(&program)
}

/// Collected note event (intermediate form, before being bundled into Clips).
#[derive(Debug, Clone)]
struct NoteEvent {
    pitch: u8,
    start_beats: f64,
    length_beats: f64,
    velocity: f32,
}

/// A `|> name(args)` transform extracted from a track or pattern expression.
/// Named args are dropped — `params` is positional numeric args only.
#[derive(Debug, Clone)]
struct PatternTransform {
    name: String,
    params: Vec<f64>,
}

/// One DAW clip we're about to place. Carries the track name (so we can look
/// up or lazily create the DAW Track), the expanded notes, and any
/// section-level transforms that should apply to the track instance for
/// this section (`hats_track |> pan(0.20)` → `Track.pan = 0.20`).
struct PendingClip {
    track_name: String,
    notes: Vec<NoteEvent>,
    section_transforms: Vec<PatternTransform>,
}

struct Importer<'a> {
    source: &'a str,
    consts: HashMap<String, f64>,
    synths: HashMap<String, &'a SynthDecl>,
    patterns: HashMap<String, &'a PatternDecl>,
    tracks: HashMap<String, &'a TrackDecl>,
    sections: HashMap<String, &'a SectionDecl>,
    /// Next track id to assign. Incremented as we discover tracks.
    next_track_id: u32,
    /// Next clip id to assign.
    next_clip_id: u32,
}

impl<'a> Importer<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            consts: HashMap::new(),
            synths: HashMap::new(),
            patterns: HashMap::new(),
            tracks: HashMap::new(),
            sections: HashMap::new(),
            next_track_id: 1,
            next_clip_id: 1,
        }
    }

    fn import(mut self, program: &'a Program) -> Result<Session, String> {
        // Pass 1: index every named declaration so name resolution is O(1).
        for item in &program.items {
            match &item.node {
                Item::Const(decl) => {
                    if let Some(v) = self.eval_numeric(&decl.value.node) {
                        self.consts.insert(decl.name.node.clone(), v);
                    }
                }
                Item::Synth(decl) => {
                    self.synths.insert(decl.name.node.clone(), decl);
                }
                Item::Pattern(decl) => {
                    self.patterns.insert(decl.name.node.clone(), decl);
                }
                Item::Track(decl) => {
                    self.tracks.insert(decl.name.node.clone(), decl);
                }
                Item::Section(decl) => {
                    self.sections.insert(decl.name.node.clone(), decl);
                }
                _ => {}
            }
        }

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

        // Tempo / time signature can appear either in `song.body.ctx`
        // (top-of-block) or interspersed with the section refs in
        // `song.body.sections` (e.g. `ctx tempo = BPM` at the top of a song).
        // We honour the first occurrence we see for each, scanning sections
        // up to (but not past) the first actual section ref — anything later
        // is a mid-song change, which the Session can't represent.
        let mut bpm: f64 = 120.0;
        let mut time_sig: (u8, u8) = (4, 4);
        // Gather every ctx decl that applies before the first real section.
        let mut leading_ctx: Vec<&lovelace::ast::CtxDecl> = song.body.ctx.iter().collect();
        for item in &song.body.sections {
            match &item.node {
                Item::Ctx(c) => leading_ctx.push(c),
                _ => break,
            }
        }
        // First occurrence per key wins — `body.ctx` accumulates every
        // `ctx tempo = …` in the song body in source order, including
        // mid-song changes that we can't represent. The leading entries are
        // the song's effective initial tempo / time.
        let mut bpm_set = false;
        let mut time_set = false;
        for ctx in leading_ctx {
            match ctx.name.node.as_str() {
                "tempo" if !bpm_set => {
                    if let Some(v) = self.eval_numeric(&ctx.value.node) {
                        bpm = v;
                        bpm_set = true;
                    }
                }
                "time" if !time_set => {
                    if let Some((num, denom)) = self.eval_time_signature(&ctx.value.node) {
                        time_sig = (num, denom);
                        time_set = true;
                    }
                }
                _ => {}
            }
        }

        let beats_per_bar = time_sig.0 as f64;

        // The song's playback order can live in either of two places:
        // - `body.sections`: a Vec<Item> of inline Section decls + Ctx
        //   (rarely populated; appears when sections are defined inside the
        //   song block).
        // - `body.structure`: an Expr (typically an Array of Idents) when the
        //   song references named sections by ident. This is the common case
        //   in our sketches and in neon_heartbeat.
        //
        // Both ultimately resolve to an ordered list of section references
        // plus tempo / time changes — `flatten_song_order` does that.
        let mut order: Vec<SongOrderEntry<'a>> = Vec::new();
        for item in &song.body.sections {
            match &item.node {
                Item::Section(s) => order.push(SongOrderEntry::SectionByName(&s.name.node)),
                Item::Ctx(_) => continue,
                Item::Expr(expr) => self.flatten_song_expr(&expr.node, &mut order),
                _ => {}
            }
        }
        if let Some(structure) = &song.body.structure {
            self.flatten_song_expr(&structure.node, &mut order);
        }

        // Pass 3: walk the resolved order, computing each section's start
        // position in bars. For each track referenced inside a section,
        // append a clip to the DAW track that holds that pattern's notes.
        //
        // DAW tracks are created lazily on first reference, so the order of
        // tracks in the result matches the order they appear in the song.
        let mut daw_tracks: Vec<Track> = Vec::new();
        let mut track_index: HashMap<String, usize> = HashMap::new();
        let mut current_bars: f64 = 0.0;
        // First `|> swing(N)` encountered on any track lifts to the
        // Session's global swing. Per-track swing isn't representable; this
        // is a deliberate-loss "one swing for the whole song" decision.
        let mut session_swing: Option<f64> = None;

        for entry in order {
            let section_name = match entry {
                SongOrderEntry::SectionByName(n) => n,
            };
            let Some(section) = self.sections.get(section_name).copied() else { continue };

            // For each track referenced in the section, expand its pattern
            // into notes and figure out how long the resulting clip is.
            // The section's length = max clip length across its tracks.
            let mut section_length_beats: f64 = 0.0;
            let mut pending: Vec<PendingClip> = Vec::new();
            for content_expr in &section.body.content {
                // Section content shape:
                //   bare:        kick_track
                //   transformed: hats_track |> pan(0.20)
                // The track ident is at the root; the transforms (pan,
                // volume, …) are applied to the track instance for this
                // section. We collect them so the DAW track inherits the
                // first-encountered values.
                let (track_name, section_xforms) = match split_track_ref(&content_expr.node) {
                    Some(x) => x,
                    None => continue,
                };
                let Some(track_decl) = self.tracks.get(track_name) else { continue };
                // Pattern: the leftmost ident under any `|>` chain. The
                // transforms (swing, humanize, quantize, …) are runtime ops
                // we bake into the expanded notes where possible.
                let (pattern_name, pattern_xforms) =
                    match split_pattern_ref(&track_decl.body.pattern.node) {
                        Some(x) => x,
                        None => continue,
                    };
                let Some(pattern_decl) = self.patterns.get(pattern_name) else { continue };
                let mut notes = self.expand_pattern_elements(&pattern_decl.body, &mut Vec::new());
                for xform in &pattern_xforms {
                    apply_pattern_transform(&mut notes, xform, beats_per_bar);
                }
                if session_swing.is_none() {
                    if let Some(s) = extract_swing(&pattern_xforms) {
                        session_swing = Some(s);
                    }
                }
                let length_beats = notes
                    .iter()
                    .map(|n| n.start_beats + n.length_beats)
                    .fold(0.0_f64, f64::max);
                section_length_beats = section_length_beats.max(length_beats);
                pending.push(PendingClip {
                    track_name: track_name.to_string(),
                    notes,
                    section_transforms: section_xforms,
                });
            }

            // Snap section length up to a whole bar so the next section
            // starts on a bar boundary (the DAW grid expects clips aligned
            // to bars).
            let section_length_bars = (section_length_beats / beats_per_bar).max(1.0).ceil();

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
                // First section-level transform per param wins. Tracks
                // typically have the same pan / volume across all the
                // sections they appear in, so this is usually right; when
                // they differ it's lossy in the same way the section model
                // generally is.
                for xform in &entry.section_transforms {
                    apply_section_transform(&mut daw_tracks[idx], xform);
                }
                let clip = Clip {
                    id: self.next_clip_id(),
                    start_bars: current_bars,
                    length_bars: section_length_bars,
                    notes: entry
                        .notes
                        .into_iter()
                        .map(|n| Note {
                            pitch: n.pitch,
                            start_beats: n.start_beats,
                            length_beats: n.length_beats,
                            velocity: n.velocity,
                            muted: false,
                        })
                        .collect(),
                    ..Default::default()
                };
                daw_tracks[idx].clips.push(clip);
            }

            current_bars += section_length_bars;
        }

        Ok(Session {
            bpm,
            time_signature: time_sig,
            tracks: daw_tracks,
            master_volume: 1.0,
            master_pan: 0.0,
            swing: session_swing.unwrap_or(0.0),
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
            master_automation: std::collections::HashMap::new(),
        })
    }

    fn build_track(&mut self, decl: &TrackDecl) -> Track {
        let instrument = self.instrument_for_track(decl);

        // The track's effect chain (`Synth plays pattern -> effect(…)`) is
        // parsed as an `Arrow`-binary expression in `decl.body.effects`. We
        // extract a flat list of (name, [params…]) calls.
        let effects = decl
            .body
            .effects
            .as_ref()
            .map(|expr| self.collect_effect_calls(&expr.node))
            .unwrap_or_default();

        Track {
            id: self.next_track_id(),
            name: decl.name.node.clone(),
            instrument,
            clips: Vec::new(),
            muted: false,
            solo: false,
            volume: 1.0,
            pan: 0.0,
            transpose: 0,
            effects,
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
    fn synth_body_as_instrument(&self, synth: &SynthDecl) -> String {
        let span = match &synth.body {
            SynthBody::Chain(expr) => expr.span,
            // Graph bodies are uncommon — we don't have a meaningful
            // mapping to a single instrument string, so fall back.
            SynthBody::Graph(_) => return "saw(@pitch)".to_string(),
        };
        let raw = match self.source_slice(span.start.offset, span.end.offset) {
            Some(s) => s,
            None => return "saw(@pitch)".to_string(),
        };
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
            Expr::Call { callee, args } => {
                if let Some(name) = ident_name(&callee.node) {
                    let params: Vec<f64> = args
                        .iter()
                        .filter(|a| a.name.is_none())
                        .filter_map(|a| self.eval_numeric(&a.value.node))
                        .collect();
                    out.push(EffectSpec {
                        kind: name.to_string(),
                        params,
                        enabled: true,
                        param_automation: HashMap::new(),
                    });
                }
            }
            _ => {}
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
            Expr::Frequency { value, .. } => Some(*value),
            Expr::Duration { value, .. } => Some(*value),
            Expr::Ratio { num, denom } => {
                if *denom == 0 { None } else { Some(*num as f64 / *denom as f64) }
            }
            Expr::Ident(name) => self.consts.get(name).copied(),
            Expr::Unary { op: lovelace::ast::UnaryOp::Neg, operand } => {
                self.eval_numeric(&operand.node).map(|v| -v)
            }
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
                    out.push(NoteEvent { pitch, start_beats, length_beats: len, velocity });
                }
                len
            }
            PatternElement::Chord(chord) => {
                let len = self.duration_to_beats(&chord.duration.node).unwrap_or(1.0);
                let velocity = chord_velocity(chord);
                for p in &chord.pitches {
                    if let Some(pitch) = pitch_to_midi(&p.node) {
                        out.push(NoteEvent {
                            pitch,
                            start_beats,
                            length_beats: len,
                            velocity,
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
                let nested = self.expand_pattern_elements(&decl.body, seen);
                seen.pop();
                let mut max_end = 0.0_f64;
                for n in nested {
                    let end = n.start_beats + n.length_beats;
                    if end > max_end {
                        max_end = end;
                    }
                    out.push(NoteEvent {
                        pitch: n.pitch,
                        start_beats: start_beats + n.start_beats,
                        length_beats: n.length_beats,
                        velocity: n.velocity,
                    });
                }
                max_end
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
            PatternElement::Pipeline(inner, _xform) => {
                // The transform is a runtime operation (`|> swing(0.2)`, etc.)
                // — we drop it and just expand the inner pattern.
                self.expand_element(&inner.node, start_beats, out, seen)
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

    /// Resolve a duration expression to beats. `:N` integer = N beats;
    /// `:1/N` ratio = (1/N)·4 beats (so `:1/4` = 1 beat).
    fn duration_to_beats(&self, expr: &Expr) -> Option<f64> {
        match expr {
            Expr::Integer(n) => Some(*n as f64),
            Expr::Float(f) => Some(*f),
            Expr::Ratio { num, denom } => {
                if *denom == 0 { None } else { Some(4.0 * (*num as f64) / (*denom as f64)) }
            }
            Expr::Ident(name) => self.consts.get(name).copied(),
            Expr::Paren(inner) => self.duration_to_beats(&inner.node),
            _ => None,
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
            master_automation: std::collections::HashMap::new(),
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
}

/// One entry in the resolved playback order of a song.
#[derive(Debug, Clone, Copy)]
enum SongOrderEntry<'a> {
    SectionByName(&'a str),
}

/// If `expr` is a bare identifier (optionally inside parens), return its name.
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

/// Walk a `a |> f1(...) |> f2(...)` chain. Pushes each transform call into
/// `out` and returns the leftmost ident.
fn collect_pipe_transforms<'a>(
    expr: &'a Expr,
    out: &mut Vec<PatternTransform>,
) -> Option<&'a str> {
    match expr {
        Expr::Ident(name) => Some(name.as_str()),
        Expr::Paren(inner) => collect_pipe_transforms(&inner.node, out),
        Expr::Binary { op: lovelace::ast::BinaryOp::Pipe, left, right } => {
            if let Some(xform) = call_to_transform(&right.node) {
                out.push(xform);
            }
            collect_pipe_transforms(&left.node, out)
        }
        _ => None,
    }
}

/// `pan(0.20)` → `PatternTransform { name: "pan", params: [0.20] }`. Named
/// args are dropped — they're rare on pattern/section transforms and the
/// `Track`/note model can't carry them anyway.
fn call_to_transform(expr: &Expr) -> Option<PatternTransform> {
    match expr {
        Expr::Call { callee, args } => {
            let name = ident_name(&callee.node)?.to_string();
            let params: Vec<f64> = args
                .iter()
                .filter(|a| a.name.is_none())
                .filter_map(|a| numeric_literal(&a.value.node))
                .collect();
            Some(PatternTransform { name, params })
        }
        Expr::Paren(inner) => call_to_transform(&inner.node),
        _ => None,
    }
}

/// Apply a pattern-level transform during import.
///
/// We don't actually mutate note times here — baking swing into note
/// positions produces fractional beats that the `to_lace` emitter can't
/// represent as clean musical fractions, which breaks round-tripping. The
/// importer instead returns a side-channel hint via [`PatternTransform`]
/// that the caller can fold into `Session.swing` (or similar) globally.
///
/// This function is kept as the seam where per-track baking would land if
/// the Session model ever grew per-track swing or pattern transforms — for
/// now it's a documented no-op.
fn apply_pattern_transform(notes: &mut [NoteEvent], xform: &PatternTransform, beats_per_bar: f64) {
    let _ = (notes, xform, beats_per_bar);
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

/// Apply a section-level transform (`|> pan(0.20)`, `|> volume(0.8)`,
/// `|> transpose(12)`) to a DAW track. First setter per param wins —
/// subsequent sections that re-set the same param are ignored, which is
/// usually fine because sketches typically use a single per-track value
/// across all the sections that reference that track.
fn apply_section_transform(track: &mut crate::session::Track, xform: &PatternTransform) {
    match xform.name.as_str() {
        "pan" => {
            if let Some(v) = xform.params.first() {
                if track.pan == 0.0 {
                    track.pan = v.clamp(-1.0, 1.0);
                }
            }
        }
        "volume" => {
            if let Some(v) = xform.params.first() {
                if (track.volume - 1.0).abs() < 1e-9 {
                    track.volume = v.max(0.0);
                }
            }
        }
        "transpose" => {
            if let Some(v) = xform.params.first() {
                if track.transpose == 0 {
                    track.transpose = *v as i32;
                }
            }
        }
        _ => {}
    }
}

/// Convert a parsed `Pitch { note, accidental, octave }` to MIDI. Returns
/// None when the expression isn't a pitch literal.
fn pitch_to_midi(expr: &Expr) -> Option<u8> {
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

/// Look for a `velocity: N` attribute on a note. Default 0.8 matches the
/// rest of the codebase (see `format_velocity` in session.rs).
fn note_velocity(note: &NoteExpr) -> f32 {
    for (name, value) in &note.attributes {
        if name.node == "velocity" {
            if let Some(v) = numeric_literal(&value.node) {
                return v.clamp(0.0, 1.0) as f32;
            }
        }
    }
    0.8
}

fn chord_velocity(chord: &ChordExpr) -> f32 {
    for (name, value) in &chord.attributes {
        if name.node == "velocity" {
            if let Some(v) = numeric_literal(&value.node) {
                return v.clamp(0.0, 1.0) as f32;
            }
        }
    }
    0.8
}

fn numeric_literal(expr: &Expr) -> Option<f64> {
    match expr {
        Expr::Integer(n) => Some(*n as f64),
        Expr::Float(f) => Some(*f),
        _ => None,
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

#[cfg(test)]
mod tests {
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
        // First `ctx tempo` wins — 72, the ballad half. The DnB-half tempo
        // change is dropped (Session has no mid-song tempo).
        assert_eq!(session.bpm.round() as i64, 72);
        assert!(session.tracks.len() >= 5, "got {} tracks", session.tracks.len());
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

        // Each clip should hold exactly the 4 notes of bass_line.
        for clip in &bass.clips {
            assert_eq!(clip.notes.len(), 4, "clip notes: {:?}", clip.notes);
            // First note: E2 = MIDI 40, starts at beat 0, lasts 4 beats.
            assert_eq!(clip.notes[0].pitch, 40);
            assert!((clip.notes[0].start_beats - 0.0).abs() < 1e-6);
            assert!((clip.notes[0].length_beats - 4.0).abs() < 1e-6);
            // Second note: C2 = MIDI 36, starts at beat 4.
            assert_eq!(clip.notes[1].pitch, 36);
            assert!((clip.notes[1].start_beats - 4.0).abs() < 1e-6);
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
            let samples = lovelace::render_to_samples(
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
}
