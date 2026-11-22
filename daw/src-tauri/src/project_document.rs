//! Canonical project persistence. Session is only a selected-song projection.
use serde::{Deserialize, Serialize};
use crate::session::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectDocument {
    pub schema_version: u32,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    pub patterns: Vec<Pattern>,
    pub instruments: Vec<InstrumentDefinition>,
    pub imports: Vec<LaceImport>,
    pub graph_synths: Vec<GraphSynth>,
    pub songs: Vec<SongDocument>,
    pub next_song_id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loose_placements: Option<Vec<LoosePlacement>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoosePlacement {
    pub id: u32,
    pub canvas_position: CanvasPosition,
    pub clip: Clip,
    pub beats_per_bar: f64,
    #[serde(default)]
    pub source_song_id: Option<u32>,
    #[serde(default)]
    pub source_track_id: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SongDocument {
    pub id: u32,
    pub name: String,
    pub canvas_position: CanvasPosition,
    pub bpm: f64,
    pub time_signature: (u8, u8),
    pub tracks: Vec<Track>,
    #[serde(default = "unity")]
    pub master_volume: f64,
    #[serde(default)]
    pub master_pan: f64,
    #[serde(default)]
    pub swing: f64,
    #[serde(default)]
    pub markers: Vec<Marker>,
    #[serde(default = "metronome_level")]
    pub metronome_volume: f64,
    #[serde(default)]
    pub master_effects: Vec<EffectSpec>,
    #[serde(default)]
    pub loop_region: Option<LoopRegion>,
    #[serde(default)]
    pub master_automation_view: Option<String>,
    #[serde(default)]
    pub master_fx_bypass: bool,
    #[serde(default)]
    pub master_automation: std::collections::HashMap<String, Vec<AutoPoint>>,
    #[serde(default)]
    pub master_muted: bool,
    #[serde(default)]
    pub preserved: PreservedLace,
    #[serde(default)]
    pub tempo_changes: Vec<TempoChange>,
    #[serde(default)]
    pub effect_chains: Vec<EffectChain>,
    #[serde(default)]
    pub sections: Vec<Section>,
    #[serde(default)]
    pub buses: Vec<Bus>,
    #[serde(default)]
    pub master_mix: Vec<MasterMixEntry>,
    #[serde(default)]
    pub ducks: Vec<Duck>,
}

fn unity() -> f64 { 1.0 }
fn metronome_level() -> f64 { 0.5 }

impl From<Session> for ProjectDocument {
    fn from(session: Session) -> Self {
        let name = session.preserved.song_name.clone().or_else(|| session.title.clone()).unwrap_or_else(|| "Song 1".into());
        // Mirror the frontend's normalized phrase grid without manufacturing
        // shared definitions here: each standalone legacy clip will get a card.
        let mut positions = session.patterns.iter().enumerate().map(|(index, pattern)| {
            pattern.canvas_position.clone().unwrap_or(CanvasPosition {
                x: (index % 4) as f64 * 240.0, y: (index / 4) as f64 * 160.0,
            })
        }).collect::<Vec<_>>();
        for clip in session.tracks.iter().flat_map(|track| &track.clips) {
            if clip.pattern_id.is_some_and(|id| session.patterns.iter().any(|pattern| pattern.id == id)) { continue; }
            let index = positions.len();
            positions.push(CanvasPosition { x: (index % 4) as f64 * 240.0, y: (index / 4) as f64 * 160.0 });
        }
        let canvas_position = if positions.is_empty() { CanvasPosition { x: 0.0, y: 0.0 } }
            else { CanvasPosition {
                x: positions.iter().map(|position| position.x).fold(f64::INFINITY, f64::min),
                y: positions.iter().map(|position| position.y + 126.0).fold(f64::NEG_INFINITY, f64::max) + 28.0,
            } };
        Self {
            schema_version: 2, next_song_id: 2,
            loose_placements: None,
            patterns: session.patterns,
            instruments: session.instruments,
            imports: session.imports,
            graph_synths: session.graph_synths,
            title: session.title,
            author: session.author,
            notes: session.notes,
            songs: vec![SongDocument { id: 1, name, canvas_position,
                bpm: session.bpm,
                time_signature: session.time_signature,
                tracks: session.tracks,
                master_volume: session.master_volume,
                master_pan: session.master_pan,
                swing: session.swing,
                markers: session.markers,
                metronome_volume: session.metronome_volume,
                master_effects: session.master_effects,
                loop_region: session.loop_region,
                master_automation_view: session.master_automation_view,
                master_fx_bypass: session.master_fx_bypass,
                master_automation: session.master_automation,
                master_muted: session.master_muted,
                preserved: session.preserved,
                tempo_changes: session.tempo_changes,
                effect_chains: session.effect_chains,
                sections: session.sections,
                buses: session.buses,
                master_mix: session.master_mix,
                ducks: session.ducks,
            }],
        }
    }
}

impl ProjectDocument {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != 2 { return Err(format!("unsupported project schema {}", self.schema_version)); }
        if self.songs.is_empty() { return Err("project must contain a song".into()); }
        let mut ids = std::collections::HashSet::new();
        for song in &self.songs {
            if !ids.insert(song.id) { return Err(format!("duplicate song id {}", song.id)); }
            if song.id >= self.next_song_id { return Err("next_song_id must exceed every song id".into()); }
        }
        for pattern in &self.patterns {
            if let Some(id) = pattern.instrument_id {
                if !self.instruments.iter().any(|instrument| instrument.id == id) {
                    return Err(format!("phrase {} references missing instrument {id}", pattern.id));
                }
            }
        }
        for placement in self.loose_placements.iter().flatten() {
            if let Some(id) = placement.clip.pattern_id {
                if !self.patterns.iter().any(|pattern| pattern.id == id) {
                    return Err(format!("loose occurrence {} references missing phrase {id}", placement.id));
                }
            }
        }
        for song in &self.songs {
            for track in &song.tracks {
                if let Some(id) = track.effect_chain_id {
                    if !song.effect_chains.iter().any(|chain| chain.id == id) {
                        return Err(format!("song {} references missing effect chain {id}", song.id));
                    }
                }
                for clip in &track.clips {
                    if let Some(id) = clip.pattern_id {
                        if !self.patterns.iter().any(|pattern| pattern.id == id) {
                            return Err(format!("song {} clip {} references missing phrase {id}", song.id, clip.id));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// The session of one song, as the app builds it to play the song.
    pub fn project_song_session(&self, song_id: u32) -> Result<Session, String> {
        let song = self.songs.iter().find(|song| song.id == song_id).ok_or_else(|| format!("song {song_id} not found"))?;
        Ok(Session {
            bpm: song.bpm.clone(),
            time_signature: song.time_signature.clone(),
            tracks: song.tracks.clone(),
            master_volume: song.master_volume.clone(),
            master_pan: song.master_pan.clone(),
            swing: song.swing.clone(),
            markers: song.markers.clone(),
            title: self.title.clone(),
            author: self.author.clone(),
            notes: self.notes.clone(),
            metronome_volume: song.metronome_volume.clone(),
            master_effects: song.master_effects.clone(),
            loop_region: song.loop_region.clone(),
            master_automation_view: song.master_automation_view.clone(),
            master_fx_bypass: song.master_fx_bypass.clone(),
            master_automation: song.master_automation.clone(),
            master_muted: song.master_muted.clone(),
            imports: self.imports.clone(),
            preserved: song.preserved.clone(),
            patterns: self.patterns.clone(),
            instruments: self.instruments.clone(),
            tempo_changes: song.tempo_changes.clone(),
            effect_chains: song.effect_chains.clone(),
            sections: song.sections.clone(),
            buses: song.buses.clone(),
            master_mix: song.master_mix.clone(),
            ducks: song.ducks.clone(),
            graph_synths: self.graph_synths.clone(),
        })
    }
}

impl ProjectDocument {
    /// Puts `session` back as the song with `song_id`: the opposite of
    /// [`ProjectDocument::project_song_session`]. The song keeps its id, name
    /// and place on the canvas. The phrases, instruments, imports, graph
    /// synths, title, author and notes belong to the whole project, so they
    /// change for every song.
    pub fn replace_song(&mut self, song_id: u32, session: Session) -> Result<(), String> {
        let song = self.songs.iter_mut().find(|song| song.id == song_id).ok_or_else(|| format!("song {song_id} not found"))?;
        song.bpm = session.bpm;
        song.time_signature = session.time_signature;
        song.tracks = session.tracks;
        song.master_volume = session.master_volume;
        song.master_pan = session.master_pan;
        song.swing = session.swing;
        song.markers = session.markers;
        song.metronome_volume = session.metronome_volume;
        song.master_effects = session.master_effects;
        song.loop_region = session.loop_region;
        song.master_automation_view = session.master_automation_view;
        song.master_fx_bypass = session.master_fx_bypass;
        song.master_automation = session.master_automation;
        song.master_muted = session.master_muted;
        song.preserved = session.preserved;
        song.tempo_changes = session.tempo_changes;
        song.effect_chains = session.effect_chains;
        song.sections = session.sections;
        song.buses = session.buses;
        song.master_mix = session.master_mix;
        song.ducks = session.ducks;
        self.title = session.title;
        self.author = session.author;
        self.notes = session.notes;
        self.imports = session.imports;
        self.patterns = session.patterns;
        self.instruments = session.instruments;
        self.graph_synths = session.graph_synths;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_song_is_below_explicit_and_future_phrase_cards() {
        let mut session = crate::project::blank_session();
        let empty = ProjectDocument::from(session.clone());
        assert_eq!(empty.songs[0].canvas_position.y, 0.0);
        session.patterns = vec![Pattern { id: 1, canvas_position: Some(CanvasPosition { x: 30.0, y: 400.0 }), ..Default::default() }];
        let positioned = ProjectDocument::from(session);
        assert_eq!(positioned.songs[0].canvas_position.x, 30.0);
        assert_eq!(positioned.songs[0].canvas_position.y, 554.0);
        let mut raw = crate::project::default_session();
        raw.patterns.clear();
        for clip in raw.tracks.iter_mut().flat_map(|track| &mut track.clips) { clip.pattern_id = None; }
        let count = raw.tracks.iter().map(|track| track.clips.len()).sum::<usize>();
        let migrated = ProjectDocument::from(raw);
        assert_eq!(migrated.songs[0].canvas_position.y, ((count - 1) / 4) as f64 * 160.0 + 154.0);
        let saved = serde_json::to_value(&positioned).unwrap();
        let loaded: ProjectDocument = serde_json::from_value(saved).unwrap();
        assert_eq!(loaded.songs[0].canvas_position.y, 554.0);
    }

    #[test]
    fn loose_occurrence_roundtrips_and_absent_field_remains_absent() {
        let mut document = ProjectDocument::from(crate::project::blank_session());
        let raw = serde_json::to_value(&document).unwrap();
        assert!(raw.get("loose_placements").is_none());
        let restored: ProjectDocument = serde_json::from_value(raw).unwrap();
        assert!(restored.loose_placements.is_none());
        let mut clip = Clip::default();
        clip.canvas_y = Some(77.0);
        clip.transpose = 3;
        document.loose_placements = Some(vec![LoosePlacement {
            id: 5, canvas_position: CanvasPosition { x: 12.0, y: 30.0 },
            clip, beats_per_bar: 3.0, source_song_id: Some(1), source_track_id: Some(8),
        }]);
        let path = std::env::temp_dir().join(format!("lovelace_loose_{}.lvld", std::process::id()));
        crate::project::ProjectFile::new(document).save(&path).unwrap();
        let loaded = crate::project::ProjectFile::load(&path).unwrap().project;
        std::fs::remove_file(path).ok();
        let occurrence = &loaded.loose_placements.as_ref().unwrap()[0];
        assert_eq!(occurrence.beats_per_bar, 3.0);
        assert_eq!(occurrence.clip.canvas_y, Some(77.0));
        assert_eq!(occurrence.clip.transpose, 3);
        assert_eq!(occurrence.source_track_id, Some(8));
        document = loaded;
        document.loose_placements = Some(vec![]);
        let empty: ProjectDocument = serde_json::from_value(serde_json::to_value(document).unwrap()).unwrap();
        assert_eq!(empty.loose_placements.unwrap().len(), 0);
    }

    #[test]
    fn legacy_projection_preserves_every_session_field() {
        let session = crate::project::default_session();
        let document = ProjectDocument::from(session.clone());
        document.validate().unwrap();
        assert_eq!(serde_json::to_value(&session).unwrap(),
            serde_json::to_value(document.project_song_session(1).unwrap()).unwrap());
        assert_eq!(document.next_song_id, 2);
        assert_eq!(document.songs[0].canvas_position.x, 0.0);
    }

    #[test]
    fn two_song_file_preserves_shared_assets_and_independent_render_state() {
        let mut document = ProjectDocument::from(crate::project::default_session());
        document.songs[0].tracks.truncate(1);
        document.songs[0].tracks[0].clips.truncate(1);
        let clip = &mut document.songs[0].tracks[0].clips[0];
        document.patterns = vec![Pattern { id: 80, notes: clip.notes.clone(), length_beats: 4.0,
            instrument_id: Some(90), ..Default::default() }];
        document.instruments = vec![InstrumentDefinition { id: 90, name: "Shared".into(),
            expression: "sine(@pitch)".into(), kind: InstrumentKind::Melodic }];
        clip.pattern_id = Some(80);
        let mut second = document.songs[0].clone();
        second.id = 2;
        second.name = "Second".into();
        second.bpm = 93.0;
        second.tracks[0].id = 900;
        second.tracks[0].clips[0].start_bars = 3.0;
        document.songs.push(second);
        document.next_song_id = 3;
        let path = std::env::temp_dir().join(format!("lovelace_two_song_{}.lvld", std::process::id()));
        crate::project::ProjectFile::new(document.clone()).save(&path).unwrap();
        let loaded = crate::project::ProjectFile::load(&path).unwrap().project;
        let raw: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        std::fs::remove_file(path).ok();
        assert!(raw.get("session").is_none());
        assert!(raw["project"]["songs"][0].get("patterns").is_none());
        assert_eq!(serde_json::to_value(&loaded).unwrap(), serde_json::to_value(&document).unwrap());
        let first = loaded.project_song_session(1).unwrap();
        let second = loaded.project_song_session(2).unwrap();
        assert_ne!(first.bpm, second.bpm);
        assert_ne!(first.tracks[0].id, second.tracks[0].id);
        assert_eq!(first.patterns[0].id, second.patterns[0].id);
        assert_eq!(second.tracks[0].clips[0].start_bars, 3.0);
        assert!(loaded.project_song_session(3).is_err());
    }

    #[test]
    fn project_rejects_ambiguous_song_and_dangling_asset_references() {
        let mut document = ProjectDocument::from(crate::project::default_session());
        document.songs.push(document.songs[0].clone());
        assert!(document.validate().is_err());
        document.songs.pop();
        document.songs[0].tracks[0].clips[0].pattern_id = Some(u32::MAX);
        assert!(document.validate().is_err());
    }

    #[test]
    fn a_song_put_back_unchanged_leaves_the_project_unchanged() {
        let mut document = ProjectDocument::from(crate::project::default_session());
        let mut second = document.songs[0].clone();
        second.id = 2;
        second.name = "Second".into();
        second.bpm = 93.0;
        document.songs.push(second);
        document.next_song_id = 3;
        let before = serde_json::to_value(&document).unwrap();
        let session = document.project_song_session(2).unwrap();
        document.replace_song(2, session).unwrap();
        assert_eq!(serde_json::to_value(&document).unwrap(), before);
    }

    #[test]
    fn a_changed_song_replaces_only_that_song() {
        let mut document = ProjectDocument::from(crate::project::default_session());
        let mut second = document.songs[0].clone();
        second.id = 2;
        document.songs.push(second);
        document.next_song_id = 3;
        let mut session = document.project_song_session(2).unwrap();
        session.bpm = 140.0;
        document.replace_song(2, session).unwrap();
        assert_eq!(document.songs[1].bpm, 140.0);
        assert_ne!(document.songs[0].bpm, 140.0);
        assert!(document.replace_song(9, document.project_song_session(1).unwrap()).is_err());
    }
}
