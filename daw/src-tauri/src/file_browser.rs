//! The Files tab of the browser: folders of audio files that the person adds.
//!
//! The person adds a folder through the system's folder dialog, which the
//! backend opens. The page never passes a folder path. It passes the id of an
//! added folder and a path inside it, written with `/`, and every command
//! checks that the path stays inside that folder after symlinks are followed.
//! So the page can list and read audio files only inside the added folders.
//!
//! Listing reads directory entries only and never opens a file. The length and
//! the waveform of one file are read when the page asks for them, which it
//! does for the rows in view.
//!
//! The added folders are kept in `file_folders.json` in the app's profile
//! folder.

use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use tauri::{AppHandle, Runtime};

const FILE_NAME: &str = "file_folders.json";

/// The extensions of the audio files the engine plays (see
/// `lovelace::audio::sample::SampleData::load`). A file with another
/// extension is not listed.
pub const AUDIO_EXTENSIONS: [&str; 5] = ["wav", "mp3", "flac", "aif", "aiff"];

/// The most files a search returns. A search that finds more says so.
const MOST_SEARCH_RESULTS: usize = 300;

/// The most directory entries one search looks at, so a search of a whole
/// disk still answers.
const MOST_SEARCH_ENTRIES: usize = 400_000;

/// One added folder, as stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    pub id: u32,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Folders {
    #[serde(default)]
    pub folders: Vec<Folder>,
}

impl Folders {
    /// Add `path` and return its folder. A folder that is already added keeps
    /// its id.
    pub fn add(&mut self, path: PathBuf) -> Folder {
        if let Some(folder) = self.folders.iter().find(|folder| folder.path == path) {
            return folder.clone();
        }
        let id = self.folders.iter().map(|folder| folder.id).max().map_or(1, |id| id + 1);
        let folder = Folder { id, path };
        self.folders.push(folder.clone());
        folder
    }

    pub fn remove(&mut self, id: u32) {
        self.folders.retain(|folder| folder.id != id);
    }

    pub fn get(&self, id: u32) -> Result<&Folder, String> {
        self.folders.iter().find(|folder| folder.id == id).ok_or_else(|| "This folder is not in the Files tab.".to_string())
    }
}

/// An added folder as the page sees it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FolderView {
    pub id: u32,
    /// The folder's own name, like "Kicks".
    pub name: String,
    /// The whole path, to show where the folder is.
    pub path: String,
    /// False when the folder is gone or cannot be read.
    pub found: bool,
}

impl FolderView {
    fn of(folder: &Folder) -> Self {
        Self {
            id: folder.id,
            name: folder.path.file_name().map_or_else(|| folder.path.display().to_string(), |name| name.to_string_lossy().into_owned()),
            path: folder.path.display().to_string(),
            found: folder.path.is_dir(),
        }
    }
}

/// One audio file in a listing or a search.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FileEntry {
    pub name: String,
    /// The path inside the added folder, with `/` between the parts.
    pub relative: String,
    /// The whole path on disk. Song text refers to the file by it.
    pub path: String,
}

/// One folder inside an added folder.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DirEntry {
    pub name: String,
    pub relative: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Listing {
    pub folders: Vec<DirEntry>,
    pub files: Vec<FileEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SearchHit {
    pub folder: u32,
    #[serde(flatten)]
    pub file: FileEntry,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SearchResult {
    pub files: Vec<SearchHit>,
    /// True when more files match than the search returns.
    pub more: bool,
}

/// The length and a picture of one audio file.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FileInfo {
    pub seconds: f64,
    pub channels: u8,
    /// The loudest sample of each part of the file, from 0 to 1.
    pub peaks: Vec<f32>,
}

/// Whether `name` is the name of an audio file the engine plays. Names that
/// start with a dot are hidden files, such as the `._kick.wav` files macOS
/// writes on other disks, and are not audio.
pub fn is_audio_name(name: &str) -> bool {
    if name.starts_with('.') {
        return false;
    }
    Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| AUDIO_EXTENSIONS.iter().any(|known| known.eq_ignore_ascii_case(extension)))
}

/// The real path of `relative` inside `root`. Refuses a path that is absolute,
/// that has `..` in it, or that leaves `root` through a symlink.
pub fn resolve_inside(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let refused = || format!("\"{relative}\" is outside the folder.");
    let parts = Path::new(relative);
    if parts.is_absolute() || parts.components().any(|part| !matches!(part, Component::Normal(_) | Component::CurDir)) {
        return Err(refused());
    }
    let root = root.canonicalize().map_err(|_| "The folder is gone.".to_string())?;
    let full = root.join(parts).canonicalize().map_err(|_| format!("\"{relative}\" is gone."))?;
    if !full.starts_with(&root) {
        return Err(refused());
    }
    Ok(full)
}

fn join(relative: &str, name: &str) -> String {
    if relative.is_empty() { name.to_string() } else { format!("{relative}/{name}") }
}

/// What an entry of a directory is, with a symlink followed only when it
/// stays inside `root`. `None` for an entry to leave out.
enum Kind {
    Dir,
    File(PathBuf),
}

fn kind_of(root: &Path, entry: &std::fs::DirEntry) -> Option<Kind> {
    let name = entry.file_name();
    let name = name.to_str()?;
    if name.starts_with('.') {
        return None;
    }
    let file_type = entry.file_type().ok()?;
    let (is_dir, real) = if file_type.is_symlink() {
        let real = entry.path().canonicalize().ok()?;
        if !real.starts_with(root) {
            return None;
        }
        (real.is_dir(), real)
    } else {
        (file_type.is_dir(), entry.path())
    };
    if is_dir {
        Some(Kind::Dir)
    } else if is_audio_name(name) {
        Some(Kind::File(real))
    } else {
        None
    }
}

/// Compare names the way a person reads them: without case, and with numbers
/// in order, so "Kick 2" comes before "Kick 10".
fn by_name(a: &str, b: &str) -> std::cmp::Ordering {
    fn parts(text: &str) -> Vec<(bool, String)> {
        let mut out: Vec<(bool, String)> = Vec::new();
        for c in text.chars() {
            let digit = c.is_ascii_digit();
            match out.last_mut() {
                Some((was_digit, part)) if *was_digit == digit => part.push(c),
                _ => out.push((digit, c.to_string())),
            }
        }
        out
    }
    let (a_parts, b_parts) = (parts(a), parts(b));
    for ((a_digit, a_part), (b_digit, b_part)) in a_parts.iter().zip(&b_parts) {
        let order = if *a_digit && *b_digit {
            let (a_trim, b_trim) = (a_part.trim_start_matches('0'), b_part.trim_start_matches('0'));
            a_trim.len().cmp(&b_trim.len()).then_with(|| a_trim.cmp(b_trim))
        } else {
            a_part.to_lowercase().cmp(&b_part.to_lowercase())
        };
        if order.is_ne() {
            return order;
        }
    }
    a_parts.len().cmp(&b_parts.len()).then_with(|| a.cmp(b))
}

/// The folders and audio files directly inside `relative` of `root`.
pub fn list(root: &Path, relative: &str) -> Result<Listing, String> {
    let dir = resolve_inside(root, relative)?;
    let root = root.canonicalize().map_err(|_| "The folder is gone.".to_string())?;
    let entries = std::fs::read_dir(&dir).map_err(|_| "The folder cannot be read.".to_string())?;
    let mut listing = Listing::default();
    for entry in entries.flatten() {
        let Some(kind) = kind_of(&root, &entry) else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        let inside = join(relative, &name);
        match kind {
            Kind::Dir => listing.folders.push(DirEntry { name, relative: inside }),
            Kind::File(real) => listing.files.push(FileEntry { name, relative: inside, path: real.display().to_string() }),
        }
    }
    listing.folders.sort_by(|a, b| by_name(&a.name, &b.name));
    listing.files.sort_by(|a, b| by_name(&a.name, &b.name));
    Ok(listing)
}

/// The audio files of every folder in `folders` whose name holds every word
/// of `query`, without case. Symlinks to folders are not followed, so a
/// search cannot loop.
pub fn search(folders: &[Folder], query: &str) -> SearchResult {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut result = SearchResult::default();
    if words.is_empty() {
        return result;
    }
    let mut seen = 0usize;
    for folder in folders {
        let Ok(root) = folder.path.canonicalize() else { continue };
        let mut pending = vec![(root.clone(), String::new())];
        while let Some((dir, relative)) = pending.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            let mut found: Vec<SearchHit> = Vec::new();
            for entry in entries.flatten() {
                seen += 1;
                if seen > MOST_SEARCH_ENTRIES {
                    result.more = true;
                    return result;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) && !name.starts_with('.') {
                    pending.push((entry.path(), join(&relative, &name)));
                    continue;
                }
                let lower = name.to_lowercase();
                if !words.iter().all(|word| lower.contains(word.as_str())) {
                    continue;
                }
                if let Some(Kind::File(real)) = kind_of(&root, &entry) {
                    found.push(SearchHit { folder: folder.id, file: FileEntry { name, relative: join(&relative, &entry.file_name().to_string_lossy()), path: real.display().to_string() } });
                }
            }
            found.sort_by(|a, b| by_name(&a.file.name, &b.file.name));
            for hit in found {
                if result.files.len() == MOST_SEARCH_RESULTS {
                    result.more = true;
                    return result;
                }
                result.files.push(hit);
            }
        }
    }
    result
}

/// The length and the peaks of the audio file `relative` inside `root`, in
/// `buckets` parts.
pub fn info(root: &Path, relative: &str, buckets: usize) -> Result<FileInfo, String> {
    let path = resolve_inside(root, relative)?;
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    if !is_audio_name(&name) {
        return Err(format!("\"{name}\" is not an audio file."));
    }
    let sample = lovelace::audio::sample::SampleData::load(&path).map_err(|error| format!("\"{name}\" cannot be played: {error}"))?;
    let channels = sample.channels.max(1) as usize;
    let frames = sample.length_samples;
    let buckets = buckets.clamp(8, 512);
    let mut peaks = vec![0f32; buckets];
    if frames > 0 {
        for (i, peak) in peaks.iter_mut().enumerate() {
            let start = i * frames / buckets;
            let end = ((i + 1) * frames / buckets).max(start + 1).min(frames);
            let slice = &sample.buffer[start * channels..end * channels];
            *peak = slice.iter().fold(0f32, |max, s| max.max(s.abs())).min(1.0);
        }
    }
    let seconds = if sample.sample_rate == 0 { 0.0 } else { frames as f64 / sample.sample_rate as f64 };
    Ok(FileInfo { seconds, channels: sample.channels, peaks })
}

/// The paths in `paths` of audio files that are not on disk. Only absolute
/// paths with an audio extension are checked, so the page cannot use this to
/// learn about other files.
pub fn missing(paths: &[String]) -> Vec<String> {
    paths
        .iter()
        .filter(|path| {
            let path = Path::new(path.as_str());
            let audio = path.file_name().and_then(|name| name.to_str()).is_some_and(is_audio_name);
            path.is_absolute() && audio && !path.is_file()
        })
        .cloned()
        .collect()
}

/// The audio files of a project that are gone, so the app can say which and
/// ask where they went.
#[tauri::command]
pub fn missing_audio_files(paths: Vec<String>) -> Vec<String> {
    missing(&paths)
}

fn store_path<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    let dir = crate::profile_dir(app)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    Ok(dir.join(FILE_NAME))
}

fn load<R: Runtime>(app: &AppHandle<R>) -> Folders {
    store_path(app)
        .ok()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save<R: Runtime>(app: &AppHandle<R>, folders: &Folders) -> Result<(), String> {
    let path = store_path(app)?;
    let json = serde_json::to_string_pretty(folders).map_err(|e| format!("encode: {e}"))?;
    std::fs::write(&path, json).map_err(|e| format!("write {}: {e}", path.display()))
}

#[tauri::command]
pub fn file_folders(app: AppHandle) -> Vec<FolderView> {
    load(&app).folders.iter().map(FolderView::of).collect()
}

/// Open the system's folder dialog and add the folder the person picks.
/// `None` when the person cancels.
#[tauri::command]
pub async fn file_folder_add(app: AppHandle) -> Result<Option<FolderView>, String> {
    use tauri_plugin_dialog::DialogExt;
    let dialog_app = app.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || dialog_app.dialog().file().set_title("Add folder").blocking_pick_folder())
        .await
        .map_err(|e| format!("folder dialog: {e}"))?;
    let Some(picked) = picked else { return Ok(None) };
    let path = picked.into_path().map_err(|e| format!("folder dialog: {e}"))?;
    let path = path.canonicalize().map_err(|_| "The folder cannot be read.".to_string())?;
    let mut folders = load(&app);
    let folder = folders.add(path);
    save(&app, &folders)?;
    Ok(Some(FolderView::of(&folder)))
}

#[tauri::command]
pub fn file_folder_remove(app: AppHandle, id: u32) -> Result<Vec<FolderView>, String> {
    let mut folders = load(&app);
    folders.remove(id);
    save(&app, &folders)?;
    Ok(folders.folders.iter().map(FolderView::of).collect())
}

#[tauri::command]
pub async fn file_folder_list(app: AppHandle, id: u32, relative: String) -> Result<Listing, String> {
    let root = load(&app).get(id)?.path.clone();
    tauri::async_runtime::spawn_blocking(move || list(&root, &relative)).await.map_err(|e| format!("list: {e}"))?
}

#[tauri::command]
pub async fn file_search(app: AppHandle, query: String) -> Result<SearchResult, String> {
    let folders = load(&app).folders;
    tauri::async_runtime::spawn_blocking(move || search(&folders, &query)).await.map_err(|e| format!("search: {e}"))
}

#[tauri::command]
pub async fn file_info(app: AppHandle, id: u32, relative: String, buckets: u32) -> Result<FileInfo, String> {
    let root = load(&app).get(id)?.path.clone();
    tauri::async_runtime::spawn_blocking(move || info(&root, &relative, buckets as usize)).await.map_err(|e| format!("info: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder in the temp folder, removed when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("lovelace_file_browser_{}_{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir.canonicalize().unwrap())
        }

        fn wav(&self, relative: &str, seconds: f64) -> PathBuf {
            let path = self.0.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let frames = (seconds * 1000.0) as usize;
            let samples: Vec<f32> = (0..frames).map(|i| if i < frames / 2 { 0.5 } else { 0.0 }).collect();
            lovelace::write_wav(&path, &samples, 1000, 1).unwrap();
            path
        }

        fn text(&self, relative: &str) -> PathBuf {
            let path = self.0.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "not audio").unwrap();
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_listing_shows_folders_and_audio_files_and_leaves_out_the_rest() {
        let root = Scratch::new("listing");
        root.wav("Kick 10.wav", 0.1);
        root.wav("Kick 2.wav", 0.1);
        root.text("Snare.FLAC");
        root.text("notes.txt");
        root.text("._Kick 2.wav");
        root.text(".hidden/inside.wav");
        root.wav("Hats/closed.aif", 0.1);

        let listing = list(&root.0, "").unwrap();
        let folders: Vec<&str> = listing.folders.iter().map(|f| f.name.as_str()).collect();
        let files: Vec<&str> = listing.files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(folders, ["Hats"]);
        assert_eq!(files, ["Kick 2.wav", "Kick 10.wav", "Snare.FLAC"]);
        assert_eq!(listing.files[0].path, root.0.join("Kick 2.wav").display().to_string());

        let inside = list(&root.0, "Hats").unwrap();
        assert_eq!(inside.files[0].relative, "Hats/closed.aif");
    }

    #[test]
    fn a_path_that_leaves_the_folder_is_refused() {
        let root = Scratch::new("leave_root");
        let outside = Scratch::new("leave_outside");
        root.wav("in.wav", 0.1);
        let secret = outside.wav("secret.wav", 0.1);

        for path in ["../leave_outside", "..", "Kicks/../../x", "/etc", secret.to_str().unwrap()] {
            assert!(list(&root.0, path).is_err(), "listing {path} must be refused");
            assert!(info(&root.0, path, 16).is_err(), "reading {path} must be refused");
        }
        let escape = format!("../{}/secret.wav", outside.0.file_name().unwrap().to_str().unwrap());
        assert!(info(&root.0, &escape, 16).is_err(), "reading {escape} must be refused");
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_that_leaves_the_folder_is_neither_listed_nor_read() {
        let root = Scratch::new("symlink_root");
        let outside = Scratch::new("symlink_outside");
        let secret = outside.wav("secret.wav", 0.1);
        root.wav("Kicks/deep.wav", 0.1);
        std::os::unix::fs::symlink(&secret, root.0.join("linked.wav")).unwrap();
        std::os::unix::fs::symlink(&outside.0, root.0.join("Elsewhere")).unwrap();
        std::os::unix::fs::symlink(root.0.join("Kicks/deep.wav"), root.0.join("inside.wav")).unwrap();

        let listing = list(&root.0, "").unwrap();
        let folders: Vec<&str> = listing.folders.iter().map(|f| f.name.as_str()).collect();
        let files: Vec<&str> = listing.files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(folders, ["Kicks"], "a link to a folder outside is not listed");
        assert_eq!(files, ["inside.wav"], "a link to a file outside is not listed, a link inside is");

        assert!(info(&root.0, "linked.wav", 16).is_err(), "a link to a file outside cannot be read");
        assert!(list(&root.0, "Elsewhere").is_err(), "a link to a folder outside cannot be listed");
        assert!(info(&root.0, "Elsewhere/secret.wav", 16).is_err(), "a file behind a link outside cannot be read");
        assert!(info(&root.0, "inside.wav", 16).is_ok(), "a link inside the folder can be read");

        let found = search(&[Folder { id: 1, path: root.0.clone() }], "secret");
        assert!(found.files.is_empty(), "a search does not find a file outside: {found:?}");
    }

    #[test]
    fn info_reads_the_length_and_the_peaks_of_a_file() {
        let root = Scratch::new("info");
        root.wav("Kicks/half.wav", 2.0);
        let info = info(&root.0, "Kicks/half.wav", 16).unwrap();
        assert!((info.seconds - 2.0).abs() < 1e-9, "{}", info.seconds);
        assert_eq!(info.peaks.len(), 16);
        assert!(info.peaks[..8].iter().all(|peak| (peak - 0.5).abs() < 0.01), "{:?}", info.peaks);
        assert!(info.peaks[8..].iter().all(|peak| *peak == 0.0), "{:?}", info.peaks);
    }

    #[test]
    fn info_refuses_a_file_that_is_not_audio() {
        let root = Scratch::new("info_text");
        root.text("notes.txt");
        root.text("broken.wav");
        assert!(info(&root.0, "notes.txt", 16).unwrap_err().contains("not an audio file"));
        assert!(info(&root.0, "broken.wav", 16).unwrap_err().contains("cannot be played"));
    }

    #[test]
    fn a_search_finds_files_by_every_word_of_their_name_in_every_folder() {
        let first = Scratch::new("search_a");
        let second = Scratch::new("search_b");
        first.wav("Kicks/Deep Kick 01.wav", 0.1);
        first.wav("Kicks/Kick Short.wav", 0.1);
        first.text("Kicks/deep kick notes.txt");
        second.wav("One shots/deep kick.mp3", 0.1);
        let folders = [Folder { id: 1, path: first.0.clone() }, Folder { id: 2, path: second.0.clone() }];

        let found = search(&folders, "KICK deep");
        let names: Vec<(u32, &str)> = found.files.iter().map(|hit| (hit.folder, hit.file.relative.as_str())).collect();
        assert_eq!(names, [(1, "Kicks/Deep Kick 01.wav"), (2, "One shots/deep kick.mp3")]);
        assert!(!found.more);
        assert!(search(&folders, "   ").files.is_empty());
    }

    #[test]
    fn a_folder_of_ten_thousand_files_lists_without_opening_them() {
        let root = Scratch::new("many");
        // Files of no audio at all: a listing that opened them would fail
        // to read their length, and would take far longer.
        for i in 0..10_000 {
            std::fs::write(root.0.join(format!("hit {i}.wav")), b"").unwrap();
        }
        let started = std::time::Instant::now();
        let listing = list(&root.0, "").unwrap();
        let took = started.elapsed();
        assert_eq!(listing.files.len(), 10_000);
        assert_eq!(listing.files[2].name, "hit 2.wav");
        assert!(took < std::time::Duration::from_secs(2), "the listing took {took:?}");
        let found = search(&[Folder { id: 1, path: root.0.clone() }], "hit");
        assert_eq!(found.files.len(), MOST_SEARCH_RESULTS);
        assert!(found.more, "a search that finds more than it returns says so");
    }

    #[test]
    fn an_added_folder_keeps_its_id_and_a_removed_one_goes() {
        let mut folders = Folders::default();
        let kicks = folders.add(PathBuf::from("/samples/kicks"));
        let snares = folders.add(PathBuf::from("/samples/snares"));
        assert_eq!((kicks.id, snares.id), (1, 2));
        assert_eq!(folders.add(PathBuf::from("/samples/kicks")).id, 1, "adding a folder twice keeps one");
        folders.remove(1);
        assert!(folders.get(1).is_err());
        assert_eq!(folders.add(PathBuf::from("/samples/loops")).id, 3);
        let stored: Folders = serde_json::from_str(&serde_json::to_string(&folders).unwrap()).unwrap();
        assert_eq!(stored.folders, folders.folders);
    }

    #[test]
    fn the_missing_files_of_a_project_are_the_audio_paths_that_are_gone() {
        let root = Scratch::new("missing");
        let here = root.wav("here.wav", 0.1).display().to_string();
        let gone = root.0.join("gone.wav").display().to_string();
        let folder = root.0.join("folder.wav");
        std::fs::create_dir_all(&folder).unwrap();
        let folder = folder.display().to_string();
        let paths = vec![here, gone.clone(), folder.clone(), "relative/kick.wav".into(), "/etc/hosts".into()];
        assert_eq!(missing(&paths), vec![gone, folder], "an absolute audio path that is not a file is missing");
    }

    #[test]
    fn audio_names_are_the_formats_the_engine_plays() {
        for name in ["a.wav", "a.WAV", "a.mp3", "a.flac", "a.aif", "a.aiff"] {
            assert!(is_audio_name(name), "{name}");
        }
        for name in ["a.ogg", "a.m4a", "a", "._a.wav", "a.wav.asd"] {
            assert!(!is_audio_name(name), "{name}");
        }
    }
}
