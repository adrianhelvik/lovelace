//! The identifiers the song text gives tracks, synths, patterns and buses.
//!
//! The writer ([`crate::session::Session`]'s `emit`) has two tables. The
//! machine table writes `t_<id>`, `s_<id>`, `p_<id>` and `phrase_lane_<id>`.
//! Playback, the bounce and the stems read those by track id, and they do not
//! change when a person renames a track. The readable table derives every
//! identifier from the name a person typed, so the text a person or an agent
//! reads says `track kick { kick_sound plays kick_notes }`. When the
//! identifier cannot give the name back, the declaration carries the name as a
//! string: `track lead_vocal "Lead Vocal" { … }`.
//!
//! In the readable table, identifiers follow these shapes:
//!
//! - a track: its name made legal, such as `lead_vocal`.
//! - a track's part in one section of a song with a different mix per
//!   section: `<track>_seg<n>`, always with the name string. The reader folds
//!   the parts back into one track (see `lace_import`). A tempo change does
//!   not split a track. It is one `tempo 98 at bar(8)` line.
//! - the synth a track plays: `<track>_sound`.
//! - the notes a track plays: `<track>_notes`. When a track has more than one
//!   clip of its own, the next ones are `<track>_notes_2`, `<track>_notes_3`
//!   and so on. A pattern of that shape, placed by that track, is a clip's own
//!   notes. Any other pattern is a phrase that clips share (see
//!   [`is_clip_notes`]).
//! - the bus a track plays through when a duck or a phrase needs it:
//!   `<track>_bus`.
//!
//! A track's identifier never ends in `_v<n>` or `_seg<n>`, so a section part
//! can never take the identifier of another track. Neither can `<track>_v<n>`,
//! which the reader folds back into one track when a text writes a chord track
//! as one track per voice.

use std::collections::{HashMap, HashSet};

use crate::session::{PreservedKind, Session};

/// The identifiers one emit of a session uses.
pub(crate) struct Idents {
    /// Whether the text is for people (`true`) or for playback (`false`).
    readable: bool,
    /// The readable identifiers. The machine text uses them only to find a
    /// track that a bus, send or duck refers to by its readable identifier.
    table: ReadableIdents,
}

impl Idents {
    pub(crate) fn machine(session: &Session) -> Self {
        Self { readable: false, table: ReadableIdents::new(session, session) }
    }

    /// The readable identifiers for `session`. When `session` is the playback
    /// form of `original`, with extra tracks for phrases that play other
    /// instruments, the tracks of `original` get their identifiers first, so
    /// the extra tracks never change them.
    pub(crate) fn readable(session: &Session, original: &Session) -> Self {
        Self { readable: true, table: ReadableIdents::new(session, original) }
    }

    pub(crate) fn machine_with(session: &Session, original: &Session) -> Self {
        Self { readable: false, table: ReadableIdents::new(session, original) }
    }

    /// Whether the text is for people and agents to read, not for playback.
    pub(crate) fn for_people(&self) -> bool {
        self.readable
    }

    /// The identifier of a track that the text declares as one `track`.
    pub(crate) fn track(&self, id: u32) -> String {
        if self.readable {
            if let Some(base) = self.table.tracks.get(&id) {
                return base.clone();
            }
        }
        format!("t_{id}")
    }

    /// The pattern of a track's own notes.
    pub(crate) fn notes(&self, id: u32) -> String {
        if self.readable {
            if let Some(notes) = self.table.notes.get(&id) {
                return notes.clone();
            }
        }
        format!("p_{id}")
    }

    /// The pattern of the clip `index` (from 0, in the order the clips start)
    /// among the clips of track `id` that have notes of their own.
    pub(crate) fn clip_notes(&self, id: u32, index: usize) -> String {
        if index > 0 {
            if let Some(name) = self.table.extra_notes.get(&id).and_then(|names| names.get(index - 1)) {
                return name.clone();
            }
            return format!("{}_{}", self.notes(id), index + 1);
        }
        self.notes(id)
    }

    /// A track's part in section part `part` of a song that is written as one
    /// section per tempo or per-section mix.
    pub(crate) fn part_track(&self, part: usize, id: u32) -> String {
        if self.readable && self.table.tracks.contains_key(&id) {
            return format!("{}_seg{part}", self.track(id));
        }
        format!("seg{part}_t_{id}")
    }

    /// The pattern for [`Idents::part_track`].
    pub(crate) fn part_notes(&self, part: usize, id: u32) -> String {
        if self.readable {
            if let Some(notes) = self.table.notes.get(&id) {
                return format!("{notes}_seg{part}");
            }
        }
        format!("seg{part}_p_{id}")
    }

    /// The synth a track plays when it keeps no synth name of its own.
    pub(crate) fn synth(&self, id: u32) -> String {
        if self.readable {
            if let Some(sound) = self.table.sounds.get(&id) {
                return sound.clone();
            }
        }
        format!("s_{id}")
    }

    /// The bus that carries a track's effects, in the readable text. `None`
    /// keeps the machine name, `phrase_lane_<id>`.
    pub(crate) fn track_bus(&self, id: u32) -> Option<String> {
        self.readable.then(|| self.table.buses.get(&id).cloned()).flatten()
    }

    /// The identifier of a shared pattern (a phrase). `kept` is the pattern's
    /// own identifier from the text it was read from, when the machine text
    /// can keep it.
    pub(crate) fn phrase(&self, pattern_id: u32, kept: Option<&str>) -> String {
        if self.readable {
            if let Some(ident) = self.table.phrases.get(&pattern_id) {
                return ident.clone();
            }
        }
        kept.map(str::to_string).unwrap_or_else(|| format!("pat_{pattern_id}"))
    }

    /// The text after `track` for a track declared once: the identifier, and
    /// the name as a string when the identifier cannot give it back.
    pub(crate) fn track_head(&self, id: u32, ident: &str) -> String {
        match self.track_name(id) {
            Some(name) if self.readable && name != ident => format!("{ident} {}", quote(name)),
            _ => ident.to_string(),
        }
    }

    /// The text after `track` for one section part of a track. It always
    /// carries the name, which marks the declaration as a part of that one
    /// track.
    pub(crate) fn track_part_head(&self, id: u32, ident: &str) -> String {
        match self.track_name(id) {
            Some(name) if self.readable => format!("{ident} {}", quote(name)),
            _ => ident.to_string(),
        }
    }

    /// The text after `pattern` for a shared pattern.
    pub(crate) fn phrase_head(&self, pattern_id: u32, ident: &str) -> String {
        match self.table.phrase_names.get(&pattern_id) {
            Some(name) if self.readable && name != ident => format!("{ident} {}", quote(name)),
            _ => ident.to_string(),
        }
    }

    /// The identifier and name string of a section of a song that is written
    /// as one section per part.
    pub(crate) fn group_head(&self, id: u32, name: &str) -> Option<String> {
        let ident = self.group(id)?;
        Some(if name != ident { format!("{ident} {}", quote(name)) } else { ident.to_string() })
    }

    /// The text after `bus`: the identifier, and in the text for people the
    /// name as a string when the identifier cannot give it back.
    pub(crate) fn bus_head(&self, name: &str) -> String {
        let ident = bus_ident(name);
        if self.readable && ident != name { format!("{ident} {}", quote(name)) } else { ident }
    }

    pub(crate) fn section_head(&self, ident: &str, name: &str) -> String {
        if self.readable && name != ident {
            format!("{ident} {}", quote(name))
        } else {
            ident.to_string()
        }
    }

    /// The identifier for an authored section, from its name.
    pub(crate) fn section_ident(&self, name: &str) -> String {
        if self.readable { legal(slug(name), "section") } else { crate::session::sanitize_section_ident(name) }
    }

    /// Whether `name`, as a duck or a routing statement writes it, means the
    /// track `id` called `track_name`.
    pub(crate) fn refers_to_track(&self, name: &str, id: u32, track_name: &str) -> bool {
        name == format!("t_{id}")
            || name == track_name
            || self.table.tracks.get(&id).is_some_and(|ident| ident == name)
    }

    /// The identifier of the group (a folder track) `id` in the text for
    /// people. `None` in the playback text, which has no groups.
    pub(crate) fn group(&self, id: u32) -> Option<&str> {
        if !self.readable {
            return None;
        }
        self.table.groups.get(&id).map(String::as_str)
    }

    /// The readable identifier of track `id`, in either table.
    pub(crate) fn readable_track(&self, id: u32) -> Option<&str> {
        self.table.tracks.get(&id).map(String::as_str)
    }

    fn track_name(&self, id: u32) -> Option<&str> {
        self.table.names.get(&id).map(String::as_str)
    }
}

/// The readable identifier of every track, synth, pattern and track bus.
pub(crate) struct ReadableIdents {
    tracks: HashMap<u32, String>,
    names: HashMap<u32, String>,
    sounds: HashMap<u32, String>,
    notes: HashMap<u32, String>,
    buses: HashMap<u32, String>,
    phrases: HashMap<u32, String>,
    phrase_names: HashMap<u32, String>,
    groups: HashMap<u32, String>,
    /// The patterns of a track's own clips after the first: `<track>_notes_2` …
    extra_notes: HashMap<u32, Vec<String>>,
}

/// Identifiers in use. Tracks and patterns have separate name spaces in the
/// language: a track and a pattern can share a name. A synth shares its name
/// space with both, and with the functions the language has built in.
struct Taken {
    tracks: HashSet<String>,
    patterns: HashSet<String>,
    /// Built-in functions. Only a synth may not take one of these names.
    builtins: &'static HashSet<String>,
}

impl Default for Taken {
    fn default() -> Self {
        Self { tracks: HashSet::new(), patterns: HashSet::new(), builtins: builtin_names() }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Space {
    Track,
    Pattern,
    Synth,
}

impl Taken {
    fn is_free(&self, space: Space, ident: &str) -> bool {
        match space {
            Space::Track => !self.tracks.contains(ident),
            Space::Pattern => !self.patterns.contains(ident),
            Space::Synth => {
                !self.tracks.contains(ident) && !self.patterns.contains(ident) && !self.builtins.contains(ident)
            }
        }
    }

    fn take(&mut self, space: Space, ident: &str) {
        match space {
            Space::Track => {
                self.tracks.insert(ident.to_string());
            }
            Space::Pattern => {
                self.patterns.insert(ident.to_string());
            }
            Space::Synth => {
                self.tracks.insert(ident.to_string());
                self.patterns.insert(ident.to_string());
            }
        }
    }

    /// Takes `wanted` in `space`, or `wanted_2`, `wanted_3` … when it is in use
    /// or has the shape of a voice or a section part.
    fn claim(&mut self, space: Space, wanted: &str) -> String {
        let fits = |taken: &Self, ident: &str| taken.is_free(space, ident) && !ends_like_a_part(ident);
        self.claim_where(space, wanted, fits)
    }

    /// Takes a name the text it came from gave, or `wanted_2` … when it is
    /// in use.
    fn claim_kept(&mut self, space: Space, wanted: &str) -> String {
        self.claim_where(space, wanted, |taken: &Self, ident: &str| taken.is_free(space, ident))
    }

    fn claim_where(&mut self, space: Space, wanted: &str, fits: impl Fn(&Self, &str) -> bool) -> String {
        let mut ident = wanted.to_string();
        let mut n = 2;
        while !fits(self, &ident) {
            ident = format!("{wanted}_{n}");
            n += 1;
        }
        self.take(space, &ident);
        ident
    }

    /// Takes a track identifier. Its voices (`_v<n>`) and section parts
    /// (`_seg<n>`) must not be in use either, so a voice keeps the shape the
    /// reader folds.
    fn claim_track(&mut self, wanted: &str) -> String {
        let mut ident = wanted.to_string();
        let mut n = 2;
        while !self.is_free(Space::Track, &ident) || self.has_part_of(&ident) || ends_like_a_part(&ident) {
            ident = format!("{wanted}_{n}");
            n += 1;
        }
        self.take(Space::Track, &ident);
        ident
    }

    fn has_part_of(&self, base: &str) -> bool {
        self.tracks.iter().any(|ident| {
            ident.strip_prefix(base).and_then(|rest| rest.strip_prefix('_')).is_some_and(is_part_suffix)
        })
    }
}

/// The track a voice (`pad_v1`) or a section part (`pad_seg2`, `pad_seg2_v1`)
/// of the readable text belongs to (`pad`). `None` for any other identifier.
pub(crate) fn part_base(ident: &str) -> Option<&str> {
    ident
        .match_indices('_')
        .map(|(i, _)| i)
        .find(|&i| i > 0 && is_part_suffix(&ident[i + 1..]))
        .map(|i| &ident[..i])
}

/// Whether `pattern`, placed as a clip by the track `track`, is that clip's
/// own notes: `<track>_notes`, `<track>_notes_2`, `<track>_notes_2_2` … Any
/// other pattern is a phrase that clips share.
pub(crate) fn is_clip_notes(track: &str, pattern: &str) -> bool {
    let Some(rest) = pattern.strip_prefix(track).and_then(|r| r.strip_prefix("_notes")) else { return false };
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    rest.is_empty() || rest.strip_prefix('_').is_some_and(|rest| rest.split('_').all(digits))
}

/// The track a voice of the playback text (`t_3_1`) belongs to (`t_3`).
/// `None` for any other identifier.
pub(crate) fn machine_voice_base(ident: &str) -> Option<&str> {
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let (base, voice) = ident.rsplit_once('_')?;
    (base.strip_prefix("t_").is_some_and(digits) && digits(voice)).then_some(base)
}

/// Whether `rest` (what follows `<base>_`) is `v<n>`, `seg<n>` or
/// `seg<n>_v<n>`.
fn is_part_suffix(rest: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    if let Some(n) = rest.strip_prefix('v') {
        return digits(n);
    }
    if let Some(after) = rest.strip_prefix("seg") {
        return match after.split_once("_v") {
            Some((part, voice)) => digits(part) && digits(voice),
            None => digits(after),
        };
    }
    false
}

/// Whether `ident` ends in `_v<n>` or `_seg<n>`, the shapes of a voice and of
/// a section part.
fn ends_like_a_part(ident: &str) -> bool {
    let Some((_, last)) = ident.rsplit_once('_') else { return false };
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    last.strip_prefix('v').is_some_and(digits) || last.strip_prefix("seg").is_some_and(digits)
}

impl ReadableIdents {
    fn new(session: &Session, original: &Session) -> Self {
        let mut taken = Taken::default();
        for name in reserved_names(session) {
            taken.take(Space::Synth, &name);
        }
        // Names a hand-written song gave its synths and patterns stay.
        for track in session.tracks.iter().filter(|t| !t.is_group) {
            if let Some(name) = track.source_synth.as_deref() {
                taken.take(Space::Synth, name);
            }
        }
        for bus in &session.buses {
            taken.take(Space::Track, &bus_ident(&bus.name));
        }

        let mut table = Self {
            tracks: HashMap::new(),
            names: HashMap::new(),
            sounds: HashMap::new(),
            notes: HashMap::new(),
            buses: HashMap::new(),
            phrases: HashMap::new(),
            phrase_names: HashMap::new(),
            groups: HashMap::new(),
            extra_notes: HashMap::new(),
        };
        // Groups have a name space of their own.
        let mut group_idents: HashSet<String> = HashSet::new();
        for group in session.tracks.iter().filter(|t| t.is_group) {
            let wanted = legal(slug(&group.name), "group");
            let mut ident = wanted.clone();
            let mut n = 2;
            while !group_idents.insert(ident.clone()) {
                ident = format!("{wanted}_{n}");
                n += 1;
            }
            table.groups.insert(group.id, ident);
        }
        let original_ids: HashSet<u32> = original.tracks.iter().map(|t| t.id).collect();
        let tracks = session.tracks.iter().filter(|t| !t.is_group);
        let (first, extra): (Vec<_>, Vec<_>) = tracks.partition(|t| original_ids.contains(&t.id));
        for track in first.iter().chain(extra.iter()) {
            let ident = taken.claim_track(&track_ident(&track.name));
            table.tracks.insert(track.id, ident);
            table.names.insert(track.id, track.name.clone());
        }
        for track in first.iter().chain(extra.iter()) {
            let base = table.tracks[&track.id].clone();
            table.sounds.insert(track.id, taken.claim(Space::Synth, &format!("{base}_sound")));
        }
        // Shared patterns keep a name a person gave them, then the name from
        // the text they came from, before the notes of single tracks.
        // A phrase never takes the shape of a clip's own notes, which the
        // reader would read as notes of that clip alone.
        let track_idents: Vec<String> = table.tracks.values().cloned().collect();
        let not_clip_notes = |ident: String| match track_idents.iter().any(|track| is_clip_notes(track, &ident)) {
            true => format!("phrase_{ident}"),
            false => ident,
        };
        for pattern in &session.patterns {
            let ident = match (pattern.name.as_deref(), pattern.source_name.as_deref()) {
                (Some(name), _) if !name.trim().is_empty() => {
                    taken.claim(Space::Pattern, &not_clip_notes(pattern_ident(name)))
                }
                (_, Some(kept)) => taken.claim_kept(Space::Pattern, &not_clip_notes(kept.to_string())),
                _ => taken.claim(Space::Pattern, &format!("phrase_{}", pattern.id)),
            };
            table.phrases.insert(pattern.id, ident);
            if let Some(name) = pattern.name.as_deref() {
                table.phrase_names.insert(pattern.id, name.to_string());
            }
        }
        for track in first.iter().chain(extra.iter()) {
            let base = table.tracks[&track.id].clone();
            table.notes.insert(track.id, taken.claim(Space::Pattern, &format!("{base}_notes")));
            table.buses.insert(track.id, taken.claim(Space::Track, &format!("{base}_bus")));
        }
        for track in first.iter().chain(extra.iter()) {
            let own = track.clips.iter().filter(|c| c.audio.is_none() && c.pattern_id.is_none()).count();
            let notes = table.notes[&track.id].clone();
            let names = (2..=own).map(|k| taken.claim(Space::Pattern, &format!("{notes}_{k}"))).collect();
            table.extra_notes.insert(track.id, names);
        }
        table
    }
}

/// Every name the text declares that the table does not make: keywords, the
/// tempo constant, the song and the main section, the declarations kept as
/// they were written, and the identifiers the writer makes for samples,
/// gaps, the metronome and silence.
fn reserved_names(session: &Session) -> Vec<String> {
    let mut names: Vec<String> = KEYWORDS.iter().map(|k| k.to_string()).collect();
    names.extend(["BPM", "main", "daw_session", "s_metro", "p_metro", "t_metro", "s_silent", "p_silent", "t_silent"].map(String::from));
    if let Some(song) = &session.preserved.song_name {
        names.push(song.clone());
    }
    for graph in &session.graph_synths {
        names.push(graph.name.clone());
    }
    for region in &session.preserved.regions {
        if let Some(label) = &region.label {
            names.push(label.clone());
        }
        if region.kind != PreservedKind::Master {
            names.extend(declared_names(&region.source));
        }
    }
    names
}

/// The names the top-level declarations of `source` declare.
fn declared_names(source: &str) -> Vec<String> {
    use lovelace::ast::Item;
    let Some(program) = lovelace::Parser::parse(source).ast else { return Vec::new() };
    program
        .items
        .iter()
        .filter_map(|item| match &item.node {
            Item::Const(d) => Some(d.name.node.clone()),
            Item::Let(d) => Some(d.name.node.clone()),
            Item::Fn(d) => Some(d.name.node.clone()),
            Item::Synth(d) => Some(d.name.node.clone()),
            Item::Pattern(d) => Some(d.name.node.clone()),
            Item::Drums(d) => Some(d.name.node.clone()),
            Item::Track(d) => Some(d.name.node.clone()),
            Item::Bus(d) => Some(d.name.node.clone()),
            Item::Section(d) => Some(d.name.node.clone()),
            Item::Sample(d) => Some(d.name.node.clone()),
            Item::Instrument(d) => Some(d.name.node.clone()),
            Item::Effect(d) => Some(d.name.node.clone()),
            Item::Audio(d) => Some(d.name.node.clone()),
            _ => None,
        })
        .collect()
}

const KEYWORDS: &[&str] = &[
    "fn", "let", "var", "const", "ctx", "type", "match", "if", "else", "for", "while", "in", "return",
    "break", "continue", "import", "export", "from", "as", "synth", "instrument", "effect", "track",
    "pattern", "drums", "section", "song", "piece", "layer", "bus", "master", "node", "mod", "audio",
    "sample", "duck", "true", "false", "none", "and", "or", "not", "with", "at", "plays", "over", "out",
];

fn builtin_names() -> &'static HashSet<String> {
    static NAMES: std::sync::OnceLock<HashSet<String>> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| {
        let resolver = lovelace::hir::resolve::ResolveCtx::new();
        // The resolver does not list every effect the DAW writes, so add the
        // effect catalogue and the stages the writer adds itself.
        let catalogue: serde_json::Value =
            serde_json::from_str(include_str!("../../src/effectCatalog.json")).expect("effectCatalog.json is valid");
        let mut names: HashSet<String> = ["fader", "lpf_env", "route_sample", "modulate", "blend", "off"].iter().map(|s| s.to_string()).collect();
        names.extend(catalogue.as_array().into_iter().flatten().filter_map(|e| e["kind"].as_str().map(str::to_string)));
        for candidate in CANDIDATE_BUILTINS {
            if resolver.is_builtin(candidate) {
                names.insert(candidate.to_string());
            }
        }
        names
    })
}

/// Names that might be built in. [`builtin_names`] keeps the ones the
/// language's resolver knows.
const CANDIDATE_BUILTINS: &[&str] = &[
    "saw", "sine", "square", "triangle", "tri", "glottal", "pluck", "noise", "wavetable", "wavetable_mod",
    "wavetable_file", "morph_env", "morph_vel", "supersaw", "lpf", "lpf_mod", "hpf", "hpf_mod", "bpf",
    "bpf_mod", "svf", "comb", "ladder", "amp", "adsr", "ar", "lfo", "ramp", "seq", "reverb", "reverb_mod",
    "delay", "delay_mod", "compress", "compressor", "gate", "drive", "drive_mod", "chorus", "tremolo",
    "vibrato", "doubler", "bitcrush", "saturate", "exciter", "deess", "transient", "eq", "eq_peak",
    "equalizer", "tilt", "limit", "flanger", "phaser", "wavefold", "stutter", "formant", "formant_mod",
    "band_split", "band_merge", "fm", "duck", "file", "stretch", "pitch", "vocal", "sin", "cos", "tan",
    "sqrt", "abs", "floor", "ceil", "round", "min", "max", "pow", "clamp", "lerp", "asin", "acos", "atan",
    "atan2", "log", "log2", "log10", "exp", "sign", "fract", "trunc", "random", "randomInt",
    "randomChoice", "seed", "len", "push", "pop", "concat", "slice", "rev", "map", "filter", "reduce",
    "reverse", "sort", "flat", "first", "last", "find", "zip", "index_of", "split", "join", "trim",
    "upper", "lower", "starts_with", "ends_with", "contains", "keys", "values", "object_merge",
    "to_string", "parse_int", "parse_float", "type_of", "range", "transpose", "humanize", "swing",
    "quantize", "volume", "pan", "fade_in", "fade_out", "mix", "send", "create_bus", "silence",
    "pitch_shift", "drums", "kick", "snare", "clap", "hat", "tom", "crash", "ride", "drum_kit", "kit", "pad", "beat", "bar", "ms",
    "s", "hz", "db", "play", "print", "dbg",
];

/// A name made into a legal identifier: lower case, with every run of other
/// characters made one `_`. It keeps letters outside ASCII, which the
/// language allows. It is empty when the name has no letter or digit.
pub(crate) fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    out.trim_end_matches('_').to_string()
}

/// The identifier a track's name asks for, before it is made distinct.
fn track_ident(name: &str) -> String {
    legal(slug(name), "track")
}

/// The identifier a shared pattern's name asks for.
fn pattern_ident(name: &str) -> String {
    legal(slug(name), "phrase")
}

/// Makes a slug into an identifier that lexes as one identifier: `kind`
/// stands in for an empty name and goes before a name that starts with a
/// digit. It goes after a keyword, and after a name of one letter, which the
/// language reads as a note or a rest.
fn legal(mut ident: String, kind: &str) -> String {
    if ident.is_empty() {
        return format!("untitled_{kind}");
    }
    if ident.starts_with(|c: char| c.is_ascii_digit()) {
        ident = format!("{kind}_{ident}");
    }
    if ident.chars().count() == 1 || KEYWORDS.contains(&ident.as_str()) {
        ident = format!("{ident}_{kind}");
    }
    while !lexes_as_one_ident(&ident) {
        ident.push('_');
    }
    ident
}

fn lexes_as_one_ident(ident: &str) -> bool {
    let tokens = lovelace::Lexer::new(ident).tokenize();
    let kinds: Vec<_> = tokens.iter().map(|t| &t.kind).filter(|k| !matches!(k, lovelace::TokenKind::Eof)).collect();
    matches!(kinds.as_slice(), [lovelace::TokenKind::Ident(name)] if name == ident)
}

/// The identifier of the bus called `name`: the name itself when it is an
/// identifier, else the name made into one (`"Drum Bus"` gives `drum_bus`).
/// Both texts use it, so a send, a duck and the master mix reach the bus.
pub(crate) fn bus_ident(name: &str) -> String {
    if lexes_as_one_ident(name) && !KEYWORDS.contains(&name) {
        name.to_string()
    } else {
        legal(slug(name), "bus")
    }
}

/// A name as a string literal of the song text.
pub(crate) fn quote(name: &str) -> String {
    let mut out = String::from("\"");
    for c in name.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_becomes_a_lower_case_identifier() {
        assert_eq!(track_ident("Kick"), "kick");
        assert_eq!(track_ident("Lead Vocal"), "lead_vocal");
        assert_eq!(track_ident("  Lead -- Vocal!! "), "lead_vocal");
        assert_eq!(track_ident("æøå"), "æøå");
    }

    #[test]
    fn a_name_that_is_not_an_identifier_still_gives_one() {
        assert_eq!(track_ident("808"), "track_808");
        assert_eq!(track_ident(""), "untitled_track");
        assert_eq!(track_ident("🎸"), "untitled_track");
        assert_eq!(track_ident("track"), "track_track");
        assert_eq!(track_ident("Drums"), "drums_track");
        assert_eq!(track_ident("A"), "a_track");
        for ident in ["track_808", "untitled_track", "track_track", "a_track", "æøå"] {
            assert!(lexes_as_one_ident(ident), "{ident}");
        }
    }

    #[test]
    fn a_voice_or_section_part_shape_is_never_a_track_identifier() {
        let mut taken = Taken::default();
        assert_eq!(taken.claim_track("pad_v0"), "pad_v0_2");
        assert_eq!(taken.claim_track("pad_seg1"), "pad_seg1_2");
        assert_eq!(taken.claim_track("pad"), "pad");
        assert_eq!(taken.claim_track("pad"), "pad_2");
    }

    #[test]
    fn a_track_does_not_take_a_name_whose_voices_are_in_use() {
        let mut taken = Taken::default();
        taken.take(Space::Track, "pad_v1");
        assert_eq!(taken.claim_track("pad"), "pad_2");
    }

    #[test]
    fn a_name_string_escapes_quotes_and_backslashes() {
        assert_eq!(quote(r#"Say "hi" \o/"#), r#""Say \"hi\" \\o/""#);
    }
}

#[cfg(test)]
pub(crate) mod round_trip {
    use crate::lace_import::import_lace_source;
    use crate::project::{base_track, clip, default_session, fx, note};
    use crate::session::{Bus, Duck, Send, Session, Track};

    fn read(text: &str) -> Session {
        import_lace_source(text, None).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    fn sorted(mut names: Vec<String>) -> Vec<String> {
        names.sort();
        names
    }

    fn track_names(session: &Session) -> Vec<String> {
        sorted(session.tracks.iter().filter(|t| !t.is_group).map(|t| t.name.clone()).collect())
    }

    fn render(text: &str, seconds: f64) -> Vec<f32> {
        let config = lovelace::RenderConfig { sample_rate: 8000.0, duration_seconds: seconds, channels: 2, rng_seed: Some(7) };
        lovelace::render_to_samples_capped(text, &config).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    /// Both texts of `session` render to the same samples.
    fn assert_same_sound(session: &Session, seconds: f64) {
        let machine = session.to_lace().expect("the machine text");
        let readable = session.to_song_text().expect("the readable text");
        assert_ne!(machine, readable, "the readable text uses other identifiers");
        let (a, b) = (render(&machine, seconds), render(&readable, seconds));
        assert!(a.iter().any(|x| x.abs() > 1e-3), "the song is silent");
        assert_eq!(a.len(), b.len());
        let worst = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
        assert!(worst == 0.0, "the texts differ by up to {worst}\n--- machine ---\n{machine}\n--- readable ---\n{readable}");
    }

    fn melodic(id: u32, name: &str, notes: Vec<crate::session::Note>) -> Track {
        let mut track = base_track(id, name, "saw(@pitch) -> adsr(0.01, 0.1, 0.6, 0.1)");
        track.clips = vec![clip(id * 10, 0.0, 1.0, false, notes)];
        track
    }

    fn chord(at: f64) -> Vec<crate::session::Note> {
        vec![note(60, at, 2.0, 0.8), note(64, at, 2.0, 0.8), note(67, at, 2.0, 0.8)]
    }

    /// A kit whose kick pad ducks a tone, a send to a bus with a reverb, a
    /// chord track and two tracks called "Pad".
    pub(super) fn routed_song() -> Session {
        let mut song = crate::pad_duck::tests::kit_duck_song(Some(36));
        let mut pad = melodic(3, "Pad", chord(0.0));
        pad.effects = vec![fx("lpf", &[1800.0, 0.2])];
        pad.sends = vec![Send { bus: "Reverb".into(), gain_db: Some(-6.0), ..Default::default() }];
        let mut other_pad = melodic(4, "Pad", vec![note(72, 1.0, 1.0, 0.7)]);
        other_pad.pan = 0.4;
        song.tracks.extend([pad, other_pad]);
        song.buses = vec![Bus { id: 1, name: "Reverb".into(), effects: vec![fx("reverb", &[0.5, 0.4, 1.0])], modified: true, ..Default::default() }];
        song
    }

    /// Names a person may type that are not identifiers.
    pub(super) fn awkward_song() -> Session {
        let names = ["808", "Lead Vocal", "track", "Pad", "Pad", "", "🎸 Gitar", "æøå", "Kick Sound", "Kick", "pad_v0", "BPM"];
        let mut song = crate::project::blank_session();
        for (i, name) in names.iter().enumerate() {
            let id = i as u32 + 1;
            let notes = if *name == "Pad" && i == 3 { chord(0.0) } else { vec![note(48 + i as u8, (i % 4) as f64, 1.0, 0.8)] };
            song.tracks.push(melodic(id, name, notes));
        }
        song.tracks[2].muted = true;
        song.buses = vec![Bus { id: 1, name: "Reverb".into(), inputs: vec![2], effects: vec![fx("reverb", &[0.5, 0.4, 1.0])], modified: true, ..Default::default() }];
        song.ducks = vec![Duck { trigger: "t_10".into(), trigger_pad: None, target: "t_2".into(), amount_db: -6.0, attack_ms: Some(2.0), release_ms: Some(80.0), source: None, modified: true }];
        song
    }

    #[test]
    fn the_demo_song_keeps_its_track_names_when_written_as_text_and_read_back() {
        let session = default_session();
        let back = read(&session.to_song_text().expect("the demo song writes as text"));
        assert_eq!(track_names(&back), track_names(&session));
    }

    #[test]
    fn the_demo_song_text_names_its_tracks_after_their_names() {
        let text = default_session().to_song_text().unwrap();
        for line in ["track kick \"Kick\" {", "track bass \"Bass\" {", "track pad \"Pad\" {", "kick_notes at bar(2) for 14bars { loop: true },"] {
            assert!(text.contains(line), "missing `{line}` in\n{text}");
        }
        assert!(!text.contains("pad_v0"), "the chord track is one track in\n{text}");
        assert!(!text.contains("t_1"), "a machine identifier is left in\n{text}");
    }

    #[test]
    fn the_demo_song_sounds_the_same_from_both_texts() {
        assert_same_sound(&default_session(), 33.0);
    }

    #[test]
    fn a_routed_song_sounds_the_same_from_both_texts() {
        assert_same_sound(&routed_song(), 2.5);
    }

    #[test]
    fn a_song_with_awkward_names_sounds_the_same_from_both_texts() {
        assert_same_sound(&awkward_song(), 2.5);
    }

    #[test]
    fn a_song_with_a_tempo_change_sounds_the_same_from_both_texts() {
        let mut song = routed_song();
        for track in song.tracks.iter_mut() {
            track.clips[0].length_bars = 2.0;
            track.clips[0].loop_clip = true;
        }
        song.tempo_changes = vec![crate::session::TempoChange { bar: 1.0, bpm: 90.0, time_signature: None }];
        song.sections = vec![crate::session::Section { name: "Verse 1".into(), start_bar: 0.0, length_bars: 2.0, track_overrides: Default::default() }];
        let text = song.to_song_text().unwrap();
        assert!(text.contains("section \"Verse 1\" at bar(0) to bar(2)"), "{text}");
        assert!(text.contains("\ntempo 90 at bar(1)\n"), "{text}");
        assert!(text.contains("track tone \"Tone\""), "{text}");
        assert_same_sound(&song, 5.0);
    }

    #[test]
    fn the_same_song_always_gives_the_same_text() {
        for song in [default_session(), routed_song(), awkward_song()] {
            assert_eq!(song.to_song_text().unwrap(), song.to_song_text().unwrap());
        }
    }

    fn assert_round_trip_keeps_names(song: &Session) {
        let text = song.to_song_text().unwrap();
        let back = read(&text);
        assert_eq!(track_names(&back), track_names(song), "\n{text}");
        let buses = sorted(back.buses.iter().map(|b| b.name.clone()).collect());
        for bus in &song.buses {
            assert!(buses.contains(&bus.name), "bus {} is lost: {buses:?}", bus.name);
        }
    }

    #[test]
    fn reading_the_text_back_keeps_every_name() {
        for song in [default_session(), routed_song(), awkward_song()] {
            assert_round_trip_keeps_names(&song);
        }
    }

    #[test]
    fn text_read_back_writes_the_same_text() {
        for song in [default_session(), routed_song(), awkward_song()] {
            let first = song.to_song_text().unwrap();
            let second = read(&first).to_song_text().unwrap();
            assert_eq!(second, first, "\n--- first ---\n{first}\n--- second ---\n{second}");
        }
    }

    #[test]
    fn text_read_back_twice_writes_the_same_text() {
        for song in [default_session(), routed_song(), awkward_song()] {
            let second = read(&song.to_song_text().unwrap()).to_song_text().unwrap();
            let back = read(&second);
            assert_eq!(back.to_song_text().unwrap(), second);
            assert_eq!(track_names(&back), track_names(&song));
        }
    }

    #[test]
    fn a_song_read_back_sounds_like_the_song() {
        for (name, song, seconds) in [("demo", default_session(), 33.0), ("routed", routed_song(), 2.5), ("awkward", awkward_song(), 2.5)] {
            let before = render(&song.to_lace().unwrap(), seconds);
            let after = render(&read(&song.to_song_text().unwrap()).to_lace().unwrap(), seconds);
            let worst = before.iter().zip(&after).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
            // The text does not carry track ids, so the song read back gives
            // its buses other names. The engine sums buses in an order that
            // follows their names, which can move the last bit of a sample.
            // The ducks' envelopes carry that few-bit difference on, so the
            // demo's worst sample can differ by a few steps of f32 (it was
            // 4 at a value of 0.65), still over 120 dB under the signal.
            assert!(worst <= 5e-7, "the {name} song read back differs by up to {worst}");
        }
    }

    #[test]
    fn a_muted_track_reads_back_muted_with_its_notes_and_sound() {
        let mut song = default_session();
        song.tracks[1].muted = true;
        let bass = song.tracks[1].clone();
        let back = read(&song.to_song_text().unwrap());
        let read_bass = back.tracks.iter().find(|t| t.name == "Bass").expect("the muted track is read back");
        assert!(read_bass.muted);
        assert_eq!(read_bass.instrument, bass.instrument);
        assert_eq!(read_bass.effects.len(), bass.effects.len());
        let notes = |t: &Track| t.clips.iter().map(|c| c.notes.len()).sum::<usize>();
        assert_eq!(notes(read_bass), notes(&bass), "the clip keeps its one bar of notes");
        let place = |t: &Track| t.clips.iter().map(|c| (c.start_bars, c.length_bars, c.loop_clip)).collect::<Vec<_>>();
        assert_eq!(place(read_bass), place(&bass), "the clip loops over its twelve bars");
        assert_eq!(track_names(&back), track_names(&song));
        assert_eq!(back.tracks.iter().map(|t| t.name.as_str()).collect::<Vec<_>>()[..3], ["Kick", "Bass", "Sub"], "the muted track keeps its place");
    }

    #[test]
    fn a_kit_with_an_audio_file_on_a_pad_reads_back_and_sounds_the_same() {
        let dir = std::env::temp_dir().join(format!("lovelace_song_text_pad_file_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Deep \"808\" kick.wav");
        let tone: Vec<f32> = (0..2000).map(|i| 0.5 * (i as f32 * 0.3).sin()).collect();
        lovelace::write_wav(&path, &tone, 8000, 1).unwrap();
        let file = format!("file({})", serde_json::to_string(&path.display().to_string()).unwrap());
        let kit = format!("kit {{\n  C2: pad(\"Kick\", {file}, note: C4),\n  D2: pad(\"Snare\", snare(0.58)),\n}}");
        let note = |pitch: u8, start: f64| crate::session::Note { pitch, start_beats: start, length_beats: 0.25, velocity: 0.9, ..Default::default() };
        let mut drums = melodic(1, "Drums", vec![note(36, 0.0), note(38, 1.0), note(36, 2.0)]);
        drums.instrument = kit.clone();
        let mut song = crate::project::blank_session();
        song.tracks = vec![drums];

        let text = song.to_song_text().unwrap();
        assert!(text.contains(&format!("C2: pad(\"Kick\", {file}, note: C4)")), "the pad is ordinary song text\n{text}");
        let back = read(&text);
        assert_eq!(back.tracks[0].instrument, kit, "the kit reads back as it was written\n{text}");
        assert_eq!(back.to_song_text().unwrap(), text);
        assert_same_sound(&song, 2.0);
        let (written, read_back) = (render(&song.to_lace().unwrap(), 2.0), render(&back.to_lace().unwrap(), 2.0));
        assert_eq!(written, read_back, "the song read back plays the file on the pad");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A WAV of a kick on each of 8 beats at 128 BPM, at 8 kHz, in a folder
    /// of its own.
    pub(crate) fn loop_file(tag: &str) -> (std::path::PathBuf, String) {
        let dir = std::env::temp_dir().join(format!("lovelace_song_text_{tag}_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("break 128.wav");
        let rate = 8000.0;
        let beat = 60.0 / 128.0;
        let samples: Vec<f32> = (0..(8.0 * beat * rate) as usize)
            .map(|i| {
                let t = i as f64 / rate;
                let since = t - (t / beat).floor() * beat;
                (0.8 * (std::f64::consts::TAU * 60.0 * since).sin() * (-since / 0.08).exp()) as f32
            })
            .collect();
        lovelace::write_wav(&path, &samples, 8000, 1).unwrap();
        let file = format!("file({})", serde_json::to_string(&path.display().to_string()).unwrap());
        (dir, file)
    }

    /// A song at 120 BPM with the loop as an audio clip that follows the
    /// tempo, with warp markers, and a tempo change in the middle of it.
    pub(crate) fn following_loop_song(file: &str) -> Session {
        let mut song = crate::project::blank_session();
        let mut track = base_track(1, "Break", "sine(440)");
        let mut c = clip(10, 1.0, 2.0, false, vec![]);
        c.audio = Some(format!("warp({file}, tempo: 128, markers: [{{ at: 0, beat: 0 }}, {{ at: 1.9, beat: 4 }}])"));
        track.clips = vec![c];
        song.tracks = vec![track];
        song.tempo_changes = vec![crate::session::TempoChange { bar: 2.0, bpm: 100.0, time_signature: None }];
        song
    }

    #[test]
    fn a_clip_that_follows_the_tempo_reads_back_and_sounds_the_same() {
        let (dir, file) = loop_file("follow");
        let song = following_loop_song(&file);
        let text = song.to_song_text().unwrap();
        assert!(text.contains(&format!("warp({file}, tempo: 128, markers: [{{ at: 0, beat: 0 }}, {{ at: 1.9, beat: 4 }}])")), "{text}");
        let back = read(&text);
        let clip = back.tracks.iter().flat_map(|t| &t.clips).find(|c| c.audio.is_some()).expect("the audio clip reads back");
        assert_eq!(clip.audio, song.tracks[0].clips[0].audio);
        assert_eq!(clip.start_bars, 1.0);
        // 8 beats at 128 BPM after the last marker's beat 4 at 1.9 s: the
        // take of 3.75 s ends on beat 4 + 1.85 s · 128 / 60.
        let beats = 4.0 + (3.75 - 1.9) * 128.0 / 60.0;
        assert!((clip.length_bars - beats / 4.0).abs() < 1e-3, "length {} bars", clip.length_bars);
        assert_eq!(back.to_song_text().unwrap(), text, "a second write gives the same text");
        let (machine, readable) = (render(&song.to_lace().unwrap(), 7.0), render(&text, 7.0));
        assert!(machine.iter().any(|x| x.abs() > 1e-3), "the song is silent");
        assert_eq!(machine, readable, "the song text plays what the app plays");
        let (written, read_back) = (render(&song.to_lace().unwrap(), 7.0), render(&back.to_lace().unwrap(), 7.0));
        assert_eq!(written, read_back, "the song read back plays the same");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A song whose one track plays the audio clips `clips`, as (audio,
    /// start in bars, length in bars).
    fn audio_song(clips: &[(String, f64, f64)]) -> Session {
        let mut song = crate::project::blank_session();
        let mut track = base_track(1, "Break", "sine(440)");
        track.clips = clips
            .iter()
            .enumerate()
            .map(|(i, (audio, start, length))| {
                let mut c = clip(10 + i as u32, *start, *length, false, vec![]);
                c.audio = Some(audio.clone());
                c
            })
            .collect();
        song.tracks = vec![track];
        song
    }

    /// The largest difference of two renders, and the largest at least 6 ms
    /// away from every cut, relative to the loudest sample.
    fn difference_away_from_cuts(a: &[f32], b: &[f32], cuts_seconds: &[f64]) -> (f32, f32) {
        let rate = 8000.0;
        let peak = a.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let (mut worst, mut away) = (0.0f32, 0.0f32);
        for (i, (x, y)) in a.iter().zip(b).enumerate() {
            let t = (i / 2) as f64 / rate;
            let d = (x - y).abs() / peak;
            worst = worst.max(d);
            if cuts_seconds.iter().all(|c| (t - c).abs() > 0.006) {
                away = away.max(d);
            }
        }
        (worst, away)
    }

    #[test]
    fn pieces_cut_at_the_hits_play_like_the_clip() {
        let (dir, file) = loop_file("slices");
        let beat = 60.0 / 128.0;
        // The kicks of the loop, as the cuts "Slice at hits" makes. At 120
        // BPM in 4/4 a bar is 2 s, so a second of the file is half a bar.
        let edges: Vec<f64> = (0..=8).map(|k| k as f64 * beat).collect();
        let whole = audio_song(&[(file.clone(), 0.0, edges[8] / 2.0)]);
        let pieces: Vec<(String, f64, f64)> = edges
            .windows(2)
            .map(|w| (format!("fade(trim({file}, {}, {}), 0.001, 0.004)", w[0], w[1]), w[0] / 2.0, (w[1] - w[0]) / 2.0))
            .collect();
        let sliced = audio_song(&pieces);
        let (a, b) = (render(&whole.to_lace().unwrap(), 4.0), render(&sliced.to_lace().unwrap(), 4.0));
        let (worst, away) = difference_away_from_cuts(&a, &b, &edges);
        eprintln!("plain: worst {:.1} dB, away from the cuts {:.1} dB", 20.0 * worst.log10(), 20.0 * away.max(1e-12).log10());
        assert!(away < 1e-5, "the pieces differ from the clip away from the cuts by {away}");
        // The fade of 1 ms at each cut takes the first millisecond of a kick
        // down a little.
        assert!(worst < 0.1, "a cut changes the sound by {worst} of the peak");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pieces_of_a_clip_that_follows_the_tempo_play_like_the_clip() {
        let (dir, file) = loop_file("follow_slices");
        let beat = 60.0 / 128.0;
        let edges: Vec<f64> = (0..=8).map(|k| k as f64 * beat).collect();
        let whole = audio_song(&[(format!("warp({file}, tempo: 128, mode: \"hits\")"), 0.0, 2.0)]);
        let pieces: Vec<(String, f64, f64)> = edges
            .windows(2)
            .enumerate()
            .map(|(k, w)| (format!("fade(warp(trim({file}, {}, {}), tempo: 128, mode: \"hits\"), 0.001, 0.004)", w[0], w[1]), k as f64 / 4.0, 0.25))
            .collect();
        let sliced = audio_song(&pieces);
        let (a, b) = (render(&whole.to_lace().unwrap(), 4.5), render(&sliced.to_lace().unwrap(), 4.5));
        // A stretched tail is never the same sample for sample, so this
        // compares what a listener hears: where the hits are, and the level
        // over time.
        let mono = |x: &[f32]| x.chunks(2).map(|f| f[0]).collect::<Vec<f32>>();
        // The time of the loudest sample of each beat, 0.5 s apart.
        let hits = |x: &[f32]| {
            mono(x)
                .chunks(4000)
                .enumerate()
                .filter(|(_, c)| c.iter().any(|v| v.abs() > 0.1))
                .map(|(k, c)| (k * 4000 + c.iter().enumerate().fold((0, 0.0f32), |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m }).0) as f64 / 8000.0)
                .collect::<Vec<f64>>()
        };
        let (ha, hb) = (hits(&a), hits(&b));
        assert_eq!((ha.len(), hb.len()), (8, 8), "hits {ha:?} and {hb:?}");
        let worst_hit = ha.iter().zip(&hb).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max);
        let level = |x: &[f32]| mono(x).chunks(400).map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt()).collect::<Vec<f32>>();
        let (la, lb) = (level(&a), level(&b));
        let loud = la.iter().fold(0.0f32, |m, v| m.max(*v));
        let worst_level = la.iter().zip(&lb).filter(|(x, _)| **x > 0.1 * loud).map(|(x, y)| (20.0 * (y / x).log10()).abs()).fold(0.0f32, f32::max);
        eprintln!("follow: hits {:.2} ms apart at most, level within {worst_level:.2} dB", worst_hit * 1000.0);
        assert!(worst_hit <= 0.001, "a hit moved by {:.2} ms", worst_hit * 1000.0);
        assert!(worst_level <= 1.0, "the level differs by {worst_level:.2} dB");
        let text = sliced.to_song_text().unwrap();
        let back = read(&text);
        let audio = |s: &Session| s.tracks.iter().flat_map(|t| &t.clips).filter_map(|c| c.audio.clone()).collect::<Vec<_>>();
        assert_eq!(audio(&back), audio(&sliced), "the pieces read back\n{text}");
        assert_eq!(back.to_song_text().unwrap(), text, "a second write gives the same text");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_kit_of_the_slices_of_a_loop_plays_like_the_loop() {
        let (dir, file) = loop_file("slice_kit");
        let beat = 60.0 / 128.0;
        let edges: Vec<f64> = (0..=8).map(|k| k as f64 * beat).collect();
        let whole = audio_song(&[(file.clone(), 0.0, edges[8] / 2.0)]);
        // What "Slices to a drum kit" writes: a pad per slice from C2 up, at
        // the level that makes a pad as loud as the clip, and a note per
        // slice where it played. At 120 BPM a second is two beats.
        let pads: Vec<String> = edges
            .windows(2)
            .enumerate()
            .map(|(k, w)| format!("  {}: pad(\"Slice {}\", fade(trim({file}, {}, {}), 0.001, 0.004) -> adsr(0, 0, 1, 0.005), level: 13.47db, note: C4),", ["C2", "C#2", "D2", "D#2", "E2", "F2", "F#2", "G2"][k], k + 1, w[0], w[1]))
            .collect();
        let notes: Vec<crate::session::Note> = edges
            .windows(2)
            .enumerate()
            .map(|(k, w)| crate::session::Note { pitch: 36 + k as u8, start_beats: w[0] * 2.0, length_beats: (w[1] - w[0]) * 2.0, velocity: 1.0, ..Default::default() })
            .collect();
        let mut kit = melodic(1, "Break kit", notes);
        kit.instrument = format!("kit {{\n{}\n}}", pads.join("\n"));
        kit.clips[0].length_bars = 2.0;
        let mut song = crate::project::blank_session();
        song.tracks = vec![kit];
        let (a, b) = (render(&whole.to_lace().unwrap(), 4.0), render(&song.to_lace().unwrap(), 4.0));
        let (worst, away) = difference_away_from_cuts(&a, &b, &edges);
        let peak = |x: &[f32]| x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        eprintln!(
            "kit: peaks {:.3} and {:.3}, worst {:.1} dB, away from the cuts {:.1} dB",
            peak(&a), peak(&b), 20.0 * worst.log10(), 20.0 * away.max(1e-12).log10()
        );
        assert!((peak(&b) / peak(&a) - 1.0).abs() < 0.02, "the kit plays at {} of the loop's level", peak(&b) / peak(&a));
        assert!(away < 0.01, "the kit differs from the loop away from the cuts by {away} of the peak");
        assert!(worst < 0.1, "a cut differs by {worst} of the peak");
        let text = song.to_song_text().unwrap();
        let back = read(&text);
        assert_eq!(back.tracks[0].instrument, song.tracks[0].instrument, "the kit reads back\n{text}");
        assert_eq!(back.to_song_text().unwrap(), text, "a second write gives the same text");
        assert_eq!(render(&back.to_lace().unwrap(), 4.0), b, "the kit read back plays the same");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_soloed_song_keeps_every_track() {
        let mut song = default_session();
        song.tracks[4].solo = true;
        let back = read(&song.to_song_text().unwrap());
        assert_eq!(track_names(&back), track_names(&song));
    }

    #[test]
    fn a_soloed_track_reads_back_soloed() {
        let mut song = default_session();
        song.tracks[4].solo = true;
        let back = read(&song.to_song_text().unwrap());
        let solo: Vec<_> = back.tracks.iter().map(|t| (t.name.clone(), t.solo, t.muted)).collect();
        assert!(solo.iter().all(|(name, solo, muted)| *solo == (name == "Lead") && !muted), "{solo:?}");
    }

    /// A short song: a bass, a lead with two effects and a fader and a pan,
    /// and a chord pad.
    pub(crate) fn small_song() -> Session {
        let mut song = crate::project::blank_session();
        let bass = melodic(1, "Bass", vec![note(36, 0.0, 1.0, 0.8), note(43, 2.0, 1.0, 0.8)]);
        let mut lead = melodic(2, "Lead", vec![note(72, 0.0, 0.5, 0.9), note(76, 1.0, 0.5, 0.7)]);
        lead.effects = vec![fx("lpf", &[1800.0, 0.2]), fx("drive", &[0.3, 1.0])];
        lead.volume = 0.8;
        lead.pan = -0.2;
        let pad = melodic(3, "Pad", chord(0.0));
        song.tracks = vec![bass, lead, pad];
        song
    }

    /// What a field the text keeps must do: it reads back the same, the text
    /// plays the same samples as the session, and writing the song read back
    /// gives the same text.
    pub(super) fn assert_keeps(song: &Session, field: impl Fn(&Session) -> String) {
        let text = song.to_song_text().unwrap();
        let back = read(&text);
        assert_eq!(field(&back), field(song), "the field changed on the way back\n{text}");
        assert_same_sound(song, 2.5);
        let again = back.to_song_text().unwrap();
        assert_eq!(again, text, "a second write changed the text\n--- first ---\n{text}\n--- second ---\n{again}");
    }

    fn lead(song: &Session) -> &Track {
        song.tracks.iter().find(|t| t.name == "Lead").expect("the song has a track called Lead")
    }

    fn mix_of(track: &Track) -> String {
        let effects: Vec<_> = track.effects.iter().map(|e| (e.kind.clone(), e.enabled)).collect();
        format!("{} {} vol {} pan {} {effects:?} bypass {}", track.name, track.instrument, track.volume, track.pan, track.fx_bypass)
    }

    #[test]
    fn a_track_whose_only_clip_is_muted_reads_back_with_its_sound_and_mix() {
        let mut song = small_song();
        song.tracks[1].clips[0].muted = true;
        assert_keeps(&song, |s| s.tracks.iter().find(|t| t.name == "Lead").map(mix_of).unwrap_or_default());
    }

    fn solo_and_mute(song: &Session) -> String {
        let flags: Vec<_> = song.tracks.iter().map(|t| (t.name.clone(), t.muted, t.solo, t.solo_defeat)).collect();
        format!("{flags:?}")
    }

    #[test]
    fn a_soloed_track_stays_soloed_and_the_others_stay_unmuted() {
        let mut song = small_song();
        song.tracks[1].solo = true;
        assert_keeps(&song, solo_and_mute);
        assert!(song.to_song_text().unwrap().contains("  solo: true\n"));
    }

    #[test]
    fn a_solo_safe_track_stays_solo_safe() {
        let mut song = small_song();
        song.tracks[1].solo = true;
        song.tracks[0].solo_defeat = true;
        assert_keeps(&song, solo_and_mute);
    }

    #[test]
    fn a_muted_track_keeps_its_fader_and_pan() {
        let mut song = small_song();
        song.tracks[1].muted = true;
        assert_keeps(&song, |s| format!("{} {}", solo_and_mute(s), mix_of(lead(s))));
    }

    #[test]
    fn a_song_with_every_track_muted_reads_back_with_its_tracks_and_nothing_more() {
        let mut song = small_song();
        for track in song.tracks.iter_mut() {
            track.muted = true;
        }
        let text = song.to_song_text().unwrap();
        let back = read(&text);
        assert_eq!(solo_and_mute(&back), solo_and_mute(&song), "\n{text}");
        assert_eq!(back.to_song_text().unwrap(), text);
        assert_eq!(render(&text, 2.0), render(&song.to_lace().unwrap(), 2.0));
    }

    #[test]
    fn an_effect_that_is_off_keeps_its_place_and_settings() {
        let mut song = small_song();
        song.tracks[1].effects[0].enabled = false;
        assert_keeps(&song, |s| mix_of(lead(s)));
        assert!(song.to_song_text().unwrap().contains("-> off(lpf(1800.0, 0.2)) -> drive("));
    }

    #[test]
    fn a_track_with_its_effects_bypassed_keeps_them() {
        let mut song = small_song();
        song.tracks[1].fx_bypass = true;
        song.tracks[1].effects[1].enabled = false;
        assert_keeps(&song, |s| mix_of(lead(s)));
    }

    #[test]
    fn a_ducked_track_keeps_an_effect_that_is_off() {
        let mut song = routed_song();
        song.tracks[0].effects = vec![fx("lpf", &[900.0, 0.1]), fx("drive", &[0.2, 1.0])];
        song.tracks[0].effects[0].enabled = false;
        let effects = |s: &Session| format!("{:?}", s.tracks[0].effects.iter().map(|e| (e.kind.clone(), e.enabled)).collect::<Vec<_>>());
        let text = song.to_song_text().unwrap();
        let back = read(&text);
        assert_eq!(effects(&back), effects(&song), "\n{text}");
        assert_same_sound(&song, 2.5);
        assert_eq!(back.to_song_text().unwrap(), text);
    }

    /// `small_song` with the bass and the lead in a group called "Drums".
    fn grouped(set: impl Fn(&mut Track)) -> Session {
        let mut song = small_song();
        let mut group = crate::project::base_track(20, "Drums", "");
        group.is_group = true;
        set(&mut group);
        song.tracks.insert(0, group);
        for track in song.tracks.iter_mut().filter(|t| t.name == "Bass" || t.name == "Lead") {
            track.group_id = Some(20);
        }
        song
    }

    fn groups_of(song: &Session) -> String {
        let id_of = |id: Option<u32>| id.and_then(|id| song.tracks.iter().find(|t| t.id == id)).map(|g| g.name.clone());
        let rows: Vec<_> = song
            .tracks
            .iter()
            .map(|t| match t.is_group {
                true => format!("group {} vol {} mute {} solo {} collapsed {} color {:?}", t.name, t.volume, t.muted, t.solo, t.collapsed, t.color),
                false => format!("{} in {:?}", t.name, id_of(t.group_id)),
            })
            .collect();
        rows.join("; ")
    }

    #[test]
    fn a_group_keeps_its_tracks_and_its_settings() {
        for song in [
            grouped(|_| {}),
            grouped(|g| g.collapsed = true),
            grouped(|g| g.color = Some("#e0a030".into())),
            grouped(|g| g.muted = true),
            grouped(|g| g.solo = true),
        ] {
            assert_keeps(&song, groups_of);
        }
    }

    #[test]
    fn a_group_named_with_a_word_of_the_language_gets_another_identifier() {
        let text = grouped(|_| {}).to_song_text().unwrap();
        assert!(text.contains("group drums_group \"Drums\" { }"), "{text}");
        assert!(text.contains("  group: drums_group\n"), "{text}");
    }

    #[test]
    fn a_group_keeps_its_level() {
        let song = grouped(|g| g.volume = 0.5);
        let text = song.to_song_text().unwrap();
        let back = read(&text);
        assert_eq!(groups_of(&back), groups_of(&song), "\n{text}");
        assert_eq!(back.to_song_text().unwrap(), text);
        // The playback text writes each track's fader times the group's
        // level as one number, and the engine keeps a fader as a 32-bit
        // float. The text for people multiplies the two levels after that,
        // so a sample can differ in its last bit.
        let (a, b) = (render(&song.to_lace().unwrap(), 2.5), render(&text, 2.5));
        let worst = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
        assert!(worst <= 1e-6, "the texts differ by up to {worst}");
    }

    #[test]
    fn a_soloed_track_in_a_muted_group_plays_and_reads_back() {
        let mut song = grouped(|g| g.muted = true);
        song.tracks[2].solo = true;
        assert_keeps(&song, |s| format!("{} {}", groups_of(s), solo_and_mute(s)));
    }

    fn markers_of(song: &Session) -> String {
        format!("{:?}", song.markers.iter().map(|m| (m.bar, m.name.clone(), m.color.clone())).collect::<Vec<_>>())
    }

    #[test]
    fn markers_keep_their_place_name_and_colour() {
        let mut song = small_song();
        song.markers = vec![
            crate::session::Marker { id: 4, bar: 0.0, name: "Start".into(), color: None },
            crate::session::Marker { id: 9, bar: 1.5, name: "Drop \"big\"".into(), color: Some("#e0a030".into()) },
        ];
        assert_keeps(&song, markers_of);
        assert!(song.to_song_text().unwrap().contains("marker \"Start\" at bar(0)\n"));
    }

    fn sections_of(song: &Session) -> String {
        format!("{:?}", song.sections.iter().map(|s| (s.name.clone(), s.start_bar, s.length_bars)).collect::<Vec<_>>())
    }

    #[test]
    fn sections_without_a_mix_of_their_own_keep_their_names_and_places() {
        let mut song = small_song();
        let section = |name: &str, start_bar: f64, length_bars: f64| crate::session::Section {
            name: name.into(),
            start_bar,
            length_bars,
            track_overrides: Default::default(),
        };
        song.sections = vec![section("Intro", 0.0, 1.0), section("Drop", 1.0, 2.0)];
        assert_keeps(&song, sections_of);
        assert!(song.to_song_text().unwrap().contains("section \"Drop\" at bar(1) to bar(3)\n"));
    }

    #[test]
    fn a_song_without_sections_reads_back_without_sections() {
        assert_keeps(&small_song(), sections_of);
    }

    #[test]
    fn a_muted_track_keeps_its_fader_and_pan_in_a_song_with_a_tempo_change() {
        let mut song = small_song();
        for track in song.tracks.iter_mut() {
            track.clips[0].length_bars = 2.0;
            track.clips[0].loop_clip = true;
        }
        song.tempo_changes = vec![crate::session::TempoChange { bar: 1.0, bpm: 90.0, time_signature: None }];
        song.tracks[1].muted = true;
        let text = song.to_song_text().unwrap();
        assert!(text.contains("track lead \"Lead\""), "{text}");
        let back = read(&text);
        let leads: Vec<_> = back.tracks.iter().filter(|t| t.name == "Lead").collect();
        assert_eq!(leads.len(), 1, "\n{text}");
        assert!(leads[0].muted, "\n{text}");
        assert_eq!(mix_of(leads[0]), mix_of(lead(&song)), "\n{text}");
        assert_same_sound(&song, 4.0);
    }

    /// `small_song` over four bars, every clip looped.
    fn four_bar_song() -> Session {
        let mut song = small_song();
        for track in song.tracks.iter_mut() {
            track.clips[0].length_bars = 4.0;
            track.clips[0].loop_clip = true;
        }
        song
    }

    fn tempo_change(bar: f64, bpm: f64, time_signature: Option<(u8, u8)>) -> crate::session::TempoChange {
        crate::session::TempoChange { bar, bpm, time_signature }
    }

    /// Every note of every track, at its beat in the song.
    fn notes_of(song: &Session) -> String {
        let beats_per_bar = song.time_signature.0 as f64;
        let tracks: Vec<_> = song
            .tracks
            .iter()
            .filter(|t| !t.is_group)
            .map(|t| {
                let mut notes: Vec<_> = crate::session::track_notes(t, beats_per_bar)
                    .into_iter()
                    .map(|(start, length, pitch, velocity)| format!("{pitch}@{start:.4}+{length:.4}v{velocity:.2}"))
                    .collect();
                notes.sort();
                (t.name.clone(), notes)
            })
            .collect();
        format!("{tracks:?}")
    }

    /// The track list as the mixer shows it: names in order, sounds,
    /// effects, faders and pans.
    fn track_list(song: &Session) -> String {
        let tracks: Vec<_> = song.tracks.iter().filter(|t| !t.is_group).map(mix_of).collect();
        format!("{tracks:#?}")
    }

    /// The song reads back from its text with the same tracks, tempo changes
    /// and notes. The text plays the samples the song plays, and a second
    /// write gives the same text.
    fn assert_parts_read_back_as_one_track(song: &Session) {
        let text = song.to_song_text().unwrap();
        let back = read(&text);
        assert_eq!(track_list(&back), track_list(song), "the tracks changed on the way back\n{text}");
        assert_eq!(format!("{:?}", back.tempo_changes), format!("{:?}", song.tempo_changes), "\n{text}");
        assert_eq!(notes_of(&back), notes_of(song), "the notes moved on the way back\n{text}");
        assert_same_sound(song, 8.0);
        let (before, after) = (render(&song.to_lace().unwrap(), 8.0), render(&back.to_lace().unwrap(), 8.0));
        let worst = before.iter().zip(&after).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
        assert!(worst == 0.0, "the song read back plays other samples, by up to {worst}\n{text}");
        let again = back.to_song_text().unwrap();
        assert_eq!(again, text, "a second write changed the text\n--- first ---\n{text}\n--- second ---\n{again}");
    }

    #[test]
    fn a_song_with_a_tempo_change_reads_back_with_each_track_once() {
        let mut song = four_bar_song();
        song.tempo_changes = vec![tempo_change(2.0, 90.0, None)];
        assert_parts_read_back_as_one_track(&song);
    }

    #[test]
    fn a_song_with_two_tempo_changes_reads_back_with_each_track_once() {
        let mut song = four_bar_song();
        song.tempo_changes = vec![tempo_change(1.0, 90.0, None), tempo_change(3.0, 140.0, None)];
        assert_parts_read_back_as_one_track(&song);
    }

    #[test]
    fn a_song_with_a_time_signature_change_reads_back_with_each_track_once() {
        let mut song = four_bar_song();
        song.tempo_changes = vec![tempo_change(2.0, 120.0, Some((3, 4)))];
        assert_parts_read_back_as_one_track(&song);
    }

    #[test]
    fn a_chord_track_in_a_song_with_a_tempo_change_reads_back_as_one_track() {
        let mut song = four_bar_song();
        song.tracks[2].effects = vec![fx("drive", &[0.6, 1.0]), fx("compress", &[-24.0, 4.0, 0.005, 0.1])];
        song.tempo_changes = vec![tempo_change(2.0, 90.0, None)];
        assert_parts_read_back_as_one_track(&song);
    }

    #[test]
    fn a_song_with_a_mix_per_section_reads_back_with_each_track_once() {
        let mut song = four_bar_song();
        let louder = crate::session::SectionTransforms { volume: Some(1.2), pan: Some(0.3), ..Default::default() };
        song.sections = vec![
            crate::session::Section { name: "Verse".into(), start_bar: 0.0, length_bars: 2.0, track_overrides: Default::default() },
            crate::session::Section { name: "Chorus".into(), start_bar: 2.0, length_bars: 2.0, track_overrides: [(2, louder)].into_iter().collect() },
        ];
        assert_parts_read_back_as_one_track(&song);
        let back = read(&song.to_song_text().unwrap());
        assert_eq!(sections_of(&back), sections_of(&song));
        assert_eq!(
            format!("{:?}", back.sections[1].track_overrides.get(&back.tracks[1].id)),
            format!("{:?}", song.sections[1].track_overrides.get(&2)),
            "the chorus keeps its mix for the lead",
        );
    }

    #[test]
    fn a_bus_whose_name_is_not_an_identifier_keeps_its_name() {
        let mut song = small_song();
        song.buses = vec![Bus { id: 1, name: "Space Echo".into(), inputs: vec![3], effects: vec![fx("reverb", &[0.5, 0.4, 1.0])], modified: true, ..Default::default() }];
        song.tracks[1].sends = vec![Send { bus: "Space Echo".into(), gain_db: Some(-6.0), ..Default::default() }];
        let routing = |s: &Session| {
            let buses: Vec<_> = s.buses.iter().map(|b| (b.name.clone(), b.inputs.len())).collect();
            let sends: Vec<_> = s.tracks.iter().flat_map(|t| t.sends.iter().map(|x| (x.bus.clone(), x.gain_db))).collect();
            format!("{buses:?} {sends:?}")
        };
        let text = song.to_song_text().unwrap();
        assert!(text.contains("bus space_echo \"Space Echo\" {"), "{text}");
        assert!(song.to_lace().unwrap().contains("bus space_echo {"));
        assert_keeps(&song, routing);
    }

    #[test]
    fn a_track_keeps_its_colour_icon_and_note() {
        let mut song = small_song();
        song.tracks[1].color = Some("#e0a030".into());
        song.tracks[1].icon = Some("🎸".into());
        song.tracks[1].notes = Some("Play it softer.\nThen \"louder\".".into());
        assert_keeps(&song, |s| format!("{:?}", (&lead(s).color, &lead(s).icon, &lead(s).notes)));
    }

    #[test]
    fn a_song_keeps_its_title() {
        let mut song = small_song();
        song.title = Some("Copper Sunrise".into());
        assert_keeps(&song, |s| format!("{:?}", s.title));
        assert!(song.to_song_text().unwrap().contains("song daw_session \"Copper Sunrise\" {"));
    }

    #[test]
    fn the_master_effects_read_back_as_the_master_rack() {
        let mut song = small_song();
        song.master_effects = vec![fx("lpf", &[5000.0, 0.1]), fx("drive", &[0.2, 1.0]), fx("limit", &[-1.0, 0.1])];
        song.master_effects[1].enabled = false;
        song.master_volume = 0.8;
        assert_keeps(&song, |s| format!("{:?} {}", s.master_effects.iter().map(|e| (e.kind.clone(), e.enabled)).collect::<Vec<_>>(), s.master_volume));
    }

    #[test]
    fn the_demo_songs_master_effects_read_back_as_the_master_rack() {
        let song = default_session();
        let back = read(&song.to_song_text().unwrap());
        let kinds = |s: &Session| s.master_effects.iter().map(|e| e.kind.clone()).collect::<Vec<_>>();
        assert_eq!(kinds(&back), kinds(&song));
    }

    #[test]
    fn a_wrong_setting_in_the_text_is_an_error_with_its_line() {
        let text = small_song().to_song_text().unwrap().replacen("  bass_sound plays bass_notes", "  bass_sound plays bass_notes\n  solo: maybe", 1);
        let line = text.lines().position(|l| l == "  solo: maybe").unwrap() + 1;
        let error = import_lace_source(&text, None).unwrap_err();
        assert_eq!(error, format!("line {line}:9: In track `bass`, `solo` is `true` or `false`, not `maybe`."));
    }

    const HAND_WRITTEN: &str = r#"const BPM = 120
synth bass_synth = saw(@pitch)
synth pad_synth = sine(@pitch)
synth pad_synth_2 = sine(@pitch)
pattern bass_line = { C2:4 >> G2:4 }
pattern pad_line = { C4:2 }
track bass { bass_synth plays bass_line }
track pad_0 { pad_synth plays pad_line }
track pad_1 { pad_synth_2 plays pad_line }
section main { bass:1bars + pad_0:1bars + pad_1:1bars }
song tune { ctx tempo = BPM  structure { main } }
play(tune)
"#;

    #[test]
    fn a_hand_written_song_keeps_its_identifiers() {
        let session = read(HAND_WRITTEN);
        let text = session.to_song_text().unwrap();
        for line in ["track bass {", "bass_synth plays bass_line", "track pad_0 {", "track pad_1 {"] {
            assert!(text.contains(line), "missing `{line}` in\n{text}");
        }
    }

    #[test]
    fn hand_written_tracks_that_look_like_voices_stay_apart() {
        let text = HAND_WRITTEN.replace("pad_0", "pad_v0").replace("pad_1", "pad_v1");
        for source in [HAND_WRITTEN.to_string(), text] {
            assert_eq!(read(&source).tracks.len(), 3, "{source}");
        }
    }

    #[test]
    fn voices_with_one_name_fold_into_one_track() {
        let text = HAND_WRITTEN
            .replace("track pad_0 {", "track pad_v0 \"Pad\" {")
            .replace("track pad_1 { pad_synth_2", "track pad_v1 \"Pad\" { pad_synth")
            .replace("pad_0:", "pad_v0:")
            .replace("pad_1:", "pad_v1:");
        let session = read(&text);
        assert_eq!(track_names(&session), ["Pad", "bass"]);
    }

    #[test]
    fn a_name_string_names_a_phrase_and_a_section() {
        let text = HAND_WRITTEN.replace("pattern bass_line =", "pattern bass_line \"Bass line\" =");
        let session = read(&text);
        assert!(session.patterns.iter().any(|p| p.name.as_deref() == Some("Bass line")), "{:?}", session.patterns);
    }
}

/// The clips of a track: each comes back from the text with its place,
/// length, notes and settings, and the text plays what the bounce plays.
#[cfg(test)]
mod clips {
    use super::round_trip::small_song;
    use crate::lace_import::import_lace_source;
    use crate::project::{clip, note};
    use crate::session::{Clip, Pattern, Session, Track};

    fn read(text: &str) -> Session {
        import_lace_source(text, None).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    fn render(text: &str, seconds: f64) -> Vec<f32> {
        let config = lovelace::RenderConfig { sample_rate: 8000.0, duration_seconds: seconds, channels: 2, rng_seed: Some(7) };
        lovelace::render_to_samples_capped(text, &config).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    fn worst(a: &[f32], b: &[f32]) -> f32 {
        assert_eq!(a.len(), b.len());
        a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max)
    }

    fn lead(song: &Session) -> &Track {
        song.tracks.iter().find(|t| t.name == "Lead").expect("a track called Lead")
    }

    /// Every clip of the lead, without its id.
    fn clips_of(song: &Session) -> String {
        let pattern_name = |c: &Clip| c.pattern_id.and_then(|id| song.patterns.iter().find(|p| p.id == id)).map(|p| p.name.clone());
        let rows: Vec<String> = lead(song)
            .clips
            .iter()
            .map(|c| {
                let notes: Vec<_> = c.notes.iter().map(|n| (n.pitch, n.start_beats, n.length_beats, n.velocity)).collect();
                format!(
                    "at {} for {} loop {} unit {:?} mute {} name {:?} colour {:?} note {:?} locked {} transpose {} gain {} fades {} {} phrase {:?} notes {notes:?}",
                    c.start_bars, c.length_bars, c.loop_clip, c.loop_unit_beats, c.muted, c.name, c.color, c.comment, c.locked,
                    c.transpose, c.gain, c.fade_in_beats, c.fade_out_beats, pattern_name(c),
                )
            })
            .collect();
        rows.join("\n")
    }

    /// The lead's clips read back the same. The text plays the samples the
    /// bounce's text plays, within `tolerance`. A second write gives the same
    /// text.
    fn assert_clips_keep(song: &Session, seconds: f64, tolerance: f32) -> String {
        let text = song.to_song_text().unwrap();
        let back = read(&text);
        assert_eq!(clips_of(&back), clips_of(song), "the clips changed on the way back\n{text}");
        let (bounce, heard) = (render(&song.to_lace().unwrap(), seconds), render(&text, seconds));
        assert!(bounce.iter().any(|x| x.abs() > 1e-3), "the song is silent\n{text}");
        let off = worst(&bounce, &heard);
        assert!(off <= tolerance, "the text plays other samples than the bounce, by up to {off}\n{text}");
        let again = back.to_song_text().unwrap();
        assert_eq!(again, text, "a second write changed the text\n--- first ---\n{text}\n--- second ---\n{again}");
        text
    }

    fn hook() -> Pattern {
        Pattern {
            id: 7,
            name: Some("Hook".into()),
            notes: vec![note(72, 0.0, 1.0, 0.9), note(76, 1.0, 1.0, 0.7), note(79, 2.0, 0.5, 0.8)],
            length_beats: 4.0,
            ..Default::default()
        }
    }

    fn phrase_clip(id: u32, start_bars: f64, length_bars: f64) -> Clip {
        Clip { pattern_id: Some(7), ..clip(id, start_bars, length_bars, false, hook().notes) }
    }

    /// `small_song` with the lead's clips set to `clips`, and the phrase.
    fn with_lead_clips(clips: Vec<Clip>) -> Session {
        let mut song = small_song();
        song.patterns = vec![hook()];
        song.tracks[1].clips = clips;
        song
    }

    #[test]
    fn three_clips_of_one_phrase_stay_three_clips_of_one_pattern() {
        let song = with_lead_clips(vec![phrase_clip(1, 0.0, 1.0), phrase_clip(2, 2.0, 1.0), phrase_clip(3, 3.0, 1.0)]);
        let text = assert_clips_keep(&song, 8.5, 0.0);
        assert_eq!(text.matches("pattern hook \"Hook\" = {").count(), 1, "{text}");
        for line in ["    hook at bar(0) for 1bars,\n", "    hook at bar(2) for 1bars,\n", "    hook at bar(3) for 1bars,\n"] {
            assert!(text.contains(line), "missing `{line}` in\n{text}");
        }
    }

    #[test]
    fn a_change_to_a_phrase_in_the_text_changes_each_of_its_clips() {
        let song = with_lead_clips(vec![phrase_clip(1, 0.0, 1.0), phrase_clip(2, 2.0, 1.0), phrase_clip(3, 3.0, 1.0)]);
        let text = song.to_song_text().unwrap().replace("C5:4(velocity: 0.9)", "D5:4(velocity: 0.9)");
        let back = read(&text);
        let firsts: Vec<u8> = lead(&back).clips.iter().map(|c| c.notes[0].pitch).collect();
        assert_eq!(firsts, [74, 74, 74], "\n{text}");
        let phrase = lead(&back).clips[0].pattern_id;
        assert!(phrase.is_some() && lead(&back).clips.iter().all(|c| c.pattern_id == phrase));
        assert_eq!(back.patterns.iter().find(|p| Some(p.id) == phrase).map(|p| p.notes[0].pitch), Some(74));
    }

    #[test]
    fn a_looped_clip_and_a_muted_clip_keep_their_settings_and_sound() {
        let mut looped = clip(1, 0.0, 3.0, true, vec![note(72, 0.0, 1.0, 0.9), note(76, 2.0, 1.0, 0.7)]);
        looped.name = Some("Riff".into());
        looped.color = Some("#ffffff".into());
        let mut muted = clip(2, 3.0, 1.0, false, vec![note(60, 0.0, 4.0, 0.8)]);
        muted.muted = true;
        let text = assert_clips_keep(&with_lead_clips(vec![looped, muted]), 8.5, 0.0);
        assert!(text.contains("    lead_notes \"Riff\" at bar(0) for 3bars { loop: true  color: \"#ffffff\" },\n"), "{text}");
        assert!(text.contains("    lead_notes_2 at bar(3) for 1bars { mute: true },\n"), "{text}");
    }

    #[test]
    fn a_loop_shorter_than_its_clip_repeats_and_a_note_over_the_end_is_cut() {
        let mut looped = clip(1, 0.0, 2.25, true, vec![note(72, 0.0, 1.0, 0.9), note(76, 1.0, 2.0, 0.7)]);
        looped.loop_unit_beats = Some(2.0);
        let text = assert_clips_keep(&with_lead_clips(vec![looped]), 5.0, 0.0);
        assert!(text.contains("for 9beats { loop: 2beats }"), "{text}");
    }

    #[test]
    fn a_clip_off_the_bar_keeps_its_exact_place() {
        let text = assert_clips_keep(&with_lead_clips(vec![clip(1, 1.375, 0.75, false, vec![note(72, 0.0, 1.0, 0.9), note(76, 1.5, 1.5, 0.7)])]), 5.0, 0.0);
        assert!(text.contains("    lead_notes at beat(5.5) for 3beats,\n"), "{text}");
    }

    #[test]
    fn clips_that_overlap_on_one_track_play_together() {
        let song = with_lead_clips(vec![
            clip(1, 0.0, 2.0, false, vec![note(72, 0.0, 6.0, 0.9)]),
            phrase_clip(2, 1.0, 1.0),
        ]);
        assert_clips_keep(&song, 5.0, 1e-6);
    }

    #[test]
    fn a_clip_keeps_its_transpose_gain_and_fades_and_their_sound() {
        let mut shaped = phrase_clip(1, 1.0, 1.0);
        shaped.transpose = -3;
        shaped.gain = 0.6;
        shaped.fade_in_beats = 1.0;
        shaped.fade_out_beats = 2.0;
        // The bounce's text writes each velocity as a 32-bit float. The clip
        // list scales the velocity in the engine, in 64 bits.
        let text = assert_clips_keep(&with_lead_clips(vec![shaped]), 5.0, 1e-6);
        assert!(text.contains("{ transpose: -3  gain: 0.6  fade_in: 1beats  fade_out: 2beats }"), "{text}");
    }

    #[test]
    fn a_track_with_one_clip_over_the_whole_song_is_written_the_short_way() {
        let text = small_song().to_song_text().unwrap();
        for line in ["  bass_sound plays bass_notes\n", "  lead_sound plays lead_notes ->", "  pad_sound plays pad_notes\n"] {
            assert!(text.contains(line), "missing `{line}` in\n{text}");
        }
        assert!(!text.contains(" at bar("), "{text}");
    }

    #[test]
    fn the_demo_lead_is_one_clip_from_bar_8() {
        let text = crate::project::default_session().to_song_text().unwrap();
        assert!(text.contains("  lead_sound plays [\n    lead_notes at bar(8) for 8bars,\n  ] -> chorus("), "{text}");
    }

    #[test]
    fn a_clip_shorter_than_its_phrase_stops_at_its_end_in_the_bounce() {
        let cut = with_lead_clips(vec![phrase_clip(1, 0.0, 0.25)]);
        let own = with_lead_clips(vec![clip(1, 0.0, 0.25, false, vec![note(72, 0.0, 1.0, 0.9)])]);
        let (a, b) = (render(&cut.to_lace().unwrap(), 3.0), render(&own.to_lace().unwrap(), 3.0));
        assert_eq!(worst(&a, &b), 0.0, "the phrase plays past the end of its clip\n{}", cut.to_lace().unwrap());
    }

    const SEQUENCED: &str = r#"const BPM = 120
synth lead_synth = saw(@pitch)
pattern hook = { C5:4 >> E5:4 }
pattern gap = { r:1 }
track lead { lead_synth plays hook >> gap >> hook }
section main { lead:3bars }
song tune { ctx tempo = BPM  structure { main } }
play(tune)
"#;

    #[test]
    fn a_hand_written_sequence_of_phrases_reads_as_clips_and_writes_as_a_list() {
        let song = read(SEQUENCED);
        let places: Vec<_> = lead_by_ident(&song).clips.iter().map(|c| (c.start_bars, c.pattern_id.is_some())).collect();
        assert_eq!(places, [(0.0, true), (1.5, true)]);
        let text = song.to_song_text().unwrap();
        assert!(text.contains("  lead_synth plays [\n    hook at bar(0) for 1bars,\n    hook at beat(6) for 1bars,\n  ]"), "{text}");
        assert_eq!(read(&text).to_song_text().unwrap(), text);
    }

    fn lead_by_ident(song: &Session) -> &Track {
        song.tracks.iter().find(|t| t.name == "lead").expect("a track called lead")
    }

    #[test]
    fn a_clip_of_a_pattern_that_does_not_exist_is_an_error_with_its_line() {
        let text = with_lead_clips(vec![phrase_clip(1, 0.0, 1.0), phrase_clip(2, 2.0, 1.0)])
            .to_song_text()
            .unwrap()
            .replacen("    hook at bar(2)", "    hok at bar(2)", 1);
        let line = text.lines().position(|l| l.starts_with("    hok at")).unwrap() + 1;
        assert_eq!(
            import_lace_source(&text, None).unwrap_err(),
            format!("line {line}:5: In track `lead`, a clip plays `hok`, but the song has no pattern `hok`. Declare it with `pattern hok = {{ … }}`.")
        );
    }

    #[test]
    fn a_clip_of_no_length_or_before_the_song_is_an_error_with_its_line() {
        let text = with_lead_clips(vec![phrase_clip(1, 2.0, 1.0)]).to_song_text().unwrap();
        let line = text.lines().position(|l| l.starts_with("    hook at")).unwrap() + 1;
        let zero = text.replace("hook at bar(2) for 1bars", "hook at bar(2) for 0bars");
        assert_eq!(
            import_lace_source(&zero, None).unwrap_err(),
            format!("line {line}:24: The clip `hook` of track `lead` lasts no time. Give it a length above 0, such as `for 4bars`.")
        );
        let early = text.replace("hook at bar(2)", "hook at bar(-2)");
        assert_eq!(
            import_lace_source(&early, None).unwrap_err(),
            format!("line {line}:13: The clip `hook` of track `lead` starts at `bar(-2)`, before the start of the song. The song starts at `bar(0)`.")
        );
    }
}

/// What a musician sets that the song text carries: each field set on the
/// demo song reads back the same, and the text read back writes the same
/// text again.
#[cfg(test)]
mod fields {
    use crate::lace_import::import_lace_source;
    use crate::project::default_session;
    use crate::session::{LoopRegion, Marker, Section, Session, Track};

    type Check = fn(&Session) -> String;

    fn track<'s>(s: &'s Session, name: &str) -> Option<&'s Track> {
        s.tracks.iter().find(|t| t.name == name)
    }

    fn cases() -> Vec<(&'static str, fn(&mut Session), Check)> {
        vec![
            ("track mute", |s| s.tracks[1].muted = true, |s| format!("{:?}", track(s, "Bass").map(|t| t.muted))),
            ("track solo", |s| s.tracks[4].solo = true, |s| format!("{:?} tracks {}", track(s, "Lead").map(|t| t.solo), s.tracks.len())),
            ("track pan", |_| {}, |s| format!("{:?}", track(s, "Lead").map(|t| t.pan))),
            ("track volume", |_| {}, |s| format!("{:?}", track(s, "Lead").map(|t| t.volume))),
            ("track colour", |_| {}, |s| format!("{:?}", track(s, "Kick").map(|t| t.color.clone()))),
            ("track transpose", |s| s.tracks[1].transpose = 2, |s| format!("{:?}", track(s, "Bass").map(|t| t.transpose))),
            ("track delay", |s| s.tracks[1].delay_beats = 0.25, |s| format!("{:?}", track(s, "Bass").map(|t| t.delay_beats))),
            ("track swing", |_| {}, |s| format!("{:?}", track(s, "Hats").map(|t| t.swing))),
            ("track notes", |s| s.tracks[1].notes = Some("Play it softer".into()), |s| format!("{:?}", track(s, "Bass").map(|t| t.notes.clone()))),
            ("track icon", |s| s.tracks[1].icon = Some("🎸".into()), |s| format!("{:?}", track(s, "Bass").map(|t| t.icon.clone()))),
            ("track height", |s| s.tracks[1].height = Some(120.0), |s| format!("{:?}", track(s, "Bass").map(|t| t.height))),
            ("track locked", |s| s.tracks[1].locked = true, |s| format!("{:?}", track(s, "Bass").map(|t| t.locked))),
            ("track effects off", |s| s.tracks[1].fx_bypass = true, |s| format!("{:?}", track(s, "Bass").map(|t| (t.fx_bypass, t.effects.len())))),
            ("one effect off", |s| s.tracks[1].effects[1].enabled = false, |s| format!("{:?}", track(s, "Bass").map(|t| t.effects.iter().map(|e| (e.kind.clone(), e.enabled)).collect::<Vec<_>>()))),
            ("solo safe", |s| s.tracks[1].solo_defeat = true, |s| format!("{:?}", track(s, "Bass").map(|t| t.solo_defeat))),
            ("track effects", |_| {}, |s| format!("{:?}", track(s, "Kick").map(|t| t.effects.iter().map(|e| e.kind.clone()).collect::<Vec<_>>()))),
            ("group", |s| {
                let mut group = crate::project::base_track(20, "Drums", "");
                group.is_group = true;
                s.tracks.insert(0, group);
                for t in s.tracks.iter_mut().filter(|t| t.name == "Kick" || t.name == "Hats") { t.group_id = Some(20); }
            }, |s| format!("group {:?} members {:?}", s.tracks.iter().find(|t| t.is_group).map(|t| t.name.clone()), s.tracks.iter().filter(|t| t.group_id.is_some()).map(|t| t.name.clone()).collect::<Vec<_>>())),
            ("collapsed group", |s| {
                let mut group = crate::project::base_track(20, "Drums", "");
                group.is_group = true;
                group.collapsed = true;
                s.tracks.insert(0, group);
                s.tracks[1].group_id = Some(20);
            }, |s| format!("{:?}", s.tracks.iter().find(|t| t.is_group).map(|t| t.collapsed))),
            ("tempo changes", |s| s.tempo_changes = vec![crate::session::TempoChange { bar: 8.0, bpm: 98.0, time_signature: None }, crate::session::TempoChange { bar: 12.0, bpm: 98.0, time_signature: Some((3, 4)) }], |s| format!("{:?}", s.tempo_changes)),
            ("markers", |s| s.markers = vec![Marker { id: 1, bar: 8.0, name: "Drop".into(), color: None }], |s| format!("{:?}", s.markers.iter().map(|m| (m.bar, m.name.clone())).collect::<Vec<_>>())),
            ("loop region", |s| s.loop_region = Some(LoopRegion { start_beats: 0.0, end_beats: 16.0, enabled: true }), |s| format!("{:?}", s.loop_region)),
            ("sections", |s| s.sections = vec![Section { name: "Intro".into(), start_bar: 0.0, length_bars: 8.0, track_overrides: Default::default() }, Section { name: "Drop".into(), start_bar: 8.0, length_bars: 8.0, track_overrides: Default::default() }], |s| format!("{:?}", s.sections.iter().map(|x| (x.name.clone(), x.start_bar)).collect::<Vec<_>>())),
            ("clip name", |s| s.tracks[4].clips[0].name = Some("Hook".into()), |s| format!("{:?}", track(s, "Lead").map(|t| t.clips.iter().map(|c| c.name.clone()).collect::<Vec<_>>()))),
            ("clip colour", |s| s.tracks[4].clips[0].color = Some("#fff".into()), |s| format!("{:?}", track(s, "Lead").map(|t| t.clips.iter().map(|c| c.color.clone()).collect::<Vec<_>>()))),
            ("clip place", |_| {}, |s| format!("{:?}", track(s, "Lead").map(|t| t.clips.iter().map(|c| (c.start_bars, c.length_bars, c.loop_clip)).collect::<Vec<_>>()))),
            ("clip mute", |s| s.tracks[4].clips[0].muted = true, |s| format!("{:?}", track(s, "Lead").map(|t| t.clips.iter().map(|c| c.muted).collect::<Vec<_>>()))),
            ("clip loop", |s| { s.tracks[4].clips[0].loop_clip = true; s.tracks[4].clips[0].loop_unit_beats = Some(6.0); }, |s| format!("{:?}", track(s, "Lead").map(|t| t.clips.iter().map(|c| (c.loop_clip, c.loop_unit_beats)).collect::<Vec<_>>()))),
            ("clip transpose", |s| s.tracks[4].clips[0].transpose = -2, |s| format!("{:?}", track(s, "Lead").map(|t| t.clips.iter().map(|c| c.transpose).collect::<Vec<_>>()))),
            ("clip gain", |s| s.tracks[4].clips[0].gain = 0.5, |s| format!("{:?}", track(s, "Lead").map(|t| t.clips.iter().map(|c| c.gain).collect::<Vec<_>>()))),
            ("clip fades", |s| { s.tracks[4].clips[0].fade_in_beats = 2.0; s.tracks[4].clips[0].fade_out_beats = 0.5; }, |s| format!("{:?}", track(s, "Lead").map(|t| t.clips.iter().map(|c| (c.fade_in_beats, c.fade_out_beats)).collect::<Vec<_>>()))),
            ("clip note", |s| s.tracks[4].clips[0].comment = Some("Try it \"softer\"".into()), |s| format!("{:?}", track(s, "Lead").map(|t| t.clips.iter().map(|c| c.comment.clone()).collect::<Vec<_>>()))),
            ("clip locked", |s| s.tracks[4].clips[0].locked = true, |s| format!("{:?}", track(s, "Lead").map(|t| t.clips.iter().map(|c| c.locked).collect::<Vec<_>>()))),
            ("clip notes", |_| {}, |s| format!("{:?}", track(s, "Lead").map(|t| t.clips.iter().map(|c| c.notes.iter().map(|n| (n.pitch, n.start_beats, n.length_beats)).collect::<Vec<_>>()).collect::<Vec<_>>()))),
            ("clip canvas place", |s| s.tracks[4].clips[0].canvas_y = Some(40.0), |s| format!("{:?}", track(s, "Lead").map(|t| t.clips.iter().map(|c| c.canvas_y).collect::<Vec<_>>()))),
            ("title", |_| {}, |s| format!("{:?}", s.title)),
            ("author", |s| s.author = Some("Ada".into()), |s| format!("{:?}", s.author)),
            ("song notes", |s| s.notes = Some("Mix at -14 LUFS".into()), |s| format!("{:?}", s.notes)),
            ("global swing", |s| s.swing = 0.2, |s| format!("{:?}", s.swing)),
            ("master volume", |s| s.master_volume = 0.8, |s| format!("{:?}", s.master_volume)),
            ("master pan", |s| s.master_pan = 0.2, |s| format!("{:?}", s.master_pan)),
            ("master effects", |_| {}, |s| format!("{:?}", s.master_effects.iter().map(|e| e.kind.clone()).collect::<Vec<_>>())),
            ("metronome volume", |s| s.metronome_volume = 0.9, |s| format!("{:?}", s.metronome_volume)),
            ("ducks", |_| {}, |s| {
                let name = |end: &str| s.tracks.iter().find(|t| format!("t_{}", t.id) == end).map_or(end.to_string(), |t| t.name.clone());
                format!("{:?}", s.ducks.iter().map(|d| (name(&d.trigger), name(&d.target))).collect::<Vec<_>>())
            }),
        ]
    }

    /// The fields the text leaves out, each with the reason.
    const LEFT_OUT: &[(&str, &str)] = &[
        ("track height", "View state. It does not change the song."),
        ("track locked", "View state. It does not change the song."),
        ("loop region", "View state. It does not change the song."),
        ("metronome volume", "View state. The song text never plays the metronome."),
        ("global swing", "The writer folds it into the swing of each track."),
        ("master pan", "The writer folds it into the pan of each track."),
        ("author", "The language has no form for it."),
        ("song notes", "The language has no form for it."),
        ("clip canvas place", "View state. It does not change the song."),
    ];

    #[test]
    fn the_song_text_keeps_what_a_musician_sets() {
        let mut lost = Vec::new();
        for (field, set, read) in cases() {
            if LEFT_OUT.iter().any(|(name, _)| *name == field) {
                continue;
            }
            let mut song = default_session();
            set(&mut song);
            let text = song.to_song_text().expect("write");
            let back = import_lace_source(&text, None).expect("read");
            let (want, got) = (read(&song), read(&back));
            if want != got {
                lost.push(format!("{field}: {want} -> {got}"));
            }
            if back.to_song_text().expect("write again") != text {
                lost.push(format!("{field}: a second write changes the text"));
            }
        }
        assert!(lost.is_empty(), "the song text loses:\n{}", lost.join("\n"));
    }

    #[test]
    fn every_field_left_out_is_a_field_of_the_check() {
        let fields: Vec<_> = cases().into_iter().map(|(field, _, _)| field).collect();
        for (name, _) in LEFT_OUT {
            assert!(fields.contains(name), "{name} is not a field");
        }
    }
}

/// Songs with tempo and meter changes: the text writes each change as one
/// line, each track once, and plays what the app's bounce plays.
#[cfg(test)]
mod tempo_lines {
    use crate::lace_import::import_lace_source;
    use crate::project::{clip, fx, note};
    use crate::session::{AutoPoint, Bus, CurveKind, Duck, Send, Session, TempoChange};

    /// The tolerance of the clip tests: the bounce writes each velocity as a
    /// 32-bit float, and the engine scales a velocity in 64 bits.
    const TOLERANCE: f32 = 1e-6;

    fn read(text: &str) -> Session {
        import_lace_source(text, None).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    /// The samples the text plays, for as long as the bounce lasts.
    fn heard(text: &str, frames: usize) -> Vec<f32> {
        let config = lovelace::RenderConfig {
            sample_rate: crate::audio::SAMPLE_RATE as f64,
            duration_seconds: frames as f64 / crate::audio::SAMPLE_RATE as f64,
            channels: 2,
            rng_seed: None,
        };
        lovelace::render_to_samples_capped(text, &config).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    /// How far the samples `text` plays are from the app's bounce of `song`.
    fn off_from_bounce(song: &Session, text: &str) -> f32 {
        let bounce = crate::mixdown::render_mix(song, &std::env::temp_dir(), None).expect("bounce");
        assert!(bounce.iter().any(|x| x.abs() > 1e-3), "the song is silent\n{text}");
        let played = heard(text, bounce.len() / 2);
        let n = bounce.len().min(played.len());
        bounce[..n].iter().zip(&played[..n]).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max)
    }

    fn change(bar: f64, bpm: f64) -> TempoChange {
        TempoChange { bar, bpm, time_signature: None }
    }

    /// Each track as the mixer and the arrangement show it.
    fn tracks_of(song: &Session) -> String {
        let rows: Vec<String> = song
            .tracks
            .iter()
            .filter(|t| !t.is_group)
            .map(|t| {
                let effects: Vec<_> = t.effects.iter().map(|e| (e.kind.clone(), e.params.clone(), e.param_automation.len())).collect();
                let clips: Vec<_> = t
                    .clips
                    .iter()
                    .map(|c| {
                        let notes: Vec<_> = c.notes.iter().map(|n| (n.pitch, n.start_beats, n.length_beats)).collect();
                        (c.start_bars, c.length_bars, c.loop_clip, c.loop_unit_beats, notes)
                    })
                    .collect();
                let mut automation: Vec<_> = t.automation.iter().map(|(k, v)| (k.clone(), v.len())).collect();
                automation.sort();
                format!(
                    "{} {} vol {} pan {} delay {} fx {effects:?} auto {automation:?} clips {clips:?}",
                    t.name, t.instrument, t.volume, t.pan, t.delay_beats
                )
            })
            .collect();
        rows.join("\n")
    }

    /// The text has one line per change and each track once. It reads back
    /// with the same changes and tracks, plays what the bounce plays, and a
    /// second write gives the same text.
    fn assert_keeps(song: &Session) -> String {
        assert_keeps_within(song, TOLERANCE)
    }

    fn assert_keeps_within(song: &Session, tolerance: f32) -> String {
        let text = song.to_song_text().unwrap();
        assert!(!text.contains("_seg"), "a track is written in parts\n{text}");
        for track in song.tracks.iter().filter(|t| !t.is_group) {
            let declared = text.matches(&format!("\"{}\" {{", track.name)).count() + text.matches(&format!("track {} {{", track.name.to_lowercase())).count();
            assert_eq!(declared, 1, "track {} is not declared once\n{text}", track.name);
        }
        let back = read(&text);
        assert_eq!(format!("{:?}", back.tempo_changes), format!("{:?}", song.tempo_changes), "\n{text}");
        assert_eq!(tracks_of(&back), tracks_of(song), "the tracks changed on the way back\n{text}");
        let off = off_from_bounce(song, &text);
        assert!(off <= tolerance, "the text plays other samples than the bounce, by up to {off}\n{text}");
        let again = back.to_song_text().unwrap();
        assert_eq!(again, text, "a second write changed the text\n--- first ---\n{text}\n--- second ---\n{again}");
        text
    }

    /// `small_song` over four bars, every clip looped: a bass, a lead with a
    /// filter, a drive, a fader and a pan, and a chord pad.
    fn four_bars() -> Session {
        let mut song = super::round_trip::small_song();
        for track in song.tracks.iter_mut() {
            track.clips[0].length_bars = 4.0;
            track.clips[0].loop_clip = true;
        }
        song
    }

    fn with_change(mut song: Session) -> Session {
        song.tempo_changes = vec![change(2.0, 90.0)];
        song
    }

    #[test]
    fn a_tempo_change_is_one_line_and_each_track_is_written_once() {
        let text = assert_keeps(&with_change(four_bars()));
        assert!(text.contains("ctx time = 4/4\n\ntempo 90 at bar(2)\n\n"), "{text}");
        assert!(text.contains("track lead \"Lead\" {\n  lead_sound plays [\n    lead_notes at bar(0) for 4bars { loop: true },\n  ]"), "{text}");
    }

    #[test]
    fn a_song_without_tempo_changes_has_no_tempo_line() {
        let text = four_bars().to_song_text().unwrap();
        assert!(!text.contains("\ntempo "), "{text}");
    }

    #[test]
    fn two_tempo_changes_are_two_lines() {
        let mut song = four_bars();
        song.tempo_changes = vec![change(1.0, 90.0), change(3.0, 140.0)];
        let text = assert_keeps(&song);
        assert!(text.contains("tempo 90 at bar(1)\ntempo 140 at bar(3)\n"), "{text}");
    }

    #[test]
    fn a_meter_change_is_a_time_line_and_keeps_the_tempo() {
        let mut song = four_bars();
        song.tempo_changes = vec![TempoChange { bar: 2.0, bpm: 120.0, time_signature: Some((3, 4)) }];
        let text = assert_keeps(&song);
        assert!(text.contains("\ntime 3/4 at bar(2)\n"), "{text}");
        assert!(!text.contains("\ntempo 120"), "{text}");
    }

    #[test]
    fn a_tempo_and_a_meter_change_on_one_bar_read_back_as_one_change() {
        let mut song = four_bars();
        song.tempo_changes = vec![TempoChange { bar: 2.0, bpm: 100.0, time_signature: Some((3, 4)) }];
        let text = assert_keeps(&song);
        assert!(text.contains("tempo 100 at bar(2)\ntime 3/4 at bar(2)\n"), "{text}");
    }

    #[test]
    fn a_change_inside_a_clip_keeps_the_clip_whole() {
        let mut song = with_change(four_bars());
        song.tracks[1].clips = vec![clip(20, 1.0, 2.0, false, vec![note(72, 0.0, 6.0, 0.9), note(76, 6.0, 1.0, 0.7)])];
        let text = assert_keeps(&song);
        assert!(text.contains("    lead_notes at bar(1) for 2bars,\n"), "{text}");
    }

    #[test]
    fn a_looped_clip_runs_across_a_change() {
        let mut song = with_change(four_bars());
        song.tracks[1].clips[0].loop_unit_beats = Some(3.0);
        let text = assert_keeps(&song);
        assert!(text.contains("lead_notes at bar(0) for 4bars { loop: true },"), "{text}");
    }

    #[test]
    fn a_reverb_tail_rings_across_a_change() {
        let mut song = with_change(four_bars());
        song.tracks[1].effects.push(fx("reverb", &[0.5, 0.4, 1.0]));
        assert_keeps(&song);
    }

    #[test]
    fn a_compressor_keeps_its_state_across_a_change() {
        let mut song = with_change(four_bars());
        song.tracks[2].effects = vec![fx("compress", &[-24.0, 4.0, 0.005, 0.1])];
        assert_keeps(&song);
    }

    #[test]
    fn a_delay_in_beats_on_a_track_follows_a_change() {
        let mut song = with_change(four_bars());
        // The free time is the length of the beat at the song's first tempo.
        song.tracks[1].effects.push(fx("delay", &[0.5, 0.4, 0.5, 1.0]));
        let text = assert_keeps(&song);
        assert!(text.contains("delay(1.0beats, 0.4, 0.5)"), "{text}");
    }

    #[test]
    fn a_delay_in_beats_on_a_bus_follows_a_change() {
        let mut song = with_change(four_bars());
        song.buses = vec![Bus { id: 1, name: "Echo".into(), effects: vec![fx("delay", &[0.25, 0.4, 0.5, 0.5])], modified: true, ..Default::default() }];
        song.tracks[1].sends = vec![Send { bus: "Echo".into(), gain_db: Some(-6.0), ..Default::default() }];
        assert_keeps(&song);
    }

    fn ramp(from: f64, to: f64, start: f64, end: f64) -> Vec<AutoPoint> {
        vec![
            AutoPoint { beat: start, value: from, curve: CurveKind::Linear },
            AutoPoint { beat: end, value: to, curve: CurveKind::Linear },
        ]
    }

    #[test]
    fn an_effect_curve_across_a_change_follows_it() {
        let mut song = with_change(four_bars());
        song.tracks[1].effects[0].param_automation.insert(0, ramp(400.0, 4000.0, 4.0, 14.0));
        assert_keeps(&song);
    }

    #[test]
    fn a_fader_curve_across_a_change_is_written_and_follows_it() {
        let mut song = with_change(four_bars());
        // The curve sets the level, so the fader's own level is left at 1.
        song.tracks[1].volume = 1.0;
        song.tracks[1].automation.insert("volume".into(), ramp(0.2, 1.0, 2.0, 14.0));
        // The engine and the bounce's mixer step a fader curve in different
        // ways. In a song without a tempo change they differ by 4.4e-4 too.
        let text = assert_keeps_within(&song, 1e-3);
        assert!(text.contains("lead:4bars |> fader(line {"), "{text}");
    }

    #[test]
    fn a_duck_across_a_change_dips_like_the_bounce() {
        let mut song = with_change(four_bars());
        song.ducks = vec![Duck { trigger: "t_1".into(), trigger_pad: None, target: "t_3".into(), amount_db: -9.0, attack_ms: Some(2.0), release_ms: Some(80.0), source: None, modified: true }];
        assert_keeps(&song);
    }

    #[test]
    fn a_track_delay_is_a_setting_and_keeps_the_clips() {
        let mut song = four_bars();
        song.tracks[0].delay_beats = 0.25;
        let text = assert_keeps(&song);
        assert!(text.contains("  delay: 0.25beats\n"), "{text}");
        assert!(text.contains("    bass_notes at bar(0) for 4bars { loop: true },\n"), "{text}");
    }

    #[test]
    fn a_track_delay_below_0_and_a_tempo_change_keep_the_clips() {
        let mut song = with_change(four_bars());
        song.tracks[0].delay_beats = -0.5;
        song.tracks[0].clips[0].start_bars = 1.0;
        song.tracks[0].clips[0].length_bars = 3.0;
        let text = assert_keeps(&song);
        assert!(text.contains("  delay: -0.5beats\n"), "{text}");
    }
}
