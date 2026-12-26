//! Finished songs, kept on disk between runs.
//!
//! A film needs its whole score before the first picture, because the beats and
//! the loudness can move things. Making a long song takes far longer than drawing
//! a frame, so `strok render --at 5s` would mostly wait for sound that it
//! already made a minute ago.

use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use lovelace::video::{render_source_for_video, VideoAudioBundle};
use lovelace::RenderError;

/// A song that is made faster than this is not worth a file.
const QUICK: Duration = Duration::from_millis(300);
/// The songs used last stay, as long as they fit in this many bytes.
const ROOM: u64 = 512 << 20;

/// Make a song, or take it from the shelf. Only for scores that read no other
/// files, since nothing here would notice a change in those.
pub(crate) fn song(
    source: &str,
    base: Option<PathBuf>,
    fps: f64,
) -> Result<VideoAudioBundle, RenderError> {
    song_in(shelf().as_deref(), QUICK, source, base, fps)
}

fn song_in(
    shelf: Option<&Path>,
    quick: Duration,
    source: &str,
    base: Option<PathBuf>,
    fps: f64,
) -> Result<VideoAudioBundle, RenderError> {
    let label = Label::new(source, fps);
    let file = shelf.map(|dir| dir.join(label.file_name()));
    if let Some(found) = file.as_deref().and_then(|file| read(file, &label)) {
        return Ok(found);
    }
    let started = Instant::now();
    let made = render_source_for_video(source, base, fps, None)?;
    if let Some(file) = file.filter(|_| started.elapsed() >= quick) {
        // The song is there either way, so a full disk is not an error.
        let _ = write(&file, &label, &made);
        if let Some(dir) = shelf {
            tidy(dir, ROOM);
        }
    }
    Ok(made)
}

fn shelf() -> Option<PathBuf> {
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    let caches = if cfg!(target_os = "macos") {
        home()?.join("Library/Caches")
    } else if cfg!(windows) {
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(home()?.join(".cache")))?
    };
    Some(caches.join("strok/songs"))
}

/// Everything that decides how a song sounds, as it is written in its file.
struct Label(String);

impl Label {
    fn new(source: &str, fps: f64) -> Self {
        // Another build of the program can have other instruments.
        let program = std::env::current_exe().and_then(fs::metadata).ok();
        let made = program.as_ref().and_then(|m| m.modified().ok());
        let made = made.and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        let length = program.map_or(0, |m| m.len());
        Self(format!("{fps} {length} {made:?}\n{source}"))
    }

    fn file_name(&self) -> String {
        let mut hasher = DefaultHasher::new();
        self.0.hash(&mut hasher);
        format!("{:016x}.song", hasher.finish())
    }
}

/// A file holds the lengths of the label and of the notes about the song, then
/// both of them, and then the sound.
fn write(file: &Path, label: &Label, song: &VideoAudioBundle) -> std::io::Result<()> {
    let notes = serde_json::to_vec(song)?;
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    // Another run may be reading or writing the same song.
    let draft = file.with_extension(format!("{}.draft", std::process::id()));
    {
        let mut out = BufWriter::with_capacity(1 << 20, fs::File::create(&draft)?);
        out.write_all(&(label.0.len() as u64).to_le_bytes())?;
        out.write_all(&(notes.len() as u64).to_le_bytes())?;
        out.write_all(label.0.as_bytes())?;
        out.write_all(&notes)?;
        #[cfg(target_endian = "little")]
        {
            // SAFETY: f32 has no padding and on little-endian matches to_le_bytes().
            let raw = unsafe {
                std::slice::from_raw_parts(
                    song.samples.as_ptr().cast::<u8>(),
                    std::mem::size_of_val(song.samples.as_slice()),
                )
            };
            out.write_all(raw)?;
        }
        #[cfg(not(target_endian = "little"))]
        {
            for s in &song.samples {
                out.write_all(&s.to_le_bytes())?;
            }
        }
        out.flush()?;
    }
    fs::rename(&draft, file)
}

fn read(file: &Path, label: &Label) -> Option<VideoAudioBundle> {
    let bytes = fs::read(file).ok()?;
    let (lengths, rest) = bytes.split_at_checked(16)?;
    let length = |i: usize| {
        let bytes = lengths[i..i + 8].try_into().ok()?;
        usize::try_from(u64::from_le_bytes(bytes)).ok()
    };
    let (found, rest) = rest.split_at_checked(length(0)?)?;
    if found != label.0.as_bytes() {
        return None;
    }
    let (notes, sound) = rest.split_at_checked(length(8)?)?;
    let mut song: VideoAudioBundle = serde_json::from_slice(notes).ok()?;
    song.samples = sound
        .as_chunks::<4>()
        .0
        .iter()
        .map(|s| f32::from_le_bytes(*s))
        .collect();
    // A file that was cut off has too little sound.
    let expected = song.duration_s * f64::from(song.sample_rate) * song.channels as f64;
    if (song.samples.len() as f64 - expected).abs() > 0.5 {
        return None;
    }
    // The songs used last are the ones that stay.
    if let Ok(file) = fs::File::options().append(true).open(file) {
        let _ = file.set_modified(SystemTime::now());
    }
    Some(song)
}

/// Remove the songs that have been left alone the longest.
fn tidy(dir: &Path, room: u64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut songs: Vec<_> = entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "song"))
        .filter_map(|e| {
            let about = e.metadata().ok()?;
            Some((about.modified().ok()?, about.len(), e.path()))
        })
        .collect();
    songs.sort_by_key(|(used, ..)| std::cmp::Reverse(*used));
    let mut used = 0;
    for (_, length, path) in songs {
        used += length;
        if used > room {
            let _ = fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TUNE: &str = r#"
from "std/osc" import { sine }
synth tone = sine(@pitch)
pattern notes = { A4:1/4 }
track lead { tone plays notes }
song tune {
  ctx tempo = 120
  section only {
    lead:1bar
  }
  structure {
    only
  }
}
play(tune)
"#;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let id = std::process::id();
            Self(std::env::temp_dir().join(format!("strok-shelf-{name}-{id}")))
        }

        fn song(&self, source: &str, fps: f64) -> VideoAudioBundle {
            song_in(Some(&self.0), Duration::ZERO, source, None, fps).unwrap()
        }

        fn files(&self) -> Vec<PathBuf> {
            let entries = fs::read_dir(&self.0).unwrap();
            entries.map(|e| e.unwrap().path()).collect()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_song_comes_back_from_the_shelf_as_it_was_made() {
        let folder = Folder::new("same");
        let made = folder.song(TUNE, 24.0);
        assert_eq!(folder.files().len(), 1);
        let found = read(&folder.files()[0], &Label::new(TUNE, 24.0)).unwrap();
        assert!(
            found.samples.iter().any(|s| *s != 0.0),
            "the song is silent"
        );
        assert!(found.samples == made.samples, "the sound changed");
        assert_eq!(found.frames, made.frames);
        assert_eq!(
            found.beat_map().starts().count(),
            made.beat_map().starts().count()
        );
    }

    #[test]
    fn a_changed_score_or_frame_rate_makes_another_song() {
        let folder = Folder::new("changed");
        let low = folder.song(TUNE, 24.0);
        let high = folder.song(&TUNE.replace("A4", "A5"), 24.0);
        assert!(low.samples != high.samples, "both songs sound the same");
        assert!(folder.song(TUNE, 48.0).frames.len() > low.frames.len());
        assert_eq!(folder.files().len(), 3);
    }

    #[test]
    fn a_damaged_file_is_made_again() {
        let folder = Folder::new("damaged");
        let made = folder.song(TUNE, 24.0);
        let file = folder.files().remove(0);
        let whole = fs::read(&file).unwrap();
        for bytes in [&whole[..whole.len() - 400], &whole[..90], b"", b"nonsense"] {
            fs::write(&file, bytes).unwrap();
            let again = folder.song(TUNE, 24.0);
            assert!(again.samples == made.samples, "the sound changed");
        }
    }

    #[test]
    fn a_full_shelf_keeps_the_songs_used_last() {
        let folder = Folder::new("full");
        folder.song(TUNE, 24.0);
        let old = folder.files().remove(0);
        let ago = SystemTime::now() - Duration::from_secs(60);
        let opened = fs::File::options().append(true).open(&old).unwrap();
        opened.set_modified(ago).unwrap();
        folder.song(TUNE, 48.0);
        let newest = folder.files().into_iter().find(|f| *f != old).unwrap();
        tidy(&folder.0, fs::metadata(&newest).unwrap().len());
        assert_eq!(folder.files(), [newest]);
    }
}
