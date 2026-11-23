// The audio files the engine plays. The engine tells the formats apart by
// their first bytes. The app tells them apart by their names, so it can list
// and filter files without opening them. The backend keeps the same list in
// daw/src-tauri/src/file_browser.rs.

/** The extensions of the audio files the engine plays. */
export const AUDIO_EXTENSIONS = ["wav", "mp3", "flac", "aif", "aiff"] as const;

/** The formats, as a musician reads them in a hint. */
export const AUDIO_FORMATS = "WAV, MP3, FLAC, AIFF";

/** Whether `path` names an audio file the engine plays. A name that starts
 *  with a dot is a hidden file, such as the `._kick.wav` that macOS writes on
 *  other disks, and is not audio. */
export function isAudioPath(path: string): boolean {
  const name = path.slice(Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1);
  if (name.startsWith(".")) return false;
  const dot = name.lastIndexOf(".");
  if (dot < 0) return false;
  return (AUDIO_EXTENSIONS as readonly string[]).includes(name.slice(dot + 1).toLowerCase());
}
