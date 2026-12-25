//! Rebuild a review copy on save. A failed parse or encode leaves the last
//! good preview on disk. The soundtrack stays in memory across drawing edits.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{bail, Context, Result};
use lovelace::lexer::{Lexer, TokenKind};
use lovelace::video::VideoAudioBundle;
use strok_core::{dsl_parse, scene::Scene, stdlib};

use super::{
    load_audio_bundle, load_score, render_filmstrip_png, render_video, AnimateOptions,
    TempFileGuard, VideoFormat,
};

type Stamp = Option<(SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    let metadata = fs::metadata(path).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

#[derive(Debug, Clone, PartialEq)]
struct AudioKey {
    path: PathBuf,
    revision: Revision,
    fps: f64,
    bpm: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
enum Revision {
    Score(String),
    Wave(SystemTime, u64),
}

/// Whether a score reads no other files. Imported scores and audio files can
/// change while the text that asks for them stays the same. What comes from
/// `std/` is a part of the program.
pub(super) fn self_contained(source: &str) -> bool {
    let mut lexer = Lexer::new(source);
    let (mut imports, mut built_in) = (0, 0);
    loop {
        match lexer.next_token().kind {
            TokenKind::Eof => return imports == built_in,
            TokenKind::Import => imports += 1,
            TokenKind::From => {
                let origin = lexer.next_token().kind;
                if matches!(origin, TokenKind::String(path) if path.starts_with("std/")) {
                    built_in += 1;
                }
            }
            TokenKind::Ident(name) if name == "file" => return false,
            _ => {}
        }
    }
}

/// One score per watch, editor or MCP session. Compare the actual text, so a
/// rapid same-size rewrite is visible even on a coarse filesystem clock.
#[derive(Debug, Clone, Default)]
pub struct AudioCache(RefCell<Option<(AudioKey, Arc<VideoAudioBundle>)>>);

impl AudioCache {
    pub(super) fn load(
        &self,
        file: &Path,
        fps: f64,
        bpm: Option<f64>,
    ) -> Result<Option<Arc<VideoAudioBundle>>> {
        let revision = if super::is_lovelace_path(file) {
            let source = fs::read_to_string(file)
                .with_context(|| format!("failed to read Lovelace score '{}'", file.display()))?;
            Revision::Score(source)
        } else if let Some((modified, length)) = stamp(file).filter(|_| super::is_wav_path(file)) {
            Revision::Wave(modified, length)
        } else {
            return load_audio_bundle(file, fps, bpm);
        };
        let key = AudioKey {
            path: file.to_owned(),
            revision,
            fps,
            bpm,
        };
        if let Some((cached, bundle)) = self.0.borrow().as_ref() {
            if cached == &key {
                return Ok(Some(Arc::clone(bundle)));
            }
        }
        let bundle = match &key.revision {
            Revision::Score(source) => {
                // Render the exact bytes used for the comparison, even when
                // the file is saved again while synthesis is running.
                let audio = load_score(file, source, fps)?;
                let audio = Arc::new(audio);
                if !self_contained(source) {
                    return Ok(Some(audio));
                }
                Some(audio)
            }
            Revision::Wave(..) => load_audio_bundle(file, fps, bpm)?,
        };
        self.0
            .replace(bundle.as_ref().map(|b| (key, Arc::clone(b))));
        Ok(bundle)
    }
}

/// A file that could be read.
struct Found<'a> {
    text: &'a str,
    scene: &'a Scene,
}

/// Go through a document with its shots and everything they import. `draft` is
/// the text of the document when it has not been saved. A file that cannot be
/// read has no text.
fn walk(root: &Path, draft: Option<&str>, visit: &mut dyn FnMut(&Path, Option<Found<'_>>)) {
    let mut seen = HashSet::new();
    let mut pending = vec![(root.to_owned(), draft.map(str::to_owned))];
    while let Some((path, draft)) = pending.pop() {
        let known = path.canonicalize().ok();
        let first = match &known {
            Some(path) => seen.insert(path.clone()),
            None => draft.is_some(),
        };
        let text = draft.or_else(|| fs::read_to_string(&path).ok());
        let Some(text) = text.filter(|_| first) else {
            visit(&path, None);
            continue;
        };
        let (scene, _) = dsl_parse::parse_file_recover(&text);
        let found = Found {
            text: &text,
            scene: &scene,
        };
        visit(&path, Some(found));
        let dir = path.parent().unwrap_or(Path::new("."));
        let mut open = |file: &str| pending.push((dir.join(file), None));
        for import in &scene.imports {
            if stdlib::strip_std_prefix(&import.path).is_none() {
                open(&import.path);
            }
        }
        if path == root {
            let shots = scene.sequence.iter().flat_map(|s| &s.shots);
            shots.for_each(|shot| open(&shot.path));
        }
    }
}

/// Discover dependencies only when something changed. Keep missing paths
/// in the snapshot so creating a missing shot or import can repair a preview.
fn inputs(root: &Path, audio_override: Option<&Path>) -> BTreeMap<PathBuf, Stamp> {
    let mut files = BTreeMap::new();
    walk(root, None, &mut |path, found| {
        files.insert(path.to_owned(), stamp(path));
        let Some(Found { scene, .. }) = found.filter(|_| path == root) else {
            return;
        };
        let audio = match (&scene.sequence, &scene.timeline) {
            (Some(sequence), _) => sequence.audio.as_ref(),
            (None, timeline) => timeline.as_ref().and_then(|tl| tl.audio.as_ref()),
        };
        let dir = path.parent().unwrap_or(Path::new("."));
        let file = audio_override.map(Path::to_path_buf);
        if let Some(file) = file.or_else(|| audio.map(|p| dir.join(p))) {
            files.insert(file.clone(), stamp(&file));
        }
    });
    files
}

/// The signals of a song that a document uses, in any of its files. See
/// [`dsl_parse::sound_names`].
pub(super) fn sound_names(source: &str, file: Option<&Path>) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let root = file.unwrap_or(Path::new("untitled.strok"));
    walk(root, Some(source), &mut |_, found| {
        if let Some(found) = found {
            names.extend(dsl_parse::sound_names(found.text));
        }
    });
    names
}

pub fn watch_animation(
    file: &Path,
    out: &Path,
    mut opts: AnimateOptions,
    filmstrip: Option<usize>,
    columns: Option<u32>,
) -> Result<()> {
    if filmstrip.is_none() {
        VideoFormat::from_path(out)?;
    } else if !out
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("png"))
    {
        bail!("use a .png output for a watched filmstrip");
    }
    let name = out.file_name().context("expected a preview filename")?;
    let draft = out.with_file_name(format!(
        ".strok-{}-{}",
        std::process::id(),
        name.to_string_lossy()
    ));
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    opts.audio_cache = Some(AudioCache::default());
    eprintln!(
        "Watching {} and its shots, imports and soundtrack. Ctrl+C to stop.",
        file.display()
    );
    loop {
        let files = inputs(file, opts.audio.as_deref());
        if let Ok(destination) = out.canonicalize() {
            if files
                .keys()
                .any(|p| p.canonicalize().ok().as_ref() == Some(&destination))
            {
                bail!("preview output must be different from every input");
            }
        }
        let started = Instant::now();
        let render = || -> Result<()> {
            let _cleanup = TempFileGuard(draft.clone());
            let source = fs::read_to_string(file)?;
            if let Some(count) = filmstrip {
                let (png, ..) = render_filmstrip_png(&source, Some(file), &opts, count, columns)?;
                fs::write(&draft, png)?;
            } else {
                render_video(&source, Some(file), &opts, &draft)?;
            }
            fs::rename(&draft, out)
                .with_context(|| format!("failed to replace '{}'", out.display()))?;
            Ok(())
        };
        match render() {
            Ok(()) => eprintln!(
                "Updated {} in {:.2}s",
                out.display(),
                started.elapsed().as_secs_f64()
            ),
            Err(error) => eprintln!("Preview failed: {error:#}\nWaiting for edits…"),
        }
        while files.iter().all(|(p, old)| stamp(p) == *old) {
            std::thread::sleep(Duration::from_millis(180));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_reuse_scores_that_do_not_read_other_files() {
        assert!(self_contained(
            "synth bell = sine(440hz) // file and import"
        ));
        assert!(self_contained(r#"from "std/osc" import { saw, sine }"#));
        assert!(!self_contained(r#"from "./synth" import { bell }"#));
        assert!(!self_contained(
            "from \"std/osc\" import { saw }\nfrom \"./synth\" import { bell }"
        ));
        assert!(!self_contained(r#"sample voice = file("voice.wav")"#));
    }

    #[test]
    fn sound_is_found_in_the_draft_its_shots_and_their_imports() {
        let dir = std::env::temp_dir().join(format!("strok-sound-names-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let film = dir.join("film.strok");
        let names = |source: &str, file| Vec::from_iter(sound_names(source, file));
        let lines = "documentsize 32x32
let stem_own 4
# $audio_peak was too much
shape dot template=ellipse
place a shape=dot at=$stem_own,0 size=(8+8*$stem_kick)x8
";
        assert_eq!(names(lines, None), ["stem_kick"]);

        // The saved film is another version than the draft.
        fs::write(
            &film,
            "documentsize 32x32\nplace a shape=dot at=$audio_mid,0\n",
        )
        .unwrap();
        fs::write(
            dir.join("shot.strok"),
            "documentsize 32x32\nuse \"art.strok\"\nuse \"shot.strok\"\n",
        )
        .unwrap();
        fs::write(
            dir.join("art.strok"),
            "shape dot template=ellipse\n  opacity $audio_rms\n",
        )
        .unwrap();
        let draft = "documentsize 32x32\nsequence fps=8\n  shot \"shot.strok\" duration=1s\n  shot \"gone.strok\" duration=1s\n";
        assert_eq!(names(draft, Some(&film)), ["audio_rms"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn watch_tracks_nested_drawings_and_reuses_only_matching_scores() {
        let dir =
            std::env::temp_dir().join(format!("strok-watch-animation-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let film = dir.join("film.strok");
        let shot = dir.join("shot.strok");
        let score = dir.join("pulse.lace");
        let art = dir.join("art.strok");
        fs::write(&film, "documentsize 32x32\nsequence audio=\"pulse.lace\"\n  shot \"shot.strok\" duration=2bars\n").unwrap();
        fs::write(&shot, "documentsize 32x32\nuse \"art.strok\"\n").unwrap();
        fs::write(&score, "synth note = sine(440hz)\n").unwrap();

        let files = inputs(&film, None);
        assert_eq!(files.len(), 4);
        assert_eq!(files[&art], None);
        fs::write(&art, "documentsize 32x32\nshape dot template=ellipse\n").unwrap();
        assert_ne!(stamp(&art), files[&art]);

        let cache = AudioCache::default();
        let load = |fps| cache.load(&score, fps, None).unwrap().unwrap();
        let original = load(8.0);
        assert!(Arc::ptr_eq(&original, &load(8.0)));
        let faster = load(12.0);
        assert!(!Arc::ptr_eq(&original, &faster));
        let stamp = fs::metadata(&score).unwrap().modified().unwrap();
        fs::write(&score, "synth note = sine(880hz)\n").unwrap();
        fs::File::options()
            .write(true)
            .open(&score)
            .unwrap()
            .set_modified(stamp)
            .unwrap();
        assert!(!Arc::ptr_eq(&faster, &load(12.0)));
        fs::remove_dir_all(dir).unwrap();
    }
}
