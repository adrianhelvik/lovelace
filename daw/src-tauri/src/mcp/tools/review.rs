//! One preview plan per call. All frames, time labels and audio in a reply
//! refer to that plan, even if the user edits the song while it renders.

use std::path::Path;

use base64::{engine::general_purpose::STANDARD, Engine};
use lovelace::audition::{Passage, Position};
use serde_json::{json, Value};
use strok_motion::{Preview, PreviewInfo};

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
const MOTION_WIDTH: u32 = 640;
const MOTION_SECONDS: f64 = 4.;
const MAX_MOTION_SECONDS: f64 = 10.;
const MAX_MOTION_FRAMES: u32 = 600;
/// Enough light to judge a room by.
const FRAME_QUALITY: f64 = 0.06;
const MOTION_QUALITY: f64 = 0.03;

fn quality_schema(default: f64) -> Value {
    json!({"type": "number", "exclusiveMinimum": 0, "maximum": 1, "default": default, "description": "How much light a `world` gets. Low values are quick and a little soft, and 1 is for the finished film. Flat drawings always look the same."})
}

fn quality(args: &Args, default: f64) -> Result<f64, String> {
    match number(args, "quality")? {
        Some(q) if q > 0. && q <= 1. => Ok(q),
        Some(_) => Err("`quality` must be greater than 0 and at most 1.".into()),
        None => Ok(default),
    }
}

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
            "description": "Get a working two-bar score and matching animation, a speech-to-singing score, a logo placement example and a short guide to the Lovelace and Strøk languages. No project needed.",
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
                "quality": quality_schema(FRAME_QUALITY),
                "layers": {"type": "boolean", "default": false, "description": "Measure a single scene at the first position in `at`. `layers` holds names and bounds on the page. With a `world` in it, `things` holds the place, size and rotation of every thing in the room, the box around it from min to max, and the points that reach the furthest, such as the tip of a spout. `cameras` tells where each world is filmed from. A thing without a bbox is hidden or behind the camera. For a sequence, preview one shot with `file`."},
                "audio_duration_s": {"type": "number", "exclusiveMinimum": 0, "maximum": 10, "description": "Also return this many seconds of WAV from the first position."}
            })), &[]),
            "annotations": {"readOnlyHint": true}
        }),
        json!({
            "name": "preview_motion",
            "title": "Watch a passage with sound",
            "description": "Render a short playable MP4 to a fresh temporary file and return its path in saved. Uses the same timeline, linked footage and soundtrack as render_video. Open the file locally to judge motion and music together, then remove it when done. Requires ffmpeg.",
            "inputSchema": schema(with(drawing.clone(), json!({
                "range": {"type": "string", "description": format!("Zero-based start..end, e.g. 1s..4s or 2beats..2bars. Defaults to the first {MOTION_SECONDS} seconds or less for shorter films. Up to {MAX_MOTION_SECONDS} seconds and {MAX_MOTION_FRAMES} frames.")},
                "quality": quality_schema(MOTION_QUALITY),
                "width": {"type": "integer", "minimum": 1, "maximum": MAX_WIDTH, "description": format!("Width in pixels. Defaults to the document width up to {MOTION_WIDTH} pixels.")}
            })), &[]),
            "annotations": {"readOnlyHint": false, "destructiveHint": false}
        }),
        json!({
            "name": "render_video",
            "title": "Export an MP4",
            "description": "Export the same composition as preview_video, with its soundtrack or the song's mix. Use a short range to check a passage first. Requires ffmpeg. Use write_video to keep the editable project.",
            "inputSchema": schema(with(drawing, json!({
                "save_to": {"type": "string", "description": "Destination .mp4 path."},
                "overwrite": {"type": "boolean", "description": OVERWRITE},
                "range": {"type": "string", "description": "Optional start..end, e.g. 1s..4s or 0bars..2bars. Positions count from zero."},
                "quality": quality_schema(1.),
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
        "sounds": "ctx tempo = 100\nctx time = 4/4\n\nsynth organ = sine(@pitch) + 0.35 * sine(@pitch * 2) -> adsr(0.01, 0.2, 0.6, 0.3)\npattern riff = { D4:4 >> A4:4 >> F#4:2 }\ntrack lead { organ plays riff }\nsection verse { lead }\nsong tune { verse }\nplay(tune)",
        "sounds_notes": "+ mixes sounds and * sets a level, as a number, -6db or @velocity. Both go before ->, so the adsr shapes the whole sum. Give one sound its own filter with (saw(@pitch) -> lpf(800)) + sine(@pitch). These words belong to the language and cannot be names: synth, instrument, effect, track, pattern, drums, section, song, piece, layer, bus, master, node, mod, audio, sample, duck, at, over, out, with, from, in.",
        "voice": include_str!("../../../../../examples/voice/in-a-dream.lace"),
        "voice_phrase": include_str!("../../../../../examples/voice/home.lace"),
        "voice_notes": "The separate voice score uses English IPA. Set model to \"tract\" for the built-in electronic voice. \"af_heart\" needs the optional pack from uv run scripts/install_voices.py. Use speak for speech, sing for melody and a sung curve from 0 to 1 to move between them. A pitch array carries one vowel across notes. Use a matching length array to set each duration.",
        "picture": include_str!("../../../../../examples/first-cut/first-cut.strok"),
        "logo": "shape logo template=image\n  src \"logo.png\"\nplace brand shape=logo center=480,220 size=240xauto",
        "effects": "documentsize 480x270\ntimeline duration=2bars\n  0s..1beat core enter pop\n  7beats..2bars core leave fade\nshape night template=rectangle\n  fill #142934\nshape light template=ellipse\n  fill #ffb16b\nplace back shape=night at=0,0 size=480x270\nplace halo shape=light center=240,135 radius=70+30*$audio_bass opacity=0.3+0.5*$audio_rms blend=screen blur=12\nplace core shape=light center=240,135 radius=30+12*$stem_lead",
        "effects_notes": "With the sounds example as its song, the core of the light follows the track lead. opacity=, blend= and blur= go on the line of a place in a flat picture. opacity is from 0 to 1, blend is screen, multiply, overlay and so on, and blur is in pixels. at= is the top left corner and center= is the middle.",
        "landscape": include_str!("../../../../../strok/examples/animation/fjord.strok"),
        "realism": "For light, water, weather and landscapes, fill a shape with a shader. use \"std/nature\" as nature gives fjord, sky, stars, northern-lights, snowfall, rain, flames and smoke, as in the landscape example. Their settings follow $beat, $audio_rms or any expression. Write your own with a shader block: a line of settings, then WGSL that returns vec4f. It can use uv, pos, size, time, noise, fbm and hash. End the picture with a finish block: shutter 180 samples=8 gives motion blur, then bloom, grade, vignette and grain. use \"std/lens\" as lens adds water, rays, heat and fringe for finish. blend screen suits things that give light. preview_video shows an error with its line.",
        "room": "documentsize 1280x720\nshape sheet template=rectangle\n  fill #f6efe2\nshape words template=text\n  content \"Draw it flat.\"\n  font-size 104\n  font-family Helvetica\n  fill #1d1b20\ncomponent page\n  place paper shape=sheet at=0,0 size=1280x720\n  place title shape=words at=120,300\nworld room\n  light window\n  floor oak\n  place screen shape=page at=0,0,-0.7 size=1.6x0.9\n  place ball solid=sphere at=-0.8,0,0.3 size=0.24\n    material lacquer fill=#ff5a3c\n  camera flat fit=screen\n  camera wide from=1,0.6,3 look=0,0.36,0 focus=ball lens=41 aperture=2.8\ntimeline duration=4bars\n  0s..1bar page.title enter type\n  1bar..2bars room.camera flat -> wide ease=in-out-cubic\n  2bars-1beat..2bars room.ball enter fall ease=out-bounce",
        "room_notes": "For things with depth use a world, which is path traced and looks like a photo. Positions are x,y,z in meters and things stand on the floor. Solids: sphere, box, cylinder, cone, torus, capsule, extrude and lathe from a shape, and template=model src=\"chair.glb\". Materials have names such as oak, marble, glass, brass, lacquer, wax and velvet. light is studio, window, golden-hour, overcast or a 360 degree photo \"place.hdr\", which with backdrop sky and floor shadow puts things in that place. A camera with fit=THING shows a flat drawing exactly, so a move to another camera turns the page into a room. Flat labels can follow solid things: at=room.ball.top.",
        "model": "documentsize 640x360\nsolid seat template=model src=\"chair.glb\"\nworld hall\n  light studio\n  floor oak\n  place chair solid=seat at=-0.8,0,0 rotation=30\n  place tall solid=seat at=0.8,0,0 size=autox1.2 rotation=0,-30,0\n  place moon solid=sphere center=0,1.6,-0.5 size=0.3 visible=step(4,$beat)\n    material wax glow=1\n  camera front from=0,1.2,5 look=0,0.7,0\ntimeline duration=2bars\n  0s..1beat hall.chair enter pop\n  7beats..2bars hall.chair leave fall",
        "model_notes": "A glTF model stands at its own size in meters. size= sets its longest side, or WxH where one can be auto. scale=2 makes it twice as large as it would be. at= is where it stands and center= is where its middle is. rotation=30 turns the front to the right, around the upright axis. rotation=x,y,z turns around x, then y, then z, in degrees, counterclockwise when the axis points at you. visible=false or 0 hides a thing and its shadow. enter hides it until its line starts, and leave hides it when its line ends. preview_video with layers=true measures each thing in meters.",
        "motion_notes": "Timeline lines can leave things out. title enter rise and title leave fade bring things in and out, with fade, rise, fall, left, right, pop or type. moon at -> 40,20 goes on from where it is, and a -> b -> c passes several values. dot-* with stagger=0.1s moves many things one after another. cue drop 4bars gives a moment a name, so drop-1beat..drop is a time. The sections of the song are moments already. room.mug is a thing in a world, and card.title is a thing in a component.",
        "workflow": [
            "Adapt music and send it as text to write_song_text with save_to ending in .lace. Use preview_song to listen.",
            "Pass that path as song, picture as source, at [0, \"1bar\", \"7beats\"] and audio_duration_s 4 to preview_video. Revise and repeat.",
            "Watch the cut with preview_motion using the same song and source. Play the temporary MP4 at saved.",
            "Use write_video with the same song and source and a new .lvld save_to. Pass the saved project as song to preview_video and render_video."
        ],
        "music_notes": "Note lengths are fractions of a whole note. D4:8 is an eighth, r:4 a quarter rest. Join notes with >> or stack pitches like [D3 A3 F#4]:2. @pitch follows each note. Develop a theme with transforms: pattern answer = theme |> invert, |> reverse, |> stretch(2), |> transpose(-12), |> humanize(0.02, 0.1), |> fade_in(2bars). A chain runs from left to right. The DAW shows the notes that come out.",
        "picture_notes": "Shapes are reusable. Place them in paint order with named instances. Coordinates start at top left. $t is local seconds and $beat counts from zero. Omit an explicit tempo and audio to follow the project. Add the logo snippet after the background and set path to a filename beside the supplied logo.",
        "soundtrack": "A picture previewed or saved with a song hears it. $audio_rms, $audio_peak, $audio_bass, $audio_mid, $audio_high and $audio_onset go from 0 to 1. $stem_<track> is the level of one track, with the name get_song_text gives it. They work anywhere a number does, as in the effects example. A wrong stem gives a note with the right names. audio=\"score.lace\" in the timeline replaces the project mix, and the same names then follow that score, which remains an external file."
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
    fn prepare(args: &Args, sound: &mut video::Sound) -> Result<Self, String> {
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
        let options = song.as_ref().map(|song| video::song_options(song, sound)).unwrap_or_default();
        let preview = video::prepare_preview(
            &drawing.source,
            Some(Path::new(
                drawing.path.as_deref().unwrap_or("./untitled.strok"),
            )),
            options,
            sound,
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

pub(super) fn preview_video(args: &Args, sound: &mut video::Sound) -> Result<Output, String> {
    let positions = positions(args)?;
    let width = width(args, MAX_WIDTH)?.unwrap_or(DEFAULT_WIDTH);
    let layers = args.flag("layers", false)?;
    let quality = quality(args, FRAME_QUALITY)?;
    let audio_duration = number(args, "audio_duration_s")?;
    if audio_duration.is_some_and(|s| s <= 0. || s > 10.) {
        return Err("`audio_duration_s` must be greater than zero and at most 10 seconds.".into());
    }
    if positions.is_empty() && (layers || audio_duration.is_some()) {
        return Err("Give at least one position in `at` to inspect layers or hear audio.".into());
    }

    let composition = Composition::prepare(args, sound)?;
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
        let failed = |e| format!("{e:#}");
        meta["layers"] = json!(preview.layers(times[0]).map_err(failed)?);
        if info.has_world {
            let room = preview.room(times[0]).map_err(failed)?;
            meta["things"] = json!(room.things);
            meta["cameras"] = json!(room.cameras);
        }
    }
    let clip = audio_duration
        .map(|length| composition.listen(&info, times[0], length))
        .transpose()?;
    let mut media = Vec::with_capacity(times.len() + usize::from(clip.is_some()));
    for time in times {
        let png = preview
            .frame_with_draft(time, width, quality, None)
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

pub(super) fn preview_motion(args: &Args, sound: &mut video::Sound) -> Result<Output, String> {
    let width = width(args, MAX_WIDTH)?;
    let quality = quality(args, MOTION_QUALITY)?;
    let passage = args.maybe_text("range")?.map(str::parse).transpose()?;
    let composition = Composition::prepare(args, sound)?;
    let info = composition.preview.info();
    let width = width.unwrap_or_else(|| (info.width.round() as u32).clamp(1, MOTION_WIDTH));
    let end = info.duration.min(MOTION_SECONDS);
    let passage = passage.unwrap_or(Passage::Range(
        Position::Seconds(0.)..Position::Seconds(end),
    ));
    let span = composition
        .preview
        .export_range(Some(&passage))
        .map_err(|e| format!("{e:#}"))?;
    let duration = span.end - span.start;
    if duration > MAX_MOTION_SECONDS + 1e-6
        || (duration * info.fps).round() > f64::from(MAX_MOTION_FRAMES)
    {
        return Err(format!(
            "Choose a range of at most {MAX_MOTION_SECONDS} seconds and {MAX_MOTION_FRAMES} frames, or use render_video for a longer movie."
        ));
    }

    // Reserve our own unique path. The exporter replaces only that empty file.
    // Keep it past server shutdown on success, and unlink it on any error.
    let path = tempfile::Builder::new()
        .prefix("lovelace-preview-")
        .suffix(".mp4")
        .tempfile()
        .map_err(|e| e.to_string())?
        .into_temp_path();
    let result = movie(composition, &path, Some(width), Some(passage), quality, true)?;
    path.keep().map_err(|e| e.to_string())?;
    Ok(result)
}

pub(super) fn render_video(args: &Args, sound: &mut video::Sound) -> Result<Output, String> {
    let save_to = args.text("save_to")?;
    let overwrite = args.flag("overwrite", false)?;
    if !save_to.to_ascii_lowercase().ends_with(".mp4") {
        return Err("Choose a .mp4 destination for `save_to`.".into());
    }
    song::writable(save_to, overwrite)?;
    let width = width(args, 4096)?;
    let quality = quality(args, 1.)?;
    let passage = args.maybe_text("range")?.map(str::parse).transpose()?;
    let composition = Composition::prepare(args, sound)?;
    movie(
        composition,
        Path::new(save_to),
        width,
        passage,
        quality,
        overwrite,
    )
}

fn movie(
    composition: Composition,
    path: &Path,
    width: Option<u32>,
    passage: Option<Passage>,
    quality: f64,
    overwrite: bool,
) -> Result<Output, String> {
    let info = composition.preview.info();
    let out_width = width.map_or(info.width.round().max(1.), f64::from);
    let out_height = (out_width * info.height / info.width).round().max(1.);
    if out_width > 8192. || out_height > 8192. || out_width * out_height > 33_554_432. {
        return Err("The movie dimensions are too large. Reduce `width` or adjust the document's aspect ratio.".into());
    }
    let soundtrack = composition.soundtrack(&info);
    let span = composition
        .preview
        .export_range(passage.as_ref())
        .map_err(|e| format!("{e:#}"))?;
    let report = video::export_movie(
        &composition.preview,
        composition.song,
        path,
        width,
        passage,
        quality,
        overwrite,
    )?;
    let meta = json!({
        "saved": path.to_str().ok_or("The movie path must be valid UTF-8.")?,
        "start_s": span.start,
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
