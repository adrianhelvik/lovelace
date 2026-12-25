//! A project stores the Strøk source with the song. Its optional path tells
//! Strøk where to find resources. Saving a project never writes to that path.

use std::io::Write;
use std::path::Path;

use serde_json::{json, Value};
use strok_core::{animate::{self, TimeContext}, dsl_parse, resolve, scene::Scene};

use super::{
    compact, schema, song, Args, LoadedSong, Output, OPEN, OVERWRITE, PROJECT, PROJECT_SONG,
};
use crate::project_document::{ProjectDocument, VideoDocument};
use crate::session::Session;
use crate::video::{song_options, Sound};

pub(super) fn definitions() -> Vec<Value> {
    let file = json!({"type": "string", "description": "Path to an existing .strok document."});
    let selector = json!({"type": ["string", "integer"], "description": PROJECT_SONG});
    vec![
        json!({
            "name": "read_video",
            "title": "Read Strøk source",
            "description": "Give either song for the picture in a saved project or file for a standalone .strok document. Returns the exact source and its resource path. A song without a picture has null source. For the live editor use read_open_video.",
            "inputSchema": schema(json!({
                "song": {"type": "string", "description": PROJECT},
                "project_song": selector,
                "file": file,
            }), &[]),
            "annotations": {"readOnlyHint": true},
        }),
        json!({
            "name": "write_video",
            "title": "Save a picture or an editable audiovisual project",
            "description": "To create or update a .lvld project, give song and either inline Strøk source or a .strok file. Keeps the other songs. The source is embedded, while imported files, shots and media stay external. To save a standalone .strok, give source and save_to only. Checks syntax and imports before saving. For the live editor use write_open_video.",
            "inputSchema": schema(json!({
                "song": {"type": "string", "description": "Music for a .lvld destination. Use a .lvld, .lace or .json path, or demo."},
                "project_song": selector,
                "source": {"type": "string", "description": "Complete Strøk source, including any timeline or sequence."},
                "path": {"type": "string", "description": "With inline project source, resolve relative resources beside this file. Defaults to the picture's existing path or the project location."},
                "file": file,
                "save_to": {"type": "string", "description": "A .lvld project or standalone .strok file."},
                "overwrite": {"type": "boolean", "description": OVERWRITE},
            }), &["save_to"]),
            "annotations": {"readOnlyHint": false, "destructiveHint": true},
        }),
    ]
}

pub(super) fn from_song(loaded: &LoadedSong) -> Option<&VideoDocument> {
    let (project, id) = loaded.project.as_ref()?;
    project.songs.iter().find(|s| s.id == *id)?.video.as_ref()
}

fn absolute(path: &str) -> Result<String, String> {
    std::path::absolute(path)
        .map_err(|e| format!("Could not resolve {path}: {e}"))?
        .into_os_string()
        .into_string()
        .map_err(|_| format!("The absolute path for {path} is not valid UTF-8."))
}

fn is_strok(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("strok"))
}

fn read_source(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("Could not read {}: {e}", path.display()))
}

/// The editor resolves an unanchored picture beside the project. When saving
/// in another folder, keep that location so the same relative paths work.
fn project_anchor(
    loaded: &LoadedSong,
    song: &str,
    save_to: Option<&str>,
) -> Result<Option<String>, String> {
    if let Some(path) = from_song(loaded).and_then(|v| v.path.as_ref()) {
        return Ok(Some(path.clone()));
    }
    if loaded.project.is_none() {
        return Ok(None);
    }
    let project = absolute(song)?;
    if let Some(to) = save_to {
        if Path::new(&project).parent() == Path::new(&absolute(to)?).parent() {
            return Ok(None);
        }
    }
    Ok(Some(project))
}

pub(super) fn drawing(args: &Args, loaded: Option<&LoadedSong>) -> Result<VideoDocument, String> {
    document(args, loaded, None)
}

fn document(
    args: &Args,
    loaded: Option<&LoadedSong>,
    save_to: Option<&str>,
) -> Result<VideoDocument, String> {
    let source = args.maybe_text("source")?;
    let path = args.maybe_text("path")?;
    if let Some(file) = args.maybe_text("file")? {
        if source.is_some() || path.is_some() {
            return Err("Give either `file` or inline `source` with an optional `path`.".into());
        }
        if !is_strok(file) {
            return Err("Choose a .strok document for `file`.".into());
        }
        return Ok(VideoDocument {
            source: read_source(Path::new(file))?,
            path: Some(absolute(file)?),
        });
    }

    let source = match source {
        Some(source) if source.trim().is_empty() => return Err("The Strøk source is empty.".into()),
        Some(source) => source,
        None if path.is_some() => {
            return Err(
                "Use `path` with inline `source`. To read a .strok file, give `file`.".into(),
            )
        }
        None => {
            let video = loaded.and_then(from_song).ok_or(
                "No picture to preview. Give a .strok `file`, inline `source` or a song with video."
            )?;
            &video.source
        }
    };
    let path = match path {
        Some(path) if Path::new(path).file_name().is_none() || Path::new(path).is_dir() => {
            return Err("Give a file path for `path`. Its parent folder locates resources.".into());
        }
        Some(path) => Some(absolute(path)?),
        None => match loaded {
            Some(loaded) => project_anchor(loaded, args.text("song")?, save_to)?,
            None => None,
        },
    };
    Ok(VideoDocument {
        source: source.to_owned(),
        path,
    })
}

fn load(args: &Args) -> Result<LoadedSong, String> {
    let target = args.text("song")?;
    if target == OPEN {
        return Err("Use read_open_video and write_open_video for the song in the editor.".into());
    }
    let selector = args.project_song()?;
    if selector.is_some() && !target.ends_with(".lvld") {
        return Err("`project_song` selects a song in a .lvld project.".into());
    }
    song::load(target, selector.as_deref())
}

pub(super) fn read(args: &Args) -> Result<Output, String> {
    if args.maybe_text("file")?.is_some() {
        if args.maybe_text("song")?.is_some() || args.project_song()?.is_some() {
            return Err("Give either a .strok `file` or a project `song`.".into());
        }
        let video = drawing(args, None)?;
        return Ok(compact(&json!({"source": video.source, "path": video.path})).into());
    }
    let loaded = load(args)?;
    let video = from_song(&loaded);
    Ok(compact(&json!({
        "title": loaded.title,
        "source": video.map(|v| &v.source),
        "path": video.and_then(|v| v.path.as_ref()),
    }))
    .into())
}

fn scene(source: &str, path: &Path, scheme: Option<&str>, time: &TimeContext) -> Result<Scene, String> {
    if source.trim().is_empty() {
        return Err(format!("{} has no Strøk source.", path.display()));
    }
    let parsed = animate::evaluate_source_at(source, Some(path), time.clone(), scheme)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let size = &parsed.document_size;
    if !size.w.is_finite() || !size.h.is_finite() || size.w <= 0.0 || size.h <= 0.0 {
        return Err(format!(
            "{} needs a finite positive document size.",
            path.display()
        ));
    }
    resolve::validate_references(&parsed).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(parsed)
}

/// Check the drawing and its dependencies without synthesizing a soundtrack
/// or rasterizing a frame. Preview resolves the exact score and cut timing.
/// A picture without a soundtrack can use the sections of the song.
fn validate(video: &VideoDocument, destination: &str, song: Option<&Session>) -> Result<(), String> {
    let path = Path::new(video.path.as_deref().unwrap_or(destination));
    let base = path.parent().unwrap_or(Path::new("."));
    let own = dsl_parse::parse_timeline_header(&video.source).ok().flatten().is_some_and(|t| t.audio.is_some());
    let time = match song.filter(|_| !own) {
        Some(song) => strok_motion::host_time(&song_options(song, &Sound::default())).map_err(|e| format!("{e:#}"))?,
        None => TimeContext::default(),
    };
    let has_sections = song.is_some_and(|song| !song.sections.is_empty());
    let root = scene(&video.source, path, None, &time)?;
    let audio = if let Some(sequence) = root.sequence {
        for shot in sequence.shots {
            let path = base.join(&shot.path);
            let child = scene(&read_source(&path)?, &path, shot.scheme.as_deref(), &TimeContext::default())?;
            if shot.section.is_none() && shot.duration.is_none() && child.timeline.is_none() {
                return Err(format!(
                    "Shot {} needs a duration, a section or its own timeline.",
                    shot.path
                ));
            }
            if shot.section.is_some() && sequence.audio.is_none() && !has_sections {
                return Err(format!(
                    "Shot {} selects a section. Attach a .lace soundtrack to the sequence, or save it with a song that has sections.",
                    shot.path
                ));
            }
        }
        sequence.audio
    } else {
        root.timeline.and_then(|timeline| timeline.audio)
    };
    if let Some(file) = audio {
        let path = base.join(file);
        if !path.is_file() {
            return Err(format!("Could not find the soundtrack {}.", path.display()));
        }
    }
    Ok(())
}

pub(super) fn write(args: &Args) -> Result<Output, String> {
    let to = args.text("save_to")?;
    let overwrite = args.flag("overwrite", false)?;
    if !to.ends_with(".lvld") && !is_strok(to) {
        return Err("Choose a .lvld project or .strok document for `save_to`.".into());
    }
    song::writable(to, overwrite)?;
    if is_strok(to) {
        if ["song", "project_song", "file", "path"]
            .iter()
            .any(|k| args.0.contains_key(*k))
        {
            return Err(
                "To write a .strok file, give just `source`, `save_to` and optionally `overwrite`."
                    .into(),
            );
        }
        args.text("source")?;
        let video = drawing(args, None)?;
        validate(&video, to, None)?;
        save_source(to, &video.source, overwrite)
            .map_err(|e| format!("Could not save {to}: {e}"))?;
        return Ok(compact(&json!({"saved": to})).into());
    }

    if args.maybe_text("file")?.is_none() && args.maybe_text("source")?.is_none() {
        return Err("Give a .strok `file` or inline `source` for the song's picture.".into());
    }
    let loaded = load(args)?;
    let video = document(args, Some(&loaded), Some(to))?;
    validate(&video, to, Some(&loaded.session))?;
    let (mut project, id) = loaded.project.unwrap_or_else(|| {
        let project = ProjectDocument::from(loaded.session);
        let id = project.songs[0].id;
        (project, id)
    });
    let selected = project
        .songs
        .iter_mut()
        .find(|s| s.id == id)
        .ok_or("The selected song is missing.")?;
    let result = json!({"saved": to, "project_song": selected.name, "path": video.path});
    selected.video = Some(video);
    song::save_project(&project, to)?;
    Ok(compact(&result).into())
}

fn save_source(to: &str, source: &str, overwrite: bool) -> std::io::Result<()> {
    let path = std::path::absolute(to)?;
    let mut staged = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    staged.write_all(source.as_bytes())?;
    if overwrite {
        staged.persist(path)?;
    } else {
        staged.persist_noclobber(path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{default_session, ProjectFile};
    use std::fs;

    const CARD: &str =
        "documentsize 128x64\nuse \"art.strok\"\nplace logo shape=dot at=8,8 size=16x16\n";
    const ART: &str = "shape dot template=ellipse\n  fill #ffd060\n";

    fn call(name: &str, args: Value) -> Result<Value, String> {
        let out = super::super::Tools::default().call(name, &args)?;
        Ok(serde_json::from_str(&out.text).unwrap())
    }

    #[test]
    fn embeds_only_the_selected_picture_and_keeps_its_external_resources_on_edit() {
        let files = tempfile::tempdir().unwrap();
        let input = files.path().join("two.lvld");
        let output = files.path().join("edit.lvld");
        let art = files.path().join("art");
        fs::create_dir(&art).unwrap();
        let card = art.join("card.strok");
        fs::write(&card, CARD).unwrap();
        fs::write(art.join("art.strok"), ART).unwrap();

        let mut project = ProjectDocument::from(default_session());
        let mut second = project.songs[0].clone();
        second.id = 7;
        second.name = "Outro".into();
        project.songs.push(second);
        project.next_song_id = 8;
        ProjectFile::new(project).save(&input).unwrap();
        let mut expected = ProjectFile::load(&input).unwrap().project;

        let saved = call(
            "write_video",
            json!({
                "song": input, "project_song": "Outro", "file": card, "save_to": output,
            }),
        )
        .unwrap();
        assert_eq!(saved["project_song"], "Outro");
        assert_eq!(saved["path"], json!(card));
        let selected = call("read_video", json!({"song": output, "project_song": 2})).unwrap();
        assert_eq!(selected["source"], CARD);
        assert!(call("read_video", json!({"song": output})).unwrap()["source"].is_null());

        let revised = CARD.replace("8,8", "10,20");
        call("write_video", json!({
            "song": output, "project_song": 2, "source": revised, "save_to": output, "overwrite": true,
        })).unwrap();
        expected.songs[1].video = Some(VideoDocument {
            source: revised,
            path: Some(card.to_str().unwrap().to_owned()),
        });
        let reopened = ProjectFile::load(&output).unwrap().project;
        assert_eq!(json!(reopened), json!(expected));
        assert_eq!(fs::read_to_string(card).unwrap(), CARD);
    }

    #[test]
    fn a_new_project_uses_its_own_folder_and_keeps_it_when_copied_elsewhere() {
        let files = tempfile::tempdir().unwrap();
        let project = files.path().join("demo.lvld");
        fs::write(files.path().join("art.strok"), ART).unwrap();
        let result = call(
            "write_video",
            json!({"song": "demo", "source": CARD, "save_to": project}),
        )
        .unwrap();
        assert_eq!(result["path"], Value::Null);
        let copied = tempfile::tempdir().unwrap();
        let to = copied.path().join("copy.lvld");
        let result = call(
            "write_video",
            json!({"song": project, "source": CARD, "save_to": to}),
        )
        .unwrap();
        assert_eq!(result["path"], json!(project));
        assert_eq!(
            call("read_video", json!({"song": to})).unwrap()["source"],
            CARD
        );
    }

    #[test]
    fn failed_validation_and_unapproved_overwrites_leave_the_original_intact() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("intro.strok");
        let original = "documentsize 10x10\r\n";
        call("write_video", json!({"source": original, "save_to": file})).unwrap();
        let error = call(
            "write_video",
            json!({"source": "documentsize 90x90", "save_to": file}),
        )
        .unwrap_err();
        assert!(error.contains("overwrite"), "{error}");
        for invalid in [
            "nonsense",
            "documentsize 0x10",
            "documentsize NaNx24",
            CARD,
            "sequence\n  shot \"missing.strok\" duration=1s",
            "timeline duration=4s audio=\"missing.lace\"",
        ] {
            let args = json!({"source": invalid, "save_to": file, "overwrite": true});
            assert!(call("write_video", args).is_err(), "{invalid}");
        }
        assert_eq!(
            call("read_video", json!({"file": file})).unwrap()["source"],
            original
        );
    }

    #[test]
    fn ambiguous_or_live_targets_are_refused_before_any_write() {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("edit.lvld");
        for args in [
            json!({"song": "demo", "source": ART, "file": "x.strok", "save_to": to}),
            json!({"song": "demo", "project_song": 2, "source": ART, "save_to": to}),
            json!({"song": "demo", "path": "x.strok", "save_to": to}),
            json!({"song": "open", "source": ART, "save_to": to}),
        ] {
            assert!(call("write_video", args).is_err());
        }
        assert!(!to.exists());
        assert!(call("read_video", json!({"song": "demo", "file": "x.strok"})).is_err());
    }
}
