//! One preview plan per call. All frames, time labels and audio in a reply
//! refer to that plan, even if the user edits the song while it renders.

use std::path::Path;

use base64::{engine::general_purpose::STANDARD, Engine};
use lovelace::audition::Position;
use serde_json::{json, Value};
use strok_motion::{AudioCache, Preview, PreviewInfo};

use super::{
    about, compact, load, open, picture, schema, song, song_args, with, Args, Output, OVERWRITE,
};
use crate::mcp::listen::{self, Clip};
use crate::project_document::VideoDocument;
use crate::session::Session;
use crate::video;

const MAX_FRAMES: usize = 8;
const MAX_PIXELS: u64 = 4_000_000;
const DEFAULT_WIDTH: u32 = 480;
const MAX_WIDTH: u32 = 1280;

pub(super) fn definitions() -> Vec<Value> {
    let drawing = with(
        song_args(),
        json!({
            "file": {"type": "string", "description": "A .strok file. Omit file and source for a song's existing picture."},
            "source": {"type": "string", "description": "Inline Strøk draft to try without saving. Use instead of file."},
            "path": {"type": "string", "description": "With source, resolve relative resources beside this file."}
        }),
    );
    vec![
        json!({
            "name": "composition_guide",
            "title": "Start a composition",
            "description": "Get a working two-bar score and matching animation, a logo placement example and a short guide to the Lovelace and Strøk languages. No project needed.",
            "inputSchema": schema(json!({}), &[]),
            "annotations": {"readOnlyHint": true}
        }),
        json!({
            "name": "preview_song",
            "title": "Listen to a passage",
            "description": "Return a short stereo WAV directly in the reply, through the same mixer as render_song. Start at zero or a later time to check an edit. The clip ends at the end of the mix. Writes no files.",
            "inputSchema": schema(with(song_args(), json!({
                "start_s": {"type": "number", "minimum": 0, "default": 0, "description": "Start time in seconds."},
                "duration_s": {"type": "number", "exclusiveMinimum": 0, "maximum": 10, "default": 4}
            })), &["song"]),
            "annotations": {"readOnlyHint": true}
        }),
        json!({
            "name": "preview_video",
            "title": "See timed frames and hear the soundtrack",
            "description": "Preview a project song, the open song, a .strok file or inline source. Optionally pair a draft with a song. Returns the timeline, shots and PNGs in request order. Add audio_duration_s to listen from the first frame. An explicit Strøk soundtrack takes priority over the song mix.",
            "inputSchema": schema(with(drawing.clone(), json!({
                "at": {"type": "array", "items": {"oneOf": [{"type": "number", "minimum": 0},{"type": "string"}]}, "maxItems": MAX_FRAMES, "default": [0], "description": "Zero-based positions, e.g. [0, 1.25, \"4beats\", \"2bars\"]. Use [] for timeline only."},
                "width": {"type": "integer", "minimum": 1, "maximum": MAX_WIDTH, "default": DEFAULT_WIDTH, "description": "PNG width. Up to four megapixels across all frames."},
                "layers": {"type": "boolean", "default": false, "description": "Include names and bounds in document coordinates at the first frame of a single scene."},
                "audio_duration_s": {"type": "number", "exclusiveMinimum": 0, "maximum": 10, "description": "Also return this many seconds of WAV from the first position."}
            })), &[]),
            "annotations": {"readOnlyHint": true}
        }),
        json!({
            "name": "render_video",
            "title": "Export an MP4",
            "description": "Export the same composition as preview_video, with its soundtrack or the song's mix. Use a short range to check a passage first. Requires ffmpeg. Use write_video to keep the editable project.",
            "inputSchema": schema(with(drawing, json!({
                "save_to": {"type": "string", "description": "Destination .mp4 path."},
                "overwrite": {"type": "boolean", "description": OVERWRITE},
                "range": {"type": "string", "description": "Optional start..end, e.g. 1s..4s or 0bars..2bars. Positions count from zero."},
                "width": {"type": "integer", "minimum": 1, "maximum": 4096, "description": "Output width, preserving aspect ratio. Defaults to the document width."}
            })), &["save_to"]),
            "annotations": {"readOnlyHint": false, "destructiveHint": true}
        }),
    ]
}

/// Ship the same small, executable pair we exercise through the stdio server.
pub(super) fn guide() -> Output {
    compact(&json!({
        "music": include_str!("../../../../../examples/first-cut/first-cut.lace"),
        "picture": include_str!("../../../../../examples/first-cut/first-cut.strok"),
        "logo": "shape logo template=image\n  src \"logo.png\"\nplace brand shape=logo center=480,220 size=240xauto",
        "workflow": [
            "Adapt music and send it as text to write_song_text with save_to ending in .lace. Use preview_song to listen.",
            "Pass that path as song, picture as source, at [0, \"1bar\", \"7beats\"] and audio_duration_s 4 to preview_video. Revise and repeat.",
            "Use write_video with the same song and source and a new .lvld save_to. Pass the saved project as song to preview_video and render_video."
        ],
        "music_notes": "Note lengths are fractions of a whole note. D4:8 is an eighth, r:4 a quarter rest. Join notes with >> or stack pitches like [D3 A3 F#4]:2. @pitch follows each note.",
        "picture_notes": "Shapes are reusable. Place them in paint order with named instances. Coordinates start at top left. $t is local seconds and $beat counts from zero. Omit an explicit tempo and audio to follow the project. Add the logo snippet after the background and set path to a filename beside the supplied logo.",
        "soundtrack": "For audio-reactive motion add audio=\"score.lace\" to the timeline. This replaces the project mix and provides $rms, $bass, $onset and $stem_keys. The score remains an external file."
    })).into()
}

fn number(args: &Args, key: &str) -> Result<Option<f64>, String> {
    args.0
        .get(key)
        .map(|v| {
            v.as_f64()
                .filter(|n| n.is_finite())
                .ok_or_else(|| format!("Give a finite number for `{key}`."))
        })
        .transpose()
}

fn width(args: &Args, max: u32) -> Result<Option<u32>, String> {
    args.0
        .get("width")
        .map(|v| {
            v.as_u64()
                .and_then(|w| u32::try_from(w).ok())
                .filter(|w| (1..=max).contains(w))
                .ok_or_else(|| format!("`width` must be a whole number from 1 to {max}."))
        })
        .transpose()
}

fn audio_info(clip: &Clip) -> Value {
    json!({
        "start_s": clip.start_s,
        "duration_s": clip.duration_s,
        "sample_rate": clip.sample_rate,
        "channels": clip.channels,
    })
}

fn media_block(kind: &str, mime: &str, bytes: &[u8]) -> Value {
    let mut block = json!({"type": kind, "mimeType": mime});
    block["data"] = Value::String(STANDARD.encode(bytes));
    block
}

fn audio(clip: Clip) -> Value {
    media_block("audio", "audio/wav", &clip.wav)
}

pub(super) fn preview_song(args: &Args) -> Result<Output, String> {
    let start = number(args, "start_s")?.unwrap_or(0.);
    let duration = number(args, "duration_s")?.unwrap_or(4.);
    let (loaded, open) = load(args)?;
    let clip = listen::song(&loaded.session, start, duration)?;
    let mut reply = about(compact(&audio_info(&clip)), &open);
    reply.media.push(audio(clip));
    Ok(reply)
}

struct Composition {
    preview: Preview,
    song: Option<Session>,
    about: Option<String>,
}

/// The app keeps picture and mixer data separately. Do not pair two different
/// revisions if a person edited or switched songs between those reads.
fn open_drawing(args: &Args, window: &open::OpenSong) -> Result<VideoDocument, String> {
    let (video, _) = open::read_video(args.maybe_text("app_profile")?)?;
    if video["song_base"] != window.base {
        return Err("The open song changed while reading its picture. Try the preview again with the latest Lovelace app.".into());
    }
    let mut draft = if args.0.contains_key("source") || args.0.contains_key("path") {
        picture::drawing(args, None)?
    } else {
        VideoDocument {
            source: video["source"]
                .as_str()
                .ok_or("The open song has no picture. Give an inline `source` or a .strok `file`.")?
                .to_owned(),
            path: None,
        }
    };
    if draft.path.is_none() {
        draft.path = video["path"]
            .as_str()
            .or_else(|| video["project_path"].as_str())
            .map(str::to_owned);
    }
    Ok(draft)
}

impl Composition {
    fn prepare(args: &Args, cache: &mut AudioCache) -> Result<Self, String> {
        let (loaded, window) = if args.0.contains_key("song") {
            let (loaded, window) = load(args)?;
            (Some(loaded), window)
        } else {
            if args.0.contains_key("project_song") || args.0.contains_key("app_profile") {
                return Err("Give `song` when using `project_song` or `app_profile`.".into());
            }
            (None, None)
        };
        let drawing = match &window {
            Some(window) if !args.0.contains_key("file") => open_drawing(args, window)?,
            _ => picture::drawing(args, loaded.as_ref())?,
        };
        let song = loaded.map(|loaded| loaded.session);
        let options = song.as_ref().map(video::song_options).unwrap_or_default();
        let preview = video::prepare_preview(
            &drawing.source,
            Some(Path::new(
                drawing.path.as_deref().unwrap_or("./untitled.strok"),
            )),
            options,
            cache,
        )?;
        Ok(Self {
            preview,
            song,
            about: window.map(|w| w.about),
        })
    }

    fn soundtrack(&self, info: &PreviewInfo) -> &'static str {
        if info.has_audio {
            "document"
        } else if self.song.as_ref().is_some_and(|s| !s.tracks.is_empty()) {
            "song"
        } else {
            "silent"
        }
    }

    fn listen(&self, info: &PreviewInfo, start: f64, duration: f64) -> Result<Clip, String> {
        let duration = duration.min(info.duration - start);
        if duration <= 0. {
            return Err("Choose a first frame before the end to hear audio.".into());
        }
        if let Some(track) = self.preview.soundtrack() {
            return listen::excerpt(
                &track.samples,
                track.sample_rate,
                track.channels,
                start,
                duration,
            );
        }
        if info.has_audio {
            return Err("Inline soundtrack playback needs a .lace or .wav soundtrack. Other formats can still be exported with render_video.".into());
        }
        let song = self
            .song
            .as_ref()
            .filter(|s| !s.tracks.is_empty())
            .ok_or("The picture is silent. Supply a song or omit `audio_duration_s`.")?;
        listen::song(song, start, duration)
    }
}

fn positions(args: &Args) -> Result<Vec<Position>, String> {
    let Some(at) = args.0.get("at") else {
        return Ok(vec![Position::Seconds(0.)]);
    };
    let items = at
        .as_array()
        .filter(|v| v.len() <= MAX_FRAMES)
        .ok_or_else(|| {
            format!(
                "Give `at` as a list of up to {MAX_FRAMES} positions, e.g. [0, 1.5, \"2bars\"]."
            )
        })?;
    items
        .iter()
        .map(|value| match value {
            Value::String(s) => s.parse(),
            _ => value
                .as_f64()
                .filter(|s| s.is_finite() && *s >= 0.)
                .map(Position::Seconds)
                .ok_or_else(|| {
                    "Use non-negative seconds or positions such as 2bars in `at`.".into()
                }),
        })
        .collect()
}

pub(super) fn preview_video(args: &Args, cache: &mut AudioCache) -> Result<Output, String> {
    let positions = positions(args)?;
    let width = width(args, MAX_WIDTH)?.unwrap_or(DEFAULT_WIDTH);
    let layers = args.flag("layers", false)?;
    let audio_duration = number(args, "audio_duration_s")?;
    if audio_duration.is_some_and(|s| s <= 0. || s > 10.) {
        return Err("`audio_duration_s` must be greater than zero and at most 10 seconds.".into());
    }
    if positions.is_empty() && (layers || audio_duration.is_some()) {
        return Err("Give at least one position in `at` to inspect layers or hear audio.".into());
    }

    let composition = Composition::prepare(args, cache)?;
    let preview = &composition.preview;
    let info = preview.info();
    let height = (width as f64 * info.height / info.width).round().max(1.);
    if height * width as f64 * positions.len() as f64 > MAX_PIXELS as f64 {
        return Err(
            "The PNGs exceed four megapixels. Reduce `width` or request fewer frames.".into(),
        );
    }
    let times: Vec<_> = positions
        .into_iter()
        .map(|p| preview.seconds_at(p))
        .collect();
    if let Some(t) = times.iter().find(|t| !t.is_finite() || **t > info.duration) {
        return Err(format!(
            "The position {t}s is outside the picture. Choose a time from 0 to {}s.",
            info.duration
        ));
    }
    let mut meta =
        json!({"timeline": info, "times_s": times, "soundtrack": composition.soundtrack(&info)});
    if layers {
        if !info.shots.is_empty() {
            return Err("For layers, preview the individual .strok shot using `file`. Omit `layers` for a sequence.".into());
        }
        meta["layers"] = json!(preview.layers(times[0]).map_err(|e| format!("{e:#}"))?);
    }
    let clip = audio_duration
        .map(|length| composition.listen(&info, times[0], length))
        .transpose()?;
    let mut media = Vec::with_capacity(times.len() + usize::from(clip.is_some()));
    for time in times {
        let png = preview
            .frame(time, width)
            .map_err(|e| format!("At {time}s: {e:#}"))?;
        media.push(media_block("image", "image/png", &png));
    }
    if let Some(clip) = clip {
        meta["audio"] = audio_info(&clip);
        media.push(audio(clip));
    }
    Ok(Output {
        text: compact(&meta),
        about: composition.about,
        media,
    })
}

pub(super) fn render_video(args: &Args, cache: &mut AudioCache) -> Result<Output, String> {
    let save_to = args.text("save_to")?;
    let overwrite = args.flag("overwrite", false)?;
    if !save_to.to_ascii_lowercase().ends_with(".mp4") {
        return Err("Choose a .mp4 destination for `save_to`.".into());
    }
    song::writable(save_to, overwrite)?;
    let width = width(args, 4096)?;
    let passage = args.maybe_text("range")?.map(str::parse).transpose()?;
    let composition = Composition::prepare(args, cache)?;
    let info = composition.preview.info();
    let out_width = width.map_or(info.width.round().max(1.), f64::from);
    let out_height = (out_width * info.height / info.width).round().max(1.);
    if out_width > 8192. || out_height > 8192. || out_width * out_height > 33_554_432. {
        return Err("The movie dimensions are too large. Reduce `width` or adjust the document's aspect ratio.".into());
    }
    let soundtrack = composition.soundtrack(&info);
    let report = video::export_movie(
        &composition.preview,
        composition.song,
        Path::new(save_to),
        width,
        passage,
        overwrite,
    )?;
    let meta = json!({
        "saved": save_to,
        "duration_s": report.duration,
        "frames": report.frames,
        "fps": report.fps,
        "width": report.width,
        "height": report.height,
        "soundtrack": soundtrack,
    });
    Ok(Output {
        text: compact(&meta),
        about: composition.about,
        ..Output::default()
    })
}
