use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::session::{Clip, Note, Session, Track};

pub const PROJECT_VERSION: u32 = 1;
pub const PROJECT_EXTENSION: &str = "lvld";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectFile {
    pub version: u32,
    pub session: Session,
}

#[derive(Debug)]
pub enum ProjectError {
    Io(std::io::Error),
    Json(serde_json::Error),
    UnsupportedVersion(u32),
}

impl std::fmt::Display for ProjectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProjectError::Io(e) => write!(f, "io: {e}"),
            ProjectError::Json(e) => write!(f, "json: {e}"),
            ProjectError::UnsupportedVersion(v) => {
                write!(f, "unsupported project version {v} (this build supports {PROJECT_VERSION})")
            }
        }
    }
}

impl std::error::Error for ProjectError {}

impl From<std::io::Error> for ProjectError {
    fn from(e: std::io::Error) -> Self {
        ProjectError::Io(e)
    }
}

impl From<serde_json::Error> for ProjectError {
    fn from(e: serde_json::Error) -> Self {
        ProjectError::Json(e)
    }
}

impl ProjectFile {
    pub fn new(session: Session) -> Self {
        Self {
            version: PROJECT_VERSION,
            session,
        }
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), ProjectError> {
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(path, json)?;
        Ok(())
    }

    pub fn load(path: impl AsRef<Path>) -> Result<Self, ProjectError> {
        let raw = std::fs::read_to_string(path)?;
        let project: ProjectFile = serde_json::from_str(&raw)?;
        if project.version > PROJECT_VERSION {
            return Err(ProjectError::UnsupportedVersion(project.version));
        }
        Ok(project)
    }
}

/// Default starter session for `New Project` — one track, one empty bar of bell.
pub fn default_session() -> Session {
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
                id: 1,
                start_bars: 0.0,
                length_bars: 1.0,
                pattern_id: None,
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
                        attributes: Default::default(),
                    },
                    Note {
                        pitch: 64,
                        start_beats: 1.0,
                        length_beats: 1.0,
                        velocity: 0.8,
                        muted: false,
                        attributes: Default::default(),
                    },
                    Note {
                        pitch: 67,
                        start_beats: 2.0,
                        length_beats: 2.0,
                        velocity: 0.8,
                        muted: false,
                        attributes: Default::default(),
                    },
                ],
                comment: None,
                audio: None,
            }],
        }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn unique_path() -> std::path::PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "lovelace_daw_test_{}_{}.{}",
            std::process::id(),
            id,
            PROJECT_EXTENSION
        ))
    }

    #[test]
    fn round_trip_default_session() {
        let session = default_session();
        let original = ProjectFile::new(session);
        let path = unique_path();

        original.save(&path).unwrap();
        let loaded = ProjectFile::load(&path).unwrap();
        std::fs::remove_file(&path).ok();

        assert_eq!(loaded.version, PROJECT_VERSION);
        assert_eq!(loaded.session.bpm, original.session.bpm);
        assert_eq!(
            loaded.session.tracks.len(),
            original.session.tracks.len()
        );
        let lo = &loaded.session.tracks[0].clips[0].notes;
        let or = &original.session.tracks[0].clips[0].notes;
        assert_eq!(lo.len(), or.len());
        for (a, b) in lo.iter().zip(or.iter()) {
            assert_eq!(a.pitch, b.pitch);
            assert!((a.start_beats - b.start_beats).abs() < 1e-9);
            assert!((a.length_beats - b.length_beats).abs() < 1e-9);
        }
    }

    #[test]
    fn master_volume_round_trips() {
        let mut session = default_session();
        session.master_volume = 0.6;
        let path = unique_path();
        ProjectFile::new(session).save(&path).unwrap();
        let loaded = ProjectFile::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!((loaded.session.master_volume - 0.6).abs() < 1e-9);
    }

    #[test]
    fn old_project_without_master_volume_defaults_to_unity() {
        let path = unique_path();
        // A v1 project that predates the master_volume field.
        let raw = serde_json::json!({
            "version": 1,
            "session": {
                "bpm": 128.0,
                "time_signature": [4, 4],
                "tracks": [],
            },
        });
        std::fs::write(&path, serde_json::to_string(&raw).unwrap()).unwrap();
        let loaded = ProjectFile::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(loaded.session.master_volume, 1.0);
    }

    #[test]
    fn session_loop_region_round_trips_and_defaults_none() {
        use crate::session::LoopRegion;
        let mut session = default_session();
        session.loop_region = Some(LoopRegion {
            start_beats: 4.0,
            end_beats: 16.0,
            enabled: true,
        });
        let path = unique_path();
        ProjectFile::new(session).save(&path).unwrap();
        let loaded = ProjectFile::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        let lr = loaded.session.loop_region.expect("region must persist");
        assert!((lr.start_beats - 4.0).abs() < 1e-9);
        assert!((lr.end_beats - 16.0).abs() < 1e-9);
        assert!(lr.enabled);

        // A disabled-but-set region also round-trips (you can dim a loop
        // without forgetting it).
        let mut session = default_session();
        session.loop_region = Some(LoopRegion {
            start_beats: 0.0,
            end_beats: 8.0,
            enabled: false,
        });
        let path = unique_path();
        ProjectFile::new(session).save(&path).unwrap();
        let loaded = ProjectFile::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        let lr = loaded.session.loop_region.expect("region must persist");
        assert!(!lr.enabled);

        // Older project files that predate the field deserialize cleanly
        // with the loop absent.
        let raw = serde_json::json!({
            "version": 1,
            "session": {
                "bpm": 120.0,
                "time_signature": [4, 4],
                "tracks": [],
            },
        });
        let path = unique_path();
        std::fs::write(&path, serde_json::to_string(&raw).unwrap()).unwrap();
        let loaded = ProjectFile::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!(loaded.session.loop_region.is_none());
    }

    #[test]
    fn track_drum_view_round_trips_and_defaults_false() {
        // 1) Setting it persists.
        let mut session = default_session();
        session.tracks[0].drum_view = true;
        let path = unique_path();
        ProjectFile::new(session).save(&path).unwrap();
        let loaded = ProjectFile::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!(loaded.session.tracks[0].drum_view);

        // 2) A project file from before this field existed (no `drum_view`
        //    key on the track) loads with `false` thanks to `#[serde(default)]`.
        let raw = serde_json::json!({
            "version": 1,
            "session": {
                "bpm": 120.0,
                "time_signature": [4, 4],
                "tracks": [{
                    "id": 1,
                    "name": "old",
                    "instrument": "sine(@pitch)",
                    "clips": [],
                }],
            },
        });
        let path = unique_path();
        std::fs::write(&path, serde_json::to_string(&raw).unwrap()).unwrap();
        let loaded = ProjectFile::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!(!loaded.session.tracks[0].drum_view);
    }

    #[test]
    fn track_macros_round_trip_and_default_empty() {
        use crate::session::{Macro, MacroMapping};
        // 1) A track with macros (mixed effect + synth mappings) persists
        //    names, positions and mappings across save/load.
        let mut session = default_session();
        session.tracks[0].macros = vec![Macro {
            name: "Brightness".into(),
            value: 0.75,
            cc: Some(74),
            mappings: vec![
                MacroMapping {
                    kind: "effect".into(),
                    effect: Some(0),
                    param: Some(1),
                    synth_param: None,
                    min: 200.0,
                    max: 8000.0,
                },
                MacroMapping {
                    kind: "synth".into(),
                    effect: None,
                    param: None,
                    synth_param: Some("cutoff".into()),
                    min: 400.0,
                    max: 12000.0,
                },
            ],
        }];
        let path = unique_path();
        ProjectFile::new(session).save(&path).unwrap();
        let loaded = ProjectFile::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        let macros = &loaded.session.tracks[0].macros;
        assert_eq!(macros.len(), 1);
        assert_eq!(macros[0].name, "Brightness");
        assert!((macros[0].value - 0.75).abs() < 1e-9);
        assert_eq!(macros[0].mappings.len(), 2);
        assert_eq!(macros[0].mappings[0].kind, "effect");
        assert_eq!(macros[0].mappings[0].effect, Some(0));
        assert_eq!(macros[0].mappings[1].synth_param.as_deref(), Some("cutoff"));
        assert!((macros[0].mappings[1].max - 12000.0).abs() < 1e-9);
        // sprint 579: the MIDI CC learn binding persists across save/load.
        assert_eq!(macros[0].cc, Some(74));

        // 2) `synthParam` is the camelCase JSON key the frontend writes.
        let json = serde_json::to_string(&ProjectFile::new({
            let mut s = default_session();
            s.tracks[0].macros = vec![Macro {
                name: "M".into(),
                value: 0.0,
                cc: None,
                mappings: vec![MacroMapping {
                    kind: "synth".into(),
                    synth_param: Some("morph".into()),
                    min: 0.0,
                    max: 1.0,
                    ..Default::default()
                }],
            }];
            s
        }))
        .unwrap();
        assert!(json.contains("\"synthParam\""));

        // 3) A project file predating the field loads with no macros.
        let raw = serde_json::json!({
            "version": 1,
            "session": {
                "bpm": 120.0,
                "time_signature": [4, 4],
                "tracks": [{
                    "id": 1,
                    "name": "old",
                    "instrument": "sine(@pitch)",
                    "clips": [],
                }],
            },
        });
        let path = unique_path();
        std::fs::write(&path, serde_json::to_string(&raw).unwrap()).unwrap();
        let loaded = ProjectFile::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert!(loaded.session.tracks[0].macros.is_empty());
    }

    #[test]
    fn rejects_future_version() {
        let path = unique_path();
        let raw = serde_json::json!({
            "version": 999,
            "session": default_session(),
        });
        std::fs::write(&path, serde_json::to_string(&raw).unwrap()).unwrap();
        let err = ProjectFile::load(&path).err();
        std::fs::remove_file(&path).ok();
        match err {
            Some(ProjectError::UnsupportedVersion(999)) => {}
            other => panic!("expected UnsupportedVersion(999), got {:?}", other),
        }
    }

    #[test]
    fn json_is_human_readable() {
        let project = ProjectFile::new(default_session());
        let json = serde_json::to_string_pretty(&project).unwrap();
        assert!(json.contains("\"version\": 1"));
        assert!(json.contains("\"bpm\": 120"));
        assert!(json.contains("\"tracks\""));
        assert!(json.contains("\"pitch\": 60"));
    }
}
