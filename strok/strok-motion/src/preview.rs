use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use lovelace::audition::{Passage, Position};
use serde::Serialize;
use strok_core::animate::TimelineClock;
use strok_core::resolve::element_bboxes;
use strok_core::scene::{Scene, SceneNode};
use strok_core::world::survey::{self, survey, Extent, Extremes};
use strok_render::{target_dimensions, RenderContext, RenderOptions};

use crate::{evaluate_frame, media::VideoMediaCache, AnimateOptions, RenderPlan};

const STATIC_PREVIEW_DURATION: f64 = 1.0;

/// An owned rendering plan and reusable rasterization caches for a document.
pub struct Preview {
    plan: RenderPlan,
    context: RenderContext,
    render_options: RenderOptions,
    scheme: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PreviewInfo {
    pub width: f64,
    pub height: f64,
    pub duration: f64,
    pub fps: f64,
    /// Whether the document or options specify a soundtrack.
    pub has_audio: bool,
    /// Clock used for musical spans in the timeline or sequence.
    pub clock: PreviewClock,
    pub shots: Vec<PreviewShot>,
    /// Something the author should know, such as why the picture is empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Whether the film has a room with depth. Ask for a low quality first, and
    /// for the full quality when the picture stands still.
    pub has_world: bool,
    /// Whether the picture moves with the sound of the host's song. Prepare it
    /// again when the song changes.
    pub follows_song: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PreviewClock {
    pub bpm: f64,
    pub beats_per_bar: f64,
    /// Tempo changes as pairs of absolute beat and BPM, excluding the opening tempo.
    pub changes: Vec<(f64, f64)>,
    /// The parts of the song, with the second each one starts at.
    pub sections: Vec<(String, f64)>,
}

impl From<&TimelineClock> for PreviewClock {
    fn from(clock: &TimelineClock) -> Self {
        Self {
            bpm: clock.points.first().map_or(120.0, |point| point.bpm),
            beats_per_bar: clock.beats_per_bar,
            sections: clock.sections.clone(),
            changes: clock
                .points
                .iter()
                .skip(1)
                .map(|point| (point.beat, point.bpm))
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PreviewShot {
    pub name: String,
    pub path: String,
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Layer {
    pub name: String,
    pub kind: String,
    /// Bounds as [x, y, width, height] in document coordinates.
    pub bbox: Option<[f64; 4]>,
}

/// What stands in the worlds of a scene, and where they are filmed from.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Room {
    pub things: Vec<Thing>,
    pub cameras: Vec<survey::Camera>,
}

/// A thing in a world, on the page and in the room.
#[derive(Debug, Clone, Serialize)]
pub struct Thing {
    pub name: String,
    pub kind: &'static str,
    pub visible: bool,
    /// Bounds as [x, y, width, height] in document coordinates. A thing that is
    /// hidden or behind the camera has none.
    pub bbox: Option<[f64; 4]>,
    pub world: Extent,
}

/// A micrometer when a unit is a meter. Models are stored in single precision,
/// which would otherwise fill the reply with digits that mean nothing.
fn tidy<const N: usize>(values: [f64; N]) -> [f64; N] {
    // Adding zero turns -0 into 0.
    values.map(|v| (v * 1e6).round() / 1e6 + 0.0)
}

fn tidy_extent(extent: &Extent) -> Extent {
    let far = &extent.extremes;
    Extent {
        at: tidy(extent.at),
        center: tidy(extent.center),
        size: tidy(extent.size),
        rotation: tidy(extent.rotation),
        min: tidy(extent.min),
        max: tidy(extent.max),
        extremes: Extremes {
            min_x: tidy(far.min_x),
            max_x: tidy(far.max_x),
            min_y: tidy(far.min_y),
            max_y: tidy(far.max_y),
            min_z: tidy(far.min_z),
            max_z: tidy(far.max_z),
        },
    }
}

impl Preview {
    pub fn new(source: &str, path: Option<&Path>, options: &AnimateOptions) -> Result<Self> {
        let fallback = options.fallback_duration.or(Some(STATIC_PREVIEW_DURATION));
        let plan = RenderPlan::build_with_fallback(source, path, options, fallback)?;
        let (w, h) = plan.doc_size();
        if !(w.is_finite() && w > 0. && h.is_finite() && h > 0.) {
            bail!("the document needs a finite positive width and height");
        }
        Ok(Self {
            plan,
            context: RenderContext::new(),
            render_options: RenderOptions {
                background: options.background.clone(),
                color: options.color.clone(),
                resources_dir: path.and_then(Path::parent).map(Path::to_owned),
                media_resolver: Some(VideoMediaCache::new().resolver()),
                ..Default::default()
            },
            scheme: options.scheme.clone(),
        })
    }

    /// Audio already decoded or synthesized when the score clock was prepared.
    pub fn soundtrack(&self) -> Option<&lovelace::video::VideoAudioBundle> {
        self.plan.track().bundle.as_deref()
    }

    pub fn info(&self) -> PreviewInfo {
        let (width, height) = self.plan.doc_size();
        let shots = match &self.plan {
            RenderPlan::Single { .. } => Vec::new(),
            RenderPlan::Sequence { shots, .. } => shots
                .iter()
                .map(|shot| PreviewShot {
                    name: shot
                        .section
                        .clone()
                        .or_else(|| {
                            shot.path
                                .file_stem()
                                .map(|stem| stem.to_string_lossy().into_owned())
                        })
                        .unwrap_or_else(|| format!("Shot {}", shot.index + 1)),
                    path: shot.authored_path.clone(),
                    start: shot.start,
                    end: shot.end,
                })
                .collect(),
        };
        let clock = match &self.plan {
            RenderPlan::Single { track, .. } => PreviewClock::from(track.timeline_clock.as_ref()),
            RenderPlan::Sequence { track, .. } => PreviewClock::from(&track.score_clock()),
        };
        PreviewInfo {
            width,
            height,
            duration: self.plan.duration(),
            fps: self.plan.fps(),
            has_audio: self.plan.track().path.is_some(),
            clock,
            shots,
            note: self.plan.note(),
            follows_song: self.plan.track().follows_host(),
            has_world: self.plan.has_world(),
        }
    }

    /// Resolve a review position with the same musical clock as an export range.
    pub fn seconds_at(&self, position: Position) -> f64 {
        self.plan.track().seconds_at(position)
    }

    /// Resolve export limits before the host spends time rendering a mix.
    pub fn export_range(&self, passage: Option<&Passage>) -> Result<std::ops::Range<f64>> {
        self.plan.track().require_song()?;
        self.plan.span(passage)
    }

    /// Encode the reviewed timeline without rebuilding its clock, reloading the
    /// sequence, or synthesizing a second copy of the score.
    pub fn export(
        &self,
        out: &Path,
        width: Option<u32>,
        passage: Option<Passage>,
        fallback_audio: Option<PathBuf>,
        quality: f64,
    ) -> Result<crate::VideoReport> {
        self.plan.track().require_song()?;
        let options = AnimateOptions {
            width,
            world_samples: Some(quality),
            passage,
            fallback_audio,
            background: self.render_options.background.clone(),
            color: self.render_options.color.clone(),
            scheme: self.scheme.clone(),
            ..Default::default()
        };
        crate::encode_plan(
            &self.plan,
            self.render_options.resources_dir.as_deref(),
            &options,
            out,
            crate::VideoFormat::from_path(out)?,
            std::time::Instant::now(),
        )
    }

    /// Render an absolute document timestamp to PNG, preserving its aspect ratio.
    pub fn frame(&self, time: f64, width: u32) -> Result<Vec<u8>> {
        self.frame_with_draft(time, width, 1.0, None)
    }

    /// During direct manipulation only the single scene's geometry changes.
    /// Reuse its score, resources and clock until the pointer is released.
    /// `quality` is the share of their light that worlds get, up to 1.
    pub fn frame_with_draft(
        &self,
        time: f64,
        width: u32,
        quality: f64,
        draft: Option<&str>,
    ) -> Result<Vec<u8>> {
        let time = self.clamped_time(time)?;
        if width == 0 {
            bail!("preview width must be greater than 0");
        }
        let (doc_w, doc_h) = self.plan.doc_size();
        let (width, height) = target_dimensions(doc_w, doc_h, Some(width), None);
        let (png, _) = self.plan.render_png_at(
            &self.context,
            time,
            width,
            height,
            &RenderOptions {
                world_samples: Some(quality),
                ..self.render_options.clone()
            },
            self.scheme.as_deref(),
            false,
            draft,
        )?;
        Ok(png)
    }

    /// The scene as it is at one moment. A sequence has no scene of its own.
    fn scene_at(&self, time: f64) -> Result<Option<Scene>> {
        let time = self.clamped_time(time)?;
        let RenderPlan::Single {
            source,
            file_path,
            duration,
            fps,
            track,
            ..
        } = &self.plan
        else {
            return Ok(None);
        };
        let context = track.timeline_context(time, *duration, *fps);
        let scheme = self.scheme.as_deref();
        evaluate_frame(source, file_path.as_deref(), context, scheme).map(Some)
    }

    /// Return what stands in the worlds of a single scene, in the order it is
    /// written.
    pub fn room(&self, time: f64) -> Result<Room> {
        let Some(scene) = self.scene_at(time)? else {
            return Ok(Room::default());
        };
        let found = survey(&scene);
        let things = found.things.into_iter().map(|thing| Thing {
            name: thing.name,
            kind: thing.kind,
            visible: thing.visible,
            bbox: thing
                .bbox
                .map(|(x0, y0, x1, y1)| tidy([x0, y0, x1 - x0, y1 - y0])),
            world: tidy_extent(&thing.world),
        });
        let cameras = found.cameras.into_iter().map(|camera| survey::Camera {
            eye: tidy(camera.eye),
            look: tidy(camera.look),
            ..camera
        });
        Ok(Room {
            things: things.collect(),
            cameras: cameras.collect(),
        })
    }

    /// Return visible document nodes in paint order for single-scene previews.
    pub fn layers(&self, time: f64) -> Result<Vec<Layer>> {
        let Some(scene) = self.scene_at(time)? else {
            return Ok(Vec::new());
        };
        let boxes = element_bboxes(&scene);
        Ok(scene
            .nodes
            .iter()
            .filter_map(|node| {
                let (name, kind) = match node {
                    SceneNode::Place(node) => (
                        &node.name,
                        scene.find_shape(&node.shape_ref).map_or_else(
                            || "unknown".to_owned(),
                            |shape| shape.template.to_string(),
                        ),
                    ),
                    SceneNode::Group(node) => (&node.name, "group".to_owned()),
                    SceneNode::Boolean(node) => (&node.name, format!("boolean-{}", node.op.name())),
                    SceneNode::Frame(node) => (&node.name, "frame".to_owned()),
                    SceneNode::Instance(node) => (&node.name, "instance".to_owned()),
                    SceneNode::World(node) => (&node.name, "world".to_owned()),
                    SceneNode::Link(_) => return None,
                };
                Some(Layer {
                    name: name.clone(),
                    kind,
                    bbox: node_bounds(node, &boxes)
                        .map(|(x0, y0, x1, y1)| [x0, y0, x1 - x0, y1 - y0]),
                })
            })
            .collect())
    }

    fn clamped_time(&self, time: f64) -> Result<f64> {
        if !time.is_finite() {
            bail!("preview time must be finite");
        }
        Ok(time.clamp(0.0, self.plan.duration()))
    }
}

type Bounds = (f64, f64, f64, f64);

fn node_bounds(node: &SceneNode, boxes: &HashMap<String, Bounds>) -> Option<Bounds> {
    match node {
        SceneNode::Place(node) => boxes.get(&node.name).copied(),
        SceneNode::Group(node) => node
            .children
            .iter()
            .filter_map(|child| node_bounds(child, boxes))
            .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))),
        SceneNode::Boolean(node) => boxes.get(&node.name).copied(),
        SceneNode::Frame(node) => boxes.get(&node.name).copied(),
        SceneNode::Instance(node) => boxes.get(&node.name).copied(),
        SceneNode::World(node) => boxes.get(&node.name).copied(),
        SceneNode::Link(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::soundtrack::Soundtrack;
    use crate::{render_frames_dir, render_video, Heard, HostAudio, TempFileGuard, Wanted};
    use lovelace::audio::beat_map::BeatMap;
    use lovelace::video::{analyze_mix, Mix, VideoSection};
    use std::process::Command;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use strok_core::animate::TimeValue;

    const CARD: &str = "documentsize 64x32
shape card template=rectangle
  fill #2288ff
place moving shape=card at=5*$beat,2*$t size=8x8
group fixed at=30,4
  place child shape=card at=2,3 size=6x9
";

    #[test]
    fn a_film_tells_whether_it_has_a_world_wherever_that_is() {
        let has_world = |source: &str| {
            Preview::new(source, None, &AnimateOptions::default())
                .unwrap()
                .info()
                .has_world
        };
        let world = "world room\n  place ball solid=sphere at=0,0,0 size=1\n";
        let inside = world.replace('\n', "\n  ");
        assert!(!has_world("documentsize 64x32\n"));
        assert!(has_world(&format!("documentsize 64x32\n{world}")));
        assert!(has_world(&format!(
            "documentsize 64x32\ncomponent stage\n  {inside}\ninstance one from=stage\n"
        )));
    }

    #[test]
    fn a_room_is_measured_beside_the_layers() {
        let source = "documentsize 64x32
world room
  place mug solid=box at=0,0,0 size=0.3
  place lid solid=box on=mug size=0.1 visible=false
  camera a from=0,0.6,3 look=0,0.3,0
timeline duration=2s
  0s..2s room.mug at 0,0,0 -> 0.1,0,0 ease=linear
";
        let preview = Preview::new(source, None, &AnimateOptions::default()).unwrap();
        let layers = preview.layers(1.0).unwrap();
        // The things are not layers, since a person cannot drag them on the page.
        assert_eq!(layers.len(), 1);
        assert_eq!((&*layers[0].name, &*layers[0].kind), ("room", "world"));

        let room = preview.room(1.0).unwrap();
        let said = serde_json::to_value(&room).unwrap();
        assert_eq!(
            said["things"][0]["world"],
            serde_json::json!({
                "at": [0.05, 0.0, 0.0],
                "center": [0.05, 0.15, 0.0],
                "size": [0.3, 0.3, 0.3],
                "rotation": [0.0, 0.0, 0.0],
                "min": [-0.1, 0.0, -0.15],
                "max": [0.2, 0.3, 0.15],
                "extremes": {
                    "min_x": [-0.1, 0.15, 0.0], "max_x": [0.2, 0.15, 0.0],
                    "min_y": [0.05, 0.0, 0.0], "max_y": [0.05, 0.3, 0.0],
                    "min_z": [0.05, 0.15, -0.15], "max_z": [0.05, 0.15, 0.15],
                },
            })
        );
        let [x, y, w, h] = room.things[0].bbox.unwrap();
        assert!(x > 0.0 && y > 0.0 && x + w < 64.0 && y + h < 32.0);
        assert!(!room.things[1].visible && room.things[1].bbox.is_none());
        assert_eq!(room.things[1].world.at, [0.05, 0.3, 0.0]);
        assert_eq!(
            said["cameras"],
            serde_json::json!([{"world": "room", "eye": [0.0, 0.6, 3.0], "look": [0.0, 0.3, 0.0]}])
        );

        let flat = Preview::new(CARD, None, &AnimateOptions::default()).unwrap();
        assert!(flat.room(0.0).unwrap().things.is_empty());
    }

    /// A host whose song is loud in its first second, with a kick in the other.
    /// It counts how many times it had to listen.
    fn host() -> (AnimateOptions, Arc<AtomicUsize>) {
        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        let listen = move |wanted: &Wanted| {
            count.fetch_add(1, Ordering::Relaxed);
            let rate = 8_000;
            let samples: Vec<f32> = (0..2 * rate)
                .map(|i| {
                    if i < rate {
                        (i as f32 * 0.4).sin()
                    } else {
                        0.0
                    }
                })
                .collect();
            let quiet_then_loud = (0..63).map(|i| if i < 32 { 0.0 } else { 0.5 }).collect();
            let mix = Mix {
                samples: &samples,
                channels: 1,
                sample_rate: rate as u32,
                map: &BeatMap::new(f64::from(rate), 60.0, &[]),
                beats_per_bar: 4.0,
                sections: Vec::new(),
                stems: [("kick".to_string(), quiet_then_loud)].into(),
            };
            Ok(Heard {
                signals: Arc::new(analyze_mix(mix, wanted.fps)),
                stems: vec!["kick".into(), "pad".into()],
            })
        };
        let part = |name: &str, start_s, end_s| VideoSection {
            name: name.into(),
            start_s,
            end_s,
            start_beat: start_s,
            end_beat: end_s,
            tempo: 60.0,
        };
        let options = AnimateOptions {
            fps: Some(10.0),
            fallback_duration: Some(2.0),
            host_clock: Some((BeatMap::new(48_000.0, 60.0, &[]), 4.0)),
            host_sections: vec![part("calm", 0.0, 1.0), part("drop", 1.0, 2.0)],
            host_audio: Some(HostAudio::new(listen)),
            ..Default::default()
        };
        (options, asked)
    }

    fn meter(name: &str) -> String {
        CARD.replace(
            "at=5*$beat,2*$t size=8x8",
            &format!("at=0,0 size=(8+40*${name})x8"),
        )
    }

    #[test]
    fn a_picture_without_a_soundtrack_follows_the_song_of_its_host() {
        let (options, asked) = host();
        let width = |preview: &Preview, t| preview.layers(t).unwrap()[0].bbox.unwrap()[2];
        let loud = Preview::new(&meter("audio_rms"), None, &options).unwrap();
        assert!(width(&loud, 0.5) > 40.0 && width(&loud, 1.8) < 12.0);
        let kick = Preview::new(&meter("stem_kick"), None, &options).unwrap();
        assert!(width(&kick, 0.5) < 9.0 && width(&kick, 1.8) > 40.0);
        assert_eq!(asked.load(Ordering::Relaxed), 2);

        // The host has the sound, so nothing here says that the document does.
        let info = kick.info();
        assert!(info.follows_song && !info.has_audio && info.note.is_none());
        assert!(kick.soundtrack().is_none());
        assert_eq!(info.duration, 2.0);

        // What is exported is what was seen.
        let dir = std::env::temp_dir().join(format!("strok-host-song-{}", std::process::id()));
        render_frames_dir(&meter("audio_rms"), None, &options, &dir).unwrap();
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|f| f.path())
            .collect();
        files.sort();
        let frames: Vec<_> = files.iter().map(|f| std::fs::read(f).unwrap()).collect();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(frames.len(), 20);
        for i in [0, 5, 18] {
            assert_eq!(
                frames[i],
                loud.frame(i as f64 / 10.0, 64).unwrap(),
                "frame {i}"
            );
        }
        assert_ne!(frames[5], frames[18]);
    }

    #[test]
    fn a_broken_song_leaves_the_picture_visible_and_stops_an_export() {
        let (mut options, _) = host();
        options.host_audio = Some(HostAudio::new(|_| Err("bass: expected a value".into())));
        for name in ["audio_rms", "stem_kick"] {
            let source = meter(name);
            let preview = Preview::new(&source, None, &options).unwrap();
            let info = preview.info();
            let note = info.note.unwrap();
            assert!(note.contains("bass: expected a value"), "{note}");
            assert!(!note.contains("no stem"), "{note}");
            // It is prepared again when the song works.
            assert!(info.follows_song);
            assert_eq!(preview.layers(0.5).unwrap()[0].bbox.unwrap()[2], 8.0);
            assert!(!preview.frame(0.5, 64).unwrap().is_empty());

            let folder = std::env::temp_dir();
            let out = folder.join(format!("strok-broken-song-{}.mp4", std::process::id()));
            let failures = [
                preview.export_range(None).err(),
                preview.export(&out, None, None, None, 1.0).err(),
                render_video(&source, None, &options, &out).err(),
                render_frames_dir(&source, None, &options, &out).err(),
            ];
            for (i, failure) in failures.into_iter().enumerate() {
                let failure = failure.unwrap_or_else(|| panic!("export {i} did not fail"));
                assert!(failure.to_string().contains("bass: expected"), "{failure}");
            }
            assert!(!out.exists());
        }
        // A picture that does not listen has nothing to do with the song.
        let quiet = Preview::new(CARD, None, &options).unwrap();
        assert!(quiet.info().note.is_none() && quiet.export_range(None).is_ok());
    }

    #[test]
    fn a_shot_and_a_moment_find_a_section_with_a_space_in_its_name() {
        let (mut options, _) = host();
        options.host_sections[1].name = "Big Drop".into();
        let timed = format!(
            "{CARD}timeline duration=2s\n  big_drop..2s moving at 0,0 -> 30,0 ease=linear\n"
        );
        let timed = Preview::new(&timed, None, &options).unwrap();
        assert_eq!(
            timed.layers(1.5).unwrap()[0].bbox,
            Some([15.0, 0.0, 8.0, 8.0])
        );

        let root = std::env::temp_dir();
        let shot = format!("strok-spaced-section-{}.strok", std::process::id());
        let _cleanup = TempFileGuard(root.join(&shot));
        std::fs::write(root.join(&shot), CARD).unwrap();
        let film = format!(
            "documentsize 64x32\nsequence fps=10\n  shot \"{shot}\" section=calm\n  \
             shot \"{shot}\" section=\"Big Drop\"\n"
        );
        let film = Preview::new(&film, Some(&root.join("film.strok")), &options).unwrap();
        let shots = film.info().shots;
        assert_eq!(shots[1].name, "Big Drop");
        assert_eq!((shots[1].start, shots[1].end), (1.0, 2.0));
    }

    #[test]
    fn a_host_is_not_asked_when_nobody_listens() {
        let (options, asked) = host();
        let quiet = Preview::new(CARD, None, &options).unwrap();
        assert!(!quiet.info().follows_song);
        // The parts of the song are known without any sound.
        let timed =
            format!("{CARD}timeline duration=2s\n  drop..2s moving at 0,0 -> 30,0 ease=linear\n");
        let timed = Preview::new(&timed, None, &options).unwrap();
        assert_eq!(
            timed.layers(1.5).unwrap()[0].bbox,
            Some([15.0, 0.0, 8.0, 8.0])
        );

        // A soundtrack of its own always wins.
        let wav = std::env::temp_dir().join(format!("strok-own-sound-{}.wav", std::process::id()));
        let _cleanup = TempFileGuard(wav.clone());
        lovelace::write_wav(&wav, &vec![0.0; 16_000], 8_000, 1).unwrap();
        let own = format!(
            "{}timeline duration=2s audio=\"{}\"\n",
            meter("audio_rms"),
            wav.display()
        );
        let own = Preview::new(&own, None, &options).unwrap();
        assert_eq!(own.layers(0.5).unwrap()[0].bbox.unwrap()[2], 8.0);
        assert!(own.info().has_audio && !own.info().follows_song);
        assert!(own.info().clock.sections.is_empty());
        assert_eq!(asked.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_stem_that_does_not_exist_is_told_about() {
        let (options, _) = host();
        let note = |source: &str| Preview::new(source, None, &options).unwrap().info().note;
        assert_eq!(note(&meter("stem_kick")), None);
        assert_eq!(
            note(&meter("stem_kik")).unwrap(),
            "$stem_kik is always 0, because the song has no stem with that name \
             (did you mean $stem_kick?). It has $stem_kick, $stem_pad."
        );
        let own = format!("let stem_size 4\n{}", meter("stem_size"));
        assert_eq!(note(&own), None);
    }

    #[test]
    fn low_quality_only_changes_worlds() {
        let flat = Preview::new(CARD, None, &AnimateOptions::default()).unwrap();
        let frame = |preview: &Preview, quality| preview.frame_with_draft(0.0, 64, quality, None);
        assert_eq!(frame(&flat, 0.01).unwrap(), frame(&flat, 1.0).unwrap());
        if !strok_render::world::available() {
            eprintln!("skipped: worlds need a graphics card with ray tracing");
            return;
        }
        let world = "documentsize 64x32\nworld room\n  place ball solid=sphere size=1\n";
        let world = Preview::new(world, None, &AnimateOptions::default()).unwrap();
        assert_ne!(frame(&world, 0.01).unwrap(), frame(&world, 1.0).unwrap());
    }

    #[test]
    fn preview_owns_its_plan_and_renders_the_same_frames_as_export() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Preview>();

        let default_preview = Preview::new(CARD, None, &AnimateOptions::default()).unwrap();
        assert_eq!(default_preview.info().duration, STATIC_PREVIEW_DURATION);

        let options = AnimateOptions {
            fps: Some(2.0),
            fallback_duration: Some(2.0),
            host_clock: Some((BeatMap::new(48_000.0, 60.0, &[(1.0, 120.0)]), 3.0)),
            ..Default::default()
        };
        let preview = Preview::new(CARD, None, &options).unwrap();
        let info = preview.info();
        assert_eq!(
            (info.width, info.height, info.duration, info.fps),
            (64.0, 32.0, 2.0, 2.0)
        );
        let moved = CARD.replace("30,4", "18,8");
        let draft = preview
            .frame_with_draft(1.5, 64, 1.0, Some(&moved))
            .unwrap();
        assert_eq!(
            draft,
            Preview::new(&moved, None, &options)
                .unwrap()
                .frame(1.5, 64)
                .unwrap()
        );
        assert_ne!(draft, preview.frame(1.5, 64).unwrap());
        let layers = preview.layers(1.5).unwrap();
        assert_eq!(layers.len(), 2);
        assert_eq!(layers[0].name, "moving");
        assert_eq!(layers[0].bbox, Some([10.0, 3.0, 8.0, 8.0]));
        assert_eq!(layers[1].name, "fixed");
        assert_eq!(layers[1].bbox, Some([32.0, 7.0, 6.0, 9.0]));
        let preview_png = preview.frame(1.5, 64).unwrap();
        assert_ne!(preview_png, preview.frame(0.0, 64).unwrap());
        let smaller_png = preview.frame(0.0, 32).unwrap();
        assert_eq!(&smaller_png[16..24], &[0, 0, 0, 32, 0, 0, 0, 16]);

        let export_dir =
            std::env::temp_dir().join(format!("strok-preview-export-{}", std::process::id()));
        render_frames_dir(CARD, None, &options, &export_dir).unwrap();
        let rendered = std::fs::read_dir(&export_dir)
            .unwrap()
            .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
            .any(|png| png == preview_png);
        std::fs::remove_dir_all(&export_dir).unwrap();
        assert!(rendered);
    }

    #[test]
    fn a_picture_without_any_placed_shape_says_why_it_is_empty() {
        let note = |source: &str| {
            Preview::new(source, None, &AnimateOptions::default())
                .unwrap()
                .info()
                .note
        };
        let shape = "documentsize 40x30\nshape sun template=ellipse\n  fill #ffcc00\n";
        let told = note(shape).unwrap();
        assert!(
            told.contains("place sun1 shape=sun at=0,0 size=40x30"),
            "{told}"
        );

        // Following the advice gives a picture, and the note goes away.
        let placed = format!("{shape}place sun1 shape=sun at=0,0 size=40x30\n");
        assert_eq!(note(&placed), None);
        assert_eq!(note("documentsize 40x30\n"), None);
    }

    #[test]
    fn authored_tempo_and_duration_take_precedence_over_the_host() {
        let source = format!("{CARD}timeline duration=4s bpm=180 fps=12\n");
        let preview = Preview::new(
            &source,
            None,
            &AnimateOptions {
                fallback_duration: Some(2.0),
                host_clock: Some((BeatMap::new(48_000.0, 60.0, &[]), 3.0)),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(preview.info().duration, 4.0);
        assert_eq!(preview.info().fps, 12.0);
        assert_eq!(
            preview.layers(1.0).unwrap()[0].bbox,
            Some([15.0, 2.0, 8.0, 8.0])
        );
    }

    #[test]
    fn sequence_preview_uses_host_meter_and_tempo_changes_for_shots() {
        let root = std::env::temp_dir();
        let shot_name = format!("strok-preview-shot-{}.strok", std::process::id());
        let shot_path = root.join(&shot_name);
        let _cleanup = TempFileGuard(shot_path.clone());
        std::fs::write(&shot_path, CARD).unwrap();
        let source = format!(
            "documentsize 64x32\nsequence fps=10\n  shot \"{shot_name}\" duration=1bar\n  shot \"{shot_name}\" duration=1bar\n"
        );
        let preview = Preview::new(
            &source,
            Some(&root.join("sequence.strok")),
            &AnimateOptions {
                host_clock: Some((BeatMap::new(48_000.0, 60.0, &[(3.0, 120.0)]), 3.0)),
                ..Default::default()
            },
        )
        .unwrap();
        let info = preview.info();
        assert_eq!(info.duration, 4.5);
        assert_eq!(info.shots.len(), 2);
        assert_eq!(info.shots[0].path, shot_name);
        assert_eq!((info.shots[0].start, info.shots[0].end), (0.0, 3.0));
        assert_eq!((info.shots[1].start, info.shots[1].end), (3.0, 4.5));
        assert!(!preview.frame(3.5, 64).unwrap().is_empty());
        assert!(preview.layers(3.5).unwrap().is_empty());
    }

    #[test]
    fn beats_and_sections_in_a_shot_are_counted_from_its_start() {
        let options = AnimateOptions {
            host_clock: Some((BeatMap::new(48_000.0, 60.0, &[(3.0, 120.0)]), 3.0)),
            ..Default::default()
        };
        let nothing = crate::soundtrack::Document {
            source: "",
            file: None,
        };
        let mut track = Soundtrack::load(nothing, None, 10.0, None, &options).unwrap();
        let clock = std::sync::Arc::make_mut(&mut track.timeline_clock);
        clock.sections = vec![("verse".into(), 1.0), ("chorus".into(), 3.0)];
        let time = track.shot_context(2.0, 0.5, 4.0, 10.0);
        let clock = time.timeline_clock.unwrap();
        // One beat at the first tempo, and the others twice as fast.
        assert_eq!(clock.seconds(TimeValue::Beats(1.0)), 1.0);
        assert_eq!(clock.seconds(TimeValue::Beats(3.0)), 2.0);
        let sections = vec![("verse".into(), -1.0), ("chorus".into(), 1.0)];
        assert_eq!(clock.sections, sections);
        assert_eq!(time.t, 0.5);
        assert_eq!(time.audio.unwrap().beat, 2.5);
    }

    #[test]
    fn timeline_spans_use_the_host_tempo_map_and_meter() {
        let source =
            format!("{CARD}timeline duration=2bars fps=4\n  1bar..2bars moving at 0,0 -> 30,0\n");
        let options = AnimateOptions {
            host_clock: Some((BeatMap::new(48_000.0, 60.0, &[(3.0, 120.0)]), 3.0)),
            ..Default::default()
        };
        let preview = Preview::new(&source, None, &options).unwrap();
        let info = preview.info();
        assert_eq!(info.duration, 4.5);
        assert_eq!(info.clock.bpm, 60.0);
        assert_eq!(info.clock.beats_per_bar, 3.0);
        assert_eq!(info.clock.changes, vec![(3.0, 120.0)]);
        assert_eq!(
            preview.layers(3.75).unwrap()[0].bbox,
            Some([15.0, 0.0, 8.0, 8.0])
        );
        assert_eq!(
            preview.layers(4.25).unwrap()[0].bbox,
            Some([25.0, 0.0, 8.0, 8.0])
        );

        let seconds_source = source.replace("1bar..2bars", "3s..4.5s");
        let seconds_preview = Preview::new(&seconds_source, None, &options).unwrap();
        assert_eq!(
            preview.frame(3.75, 64).unwrap(),
            seconds_preview.frame(3.75, 64).unwrap()
        );

        // Under the default clock the end precedes the start. With the host's
        // clock the span is valid, so preparation must use that clock too.
        let source =
            format!("{CARD}timeline duration=2bars\n  4.25s..2bars moving at 0,0 -> 30,0\n");
        let preview = Preview::new(&source, None, &options).unwrap();
        assert_eq!(
            preview.layers(4.375).unwrap()[0].bbox,
            Some([15.0, 0.0, 8.0, 8.0])
        );
    }

    #[test]
    fn timeline_span_clock_uses_authored_score_unless_bpm_is_explicit() {
        let root = std::env::temp_dir();
        let score_name = format!("strok-preview-clock-{}.lace", std::process::id());
        let score_path = root.join(&score_name);
        let _cleanup = TempFileGuard(score_path.clone());
        std::fs::write(
            &score_path,
            r#"
ctx tempo = 120
ctx time = 6/8
tempo 60 at bar(1)
synth bell = sine(@pitch)
pattern notes = { C4:4 >> E4:4 >> G4:4 }
track lead { bell plays notes }
section first { lead:1bars }
section second { lead:1bars }
song music { ctx tempo = 120  ctx time = 6/8  structure { first >> second } }
play(music)
"#,
        )
        .unwrap();

        let source = |bpm| {
            format!(
            "{CARD}timeline duration=2bars {bpm} audio=\"{score_name}\"\n  1bar..2bars moving at 0,0 -> 30,0\n"
        )
        };
        let path = root.join("timeline.strok");
        let options = AnimateOptions {
            host_clock: Some((BeatMap::new(48_000.0, 240.0, &[]), 5.0)),
            ..Default::default()
        };
        let score = Preview::new(&source(""), Some(&path), &options).unwrap();
        let info = score.info();
        assert_eq!(info.duration, 4.5);
        assert_eq!(info.clock.bpm, 120.0);
        assert_eq!(info.clock.beats_per_bar, 3.0);
        assert_eq!(info.clock.changes, vec![(3.0, 60.0)]);
        assert_eq!(
            score.layers(2.25).unwrap()[0].bbox,
            Some([7.5, 0.0, 8.0, 8.0])
        );

        // The parts of the song are moments that a timeline can use.
        let sections = vec![("first".to_string(), 0.0), ("second".to_string(), 1.5)];
        assert_eq!(info.clock.sections, sections);
        let named = source("").replace("1bar..2bars", "second..second+1bar");
        let named = Preview::new(&named, Some(&path), &options).unwrap();
        assert_eq!(
            named.layers(2.25).unwrap()[0].bbox,
            score.layers(2.25).unwrap()[0].bbox
        );

        let explicit = Preview::new(&source("bpm=120"), Some(&path), &options).unwrap();
        let info = explicit.info();
        assert_eq!(info.duration, 4.0);
        assert_eq!(info.clock.bpm, 120.0);
        assert_eq!(info.clock.beats_per_bar, 4.0);
        assert!(info.clock.changes.is_empty());
        assert_eq!(
            explicit.layers(3.0).unwrap()[0].bbox,
            Some([15.0, 0.0, 8.0, 8.0])
        );
    }

    #[test]
    fn fallback_mix_only_affects_muxing_and_preserves_the_video_length() {
        let root = std::env::temp_dir();
        let stem = format!("strok-preview-mix-{}", std::process::id());
        let wav = root.join(format!("{stem}.wav"));
        let mp4 = root.join(format!("{stem}.mp4"));
        let _cleanup = (TempFileGuard(wav.clone()), TempFileGuard(mp4.clone()));
        lovelace::write_wav(&wav, &vec![0.1; 12_000], 48_000, 1).unwrap();

        let options = AnimateOptions {
            fps: Some(4.0),
            fallback_duration: Some(2.0),
            host_clock: Some((BeatMap::new(48_000.0, 60.0, &[]), 3.0)),
            fallback_audio: Some(wav.clone()),
            ..Default::default()
        };
        let preview = Preview::new(CARD, None, &options).unwrap();
        assert_eq!(preview.info().duration, 2.0);
        assert!(!preview.info().has_audio);
        assert_eq!(
            preview.layers(1.0).unwrap()[0].bbox,
            Some([5.0, 2.0, 8.0, 8.0])
        );

        let authored = AnimateOptions {
            audio: Some(wav),
            ..options.clone()
        };
        assert!(
            Preview::new(CARD, None, &authored)
                .unwrap()
                .info()
                .has_audio
        );

        if ["ffmpeg", "ffprobe"]
            .iter()
            .any(|program| Command::new(program).arg("-version").output().is_err())
        {
            return;
        }
        render_video(CARD, None, &options, &mp4).unwrap();

        let probe = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_type,duration",
                "-of",
                "csv=p=0",
            ])
            .arg(mp4)
            .output()
            .unwrap();
        assert!(probe.status.success());
        let streams = String::from_utf8(probe.stdout).unwrap();
        assert!(
            streams.lines().any(|line| line == "video,2.000000"),
            "{streams}"
        );
        assert!(
            streams.lines().any(|line| line.starts_with("audio,")),
            "{streams}"
        );
    }
}
