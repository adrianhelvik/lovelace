//! Drive the complete creative loop across the same wire as an MCP client.

use super::{open_app, Server};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};

fn review(server: &mut Server, tool: &str, args: Value) -> (Value, Vec<Value>) {
    let reply = server.request("tools/call", json!({"name": tool, "arguments": args}));
    let result = &reply["result"];
    assert_eq!(result["isError"], false, "{}", result["content"][0]["text"]);
    let blocks = result["content"].as_array().unwrap();
    let meta = serde_json::from_str(blocks[0]["text"].as_str().unwrap()).unwrap();
    (meta, blocks[1..].to_vec())
}

fn bytes(block: &Value, kind: &str, mime: &str) -> Vec<u8> {
    assert_eq!(block["type"], kind);
    assert_eq!(block["mimeType"], mime);
    STANDARD.decode(block["data"].as_str().unwrap()).unwrap()
}

#[test]
fn guide_to_draft_to_project_with_synchronized_images_and_audio() {
    let dir = tempfile::tempdir().unwrap();
    let score = dir.path().join("score.lace");
    let project = dir.path().join("ad.lvld");
    let mut server = Server::start();
    let guide = server.ok_json("composition_guide", json!({}));
    server.ok(
        "write_song_text",
        json!({"text": guide["music"], "save_to": score}),
    );
    let (audio, wav) = review(
        &mut server,
        "preview_song",
        json!({
            "song": score, "start_s": 0.6, "duration_s": 0.25
        }),
    );
    let sound = bytes(&wav[0], "audio", "audio/wav");
    assert_eq!(&sound[..4], b"RIFF");
    assert_eq!(&sound[8..12], b"WAVE");
    assert!(sound[44..].iter().any(|&b| b > 1 && b < 254));

    let args = json!({"song": score, "source": guide["picture"], "at": ["1beat","1bar",0],
                      "layers": true, "width": 160, "audio_duration_s": 0.25});
    let (draft, media) = review(&mut server, "preview_video", args);
    assert_eq!(draft["times_s"], json!([0.6, 2.4, 0.0]));
    assert_eq!(draft["soundtrack"], "song");
    assert_eq!(draft["audio"], audio);
    assert_eq!(draft["timeline"]["duration"], 4.8);
    assert!(draft["layers"]
        .as_array()
        .unwrap()
        .iter()
        .any(|l| l["name"] == "sun"));
    assert_eq!(media.len(), 4);
    let png = bytes(&media[0], "image", "image/png");
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&png[16..24], &[0, 0, 0, 160, 0, 0, 0, 90]);
    assert_ne!(media[0]["data"], media[1]["data"]);
    assert_eq!(bytes(&media[3], "audio", "audio/wav"), sound);
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);

    let source = guide["picture"]
        .as_str()
        .unwrap()
        .replace("#ffb16b", "#44c8d0");
    server.ok(
        "write_video",
        json!({"song": score, "source": source, "save_to": project}),
    );
    drop(server);
    let mut reopened = Server::start();
    let document = reopened.ok_json("read_video", json!({"song": project}));
    assert_eq!(document["source"], source);
    let (meta, updated) = review(
        &mut reopened,
        "preview_video",
        json!({
            "song": project, "at": ["600ms"], "width": 160, "audio_duration_s": 0.25
        }),
    );
    assert_eq!(meta["audio"], audio);
    assert_ne!(updated[0]["data"], media[0]["data"]);
    assert_eq!(updated[1], media[3]);
}

#[test]
fn the_landscape_of_the_guide_is_drawn_and_saved_with_a_song() {
    if !strok_render::shader::available() {
        eprintln!("SKIPPED: this machine has no graphics device");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::start();
    let guide = server.ok_json("composition_guide", json!({}));
    let score = dir.path().join("score.lace");
    server.ok("write_song_text", json!({"text": guide["music"], "save_to": score}));
    let project = dir.path().join("dawn.lvld");
    server.ok("write_video", json!({"song": score, "source": guide["landscape"], "save_to": project}));

    let (_, media) = review(
        &mut server,
        "preview_video",
        json!({"song": project, "at": ["0s", "11s"], "width": 160, "audio_duration_s": 0.1}),
    );
    // The sun comes up, so the sky over the water gets brighter.
    let light = |block: &Value| {
        let png = bytes(block, "image", "image/png");
        let picture = strok_render::decode_png(&png).unwrap();
        let sky = picture.enumerate_pixels().filter(|(_, y, _)| *y < 40);
        sky.map(|(_, _, p)| u64::from(p.0[0]) + u64::from(p.0[1])).sum::<u64>()
    };
    let (night, day) = (light(&media[0]), light(&media[1]));
    assert!(night > 0, "the first frame is black");
    assert!(day > night, "the sky goes from {night} to {day}");
}

#[test]
fn a_standalone_sequence_uses_its_own_clock_and_tracks_score_edits() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::start();
    let guide = server.ok_json("composition_guide", json!({}));
    let score = dir.path().join("score.lace");
    let film = dir.path().join("main.strok");
    let source = "documentsize 160x90\nsequence audio=\"score.lace\" fps=24\n  shot \"one.strok\" duration=1bar\n  shot \"two.strok\" duration=1bar\n";
    for (name, color) in [("one", "#ff0000"), ("two", "#00ff00")] {
        std::fs::write(dir.path().join(format!("{name}.strok")), format!(
            "documentsize 160x90\nshape card template=rectangle\n  fill {color}\nplace bg shape=card at=0,0 size=160x90\n"
        )).unwrap();
    }
    std::fs::write(&score, guide["music"].as_str().unwrap()).unwrap();
    server.ok("write_video", json!({"source": source, "save_to": film}));
    let (info, blocks) = review(
        &mut server,
        "preview_video",
        json!({"file": film, "at": []}),
    );
    assert!(blocks.is_empty());
    assert_eq!(info["timeline"]["shots"][1]["start"], 2.4);
    let args = json!({"file": film, "at": [0,"1bar"], "width": 80, "audio_duration_s": 0.1});
    let (meta, blocks) = review(&mut server, "preview_video", args.clone());
    assert_eq!(meta["soundtrack"], "document");
    assert_ne!(blocks[0], blocks[1]);
    assert_eq!(blocks[2]["type"], "audio");
    let revision = guide["music"].as_str().unwrap().replace("100", "120");
    std::fs::write(&score, revision).unwrap();
    let (edited, _) = review(&mut server, "preview_video", args);
    assert_eq!(edited["times_s"], json!([0.0, 2.0]));
}

#[test]
fn a_room_is_measured_with_the_real_corners_of_its_models() {
    if !strok_render::world::available() {
        eprintln!("SKIPPED: worlds need a graphics card with ray tracing");
        return;
    }
    let models = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../strok/strok-core/tests/models/room.strok");
    let source = "documentsize 200x100
solid crate template=model src=\"crate.glb\" clip=Rise
world room
  place box solid=crate at=0,0,0
  place spare solid=box at=3,0,0 size=1 visible=false
  camera front from=0,1,9 look=0,1,0
timeline duration=2s
";
    let mut server = Server::start();
    let args = json!({"source": source, "path": models, "at": [1, 0], "width": 64, "layers": true});
    let (meta, _) = review(&mut server, "preview_video", args.clone());
    assert_eq!(meta["layers"], json!([{"name": "room", "kind": "world", "bbox": [0.0, 0.0, 200.0, 100.0]}]));
    let [model, spare] = meta["things"].as_array().unwrap().as_slice() else {
        panic!("{}", meta["things"]);
    };
    assert_eq!((&model["name"], &model["kind"]), (&json!("room.box"), &json!("model")));
    // The clip has lifted it by a half after one second.
    assert_eq!(model["world"]["at"], json!([0.0, 0.0, 0.0]));
    assert_eq!(model["world"]["size"], json!([2.0, 1.0, 0.5]));
    assert_eq!(model["world"]["min"], json!([-1.0, 0.5, -0.25]));
    assert_eq!(model["world"]["max"], json!([1.0, 1.5, 0.25]));
    assert_eq!(model["world"]["extremes"]["max_y"], json!([0.0, 1.5, 0.0]));
    assert_eq!(model["bbox"].as_array().unwrap().len(), 4);
    assert_eq!((&spare["visible"], &spare["bbox"]), (&json!(false), &Value::Null));
    assert_eq!(meta["cameras"], json!([{"world": "room", "eye": [0.0, 1.0, 9.0], "look": [0.0, 1.0, 0.0]}]));

    // Nothing is added to a reply that did not ask, or has no world.
    let mut quiet = args;
    quiet["layers"] = json!(false);
    let (meta, _) = review(&mut server, "preview_video", quiet);
    assert!(meta.get("things").is_none() && meta.get("cameras").is_none());
    let flat = json!({"source": "documentsize 20x10", "layers": true, "width": 20});
    let (meta, _) = review(&mut server, "preview_video", flat);
    assert!(meta.get("things").is_none() && meta.get("cameras").is_none());
}

#[test]
fn preview_rejects_mistakes_without_losing_the_connection() {
    let mut server = Server::start();
    let mut args = json!({"source": "documentsize 320x180"});
    for (name, value) in [
        ("width", json!(0)),
        ("at", json!(["-1s"])),
        ("at", json!([2])),
        ("at", json!(vec![0; 9])),
        ("audio_duration_s", json!(11)),
        ("audio_duration_s", json!(1)),
    ] {
        args[name] = value;
        assert!(!server.error("preview_video", args.clone()).is_empty());
        args.as_object_mut().unwrap().remove(name);
    }
    server.error(
        "preview_video",
        json!({"source": "documentsize 1x10000", "width": 1280}),
    );
    server.error("preview_video", json!({"source": "documentsize 0x0"}));
    assert_eq!(server.request("ping", json!({}))["result"], json!({}));
}

#[test]
fn open_previews_use_one_revision_and_do_not_change_the_window() {
    let (window, profile) = open_app("preview", 1);
    let mut server = Server::start_with_profile(&profile);
    *window.video_source.lock().unwrap() = Some("documentsize 100x50".to_string());
    let args = json!({"song": "open", "width": 64});
    let error = server.error("preview_video", args.clone());
    assert!(error.contains("changed"), "{error}");
    let (_, media) = review(&mut server, "preview_video", args);
    assert!(media[0]["text"].as_str().unwrap().contains("Night"));
    assert_eq!(media[1]["type"], "image");
    assert!(window.applies.lock().unwrap().is_empty());
}

#[test]
fn motion_previews_reject_unbounded_requests_and_caller_chosen_destinations() {
    let mut server = Server::start();
    for mut args in [
        json!({"range": "0s..11s"}),
        json!({"range": "0s..6s"}),
        json!({"range": "12s..13s"}),
        json!({"range": "4beats..3beats"}),
        json!({"width": 1281}),
        json!({"save_to": "film.mp4"}),
        json!({"overwrite": true}),
    ] {
        args["source"] = json!("documentsize 160x90\ntimeline duration=12s fps=120\n");
        server.error("preview_motion", args);
    }
    assert_eq!(server.request("ping", json!({}))["result"], json!({}));
}

#[test]
#[ignore = "requires ffmpeg and ffprobe"]
fn motion_previews_keep_linked_footage_on_the_project_clock_and_survive_disconnect() {
    let mut server = Server::start();
    let dir = tempfile::tempdir().unwrap();
    let guide = server.ok_json("composition_guide", json!({}));
    let score = dir.path().join("score.lace");
    let project = dir.path().join("ad.lvld");
    std::fs::write(&score, guide["music"].as_str().unwrap()).unwrap();

    // Red slides in from the left. An export that restarts the recording at
    // zero for the requested beat would start with a black frame.
    let source = "documentsize 960x540\ntimeline duration=5s fps=10\n\
                  shape card template=rectangle\n  fill #ff0000\n\
                  place wipe shape=card at=-960+960*smoothstep(0,0.5,$t),0 size=960x540\n";
    let draft = server.ok_json("preview_motion", json!({"source":source}));
    let recording = tempfile::TempPath::from_path(draft["saved"].as_str().unwrap());
    assert_eq!(draft["width"], 640);
    assert_eq!(draft["frames"], 40);
    assert_eq!(draft["soundtrack"], "silent");
    std::fs::copy(&recording, dir.path().join("capture.mp4")).unwrap();

    let source = "documentsize 160x90\ntimeline duration=2bars fps=10\n\
                  shape recording template=video\n  src \"capture.mp4\"\n\
                  place stage shape=recording at=0,0 size=160x90\n";
    server.ok(
        "write_video",
        json!({"song":score, "source":source, "save_to":project}),
    );
    let clip = server.ok_json(
        "preview_motion",
        json!({"song":project, "range":"1beat..2beats"}),
    );
    let movie = tempfile::TempPath::from_path(clip["saved"].as_str().unwrap());
    drop(server);
    assert_ne!(clip["saved"], draft["saved"]);
    assert_eq!(clip["width"], 160);
    assert_eq!(clip["start_s"], 0.6);
    assert_eq!(clip["frames"], 6);
    assert_eq!(clip["soundtrack"], "song");
    check_streams(&movie, 0.6);
    let frame = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&movie)
        .args([
            "-frames:v",
            "1",
            "-vf",
            "scale=1:1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-",
        ])
        .output()
        .unwrap();
    assert!(
        frame.status.success(),
        "{}",
        String::from_utf8_lossy(&frame.stderr)
    );
    assert!(
        matches!(frame.stdout.as_slice(), [220..=255, 0..=30, 0..=30]),
        "{:?}",
        frame.stdout
    );
}

#[test]
#[ignore = "requires ffmpeg and ffprobe"]
fn an_export_keeps_the_selected_frames_and_mix_and_protects_the_destination() {
    let mut server = Server::start();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("cut.mp4");
    let args = json!({
        "save_to": out, "song": "demo", "width": 160, "range": "0.25s..0.75s",
        "source": "documentsize 320x180\ntimeline duration=1s fps=8\n"
    });
    let result = server.ok_json("render_video", args.clone());
    assert_eq!(result["frames"], 4);
    assert_eq!(result["soundtrack"], "song");
    let before = std::fs::read(&out).unwrap();
    assert!(server.error("render_video", args).contains("overwrite"));
    assert_eq!(std::fs::read(&out).unwrap(), before);
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    check_streams(&out, 0.5);
}

fn check_streams(out: &std::path::Path, expected: f64) {
    let probe = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,duration",
            "-of",
            "json",
        ])
        .arg(out)
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&probe.stdout).unwrap();
    for kind in ["video", "audio"] {
        let stream = report["streams"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["codec_type"] == kind)
            .unwrap();
        let duration = stream["duration"].as_str().unwrap().parse::<f64>().unwrap();
        assert!((duration - expected).abs() < 0.04, "{report}");
    }
}

#[test]
fn a_linked_logo_resolves_beside_its_draft_and_survives_project_handoff() {
    let dir = tempfile::tempdir().unwrap();
    let assets = dir.path().join("art");
    std::fs::create_dir(&assets).unwrap();
    let anchor = assets.join("spot.strok");
    let project = dir.path().join("spot.lvld");
    let mut server = Server::start();
    let guide = server.ok_json("composition_guide", json!({}));
    let source = format!(
        "documentsize 960x540\n{}\n",
        guide["logo"].as_str().unwrap()
    );
    let mut frames = Vec::new();
    for fill in ["#8deeaa", "#ff8550"] {
        // Simulate a designer updating the original asset between reviews.
        let logo = format!(
            "documentsize 32x16\nshape dot template=ellipse\n  fill {fill}\nplace mark shape=dot at=0,0 size=32x16\n"
        );
        let (_, png) = review(
            &mut server,
            "preview_video",
            json!({"source": logo, "width": 32}),
        );
        std::fs::write(
            assets.join("logo.png"),
            bytes(&png[0], "image", "image/png"),
        )
        .unwrap();
        let (_, draft) = review(
            &mut server,
            "preview_video",
            json!({
                "source": source, "path": anchor, "width": 160
            }),
        );
        frames.push(draft);
    }
    assert_ne!(frames[0], frames[1]);
    server.ok(
        "write_video",
        json!({
            "song": "demo", "source": source, "path": anchor, "save_to": project
        }),
    );
    assert!(!anchor.exists());
    assert_eq!(
        server.ok_json("song_summary", json!({"song": project}))["has_video"],
        true
    );
    let (_, saved) = review(
        &mut server,
        "preview_video",
        json!({"song": project, "width": 160}),
    );
    assert_eq!(saved, frames[1]);
}

/// One bar of sound and one bar of silence, two seconds each.
const LOUD_THEN_SILENT: &str = r#"
ctx tempo = 120
ctx time = 4/4
synth tone = sine(@pitch) -> adsr(0.01, 0.1, 0.8, 0.05)
pattern hum = { A3:1 >> r:1 }
pattern rest = { r:1 >> C5:1 }
track lead { tone plays hum }
track echo { tone plays rest |> volume(0.2) }
section calm { lead:1bars echo:1bars }
section drop { lead:1bars echo:1bars }
song tide { calm >> drop }
play(tide)
"#;

/// A bar that is as wide as something is loud.
fn meter(name: &str, header: &str) -> String {
    format!(
        "documentsize 100x20
shape card template=rectangle
  fill #ff0000
place bar shape=card at=0,0 size=(10+80*${name})x20
timeline duration=2bars fps=20 {header}
"
    )
}

/// How wide the meter is in every picture.
fn widths(media: &[Value]) -> Vec<usize> {
    let red = |block: &Value| {
        let png = bytes(block, "image", "image/png");
        let picture = strok_render::decode_png(&png).unwrap();
        (0..picture.width()).filter(|x| picture.get_pixel(*x, 10).0[0] > 127).count()
    };
    media.iter().map(red).collect()
}

#[test]
fn a_picture_hears_the_song_it_is_shown_with() {
    let dir = tempfile::tempdir().unwrap();
    let score = dir.path().join("tide.lace");
    std::fs::write(&score, LOUD_THEN_SILENT.replace("C5:1", "r:1")).unwrap();
    let mut server = Server::start();
    let args = json!({"song": score, "source": meter("audio_rms", ""), "at": [1, 3.5], "width": 100});
    let (meta, media) = review(&mut server, "preview_video", args);
    assert_eq!(meta["soundtrack"], "song");
    assert_eq!(meta["timeline"]["has_audio"], false);
    let [loud, silent] = widths(&media)[..] else { panic!("two pictures") };
    assert!(loud > 70 && silent < 15, "{loud} and {silent}");
}

#[test]
fn a_song_moves_a_picture_just_as_a_soundtrack_does() {
    let dir = tempfile::tempdir().unwrap();
    let score = dir.path().join("tide.lace");
    std::fs::write(&score, LOUD_THEN_SILENT).unwrap();
    let anchor = dir.path().join("meter.strok");
    let mut server = Server::start();
    let mut see = |name: &str, header: &str, song: bool| {
        let mut args = json!({"source": meter(name, header), "path": anchor, "at": [0.02, 0.5, 1.5, 2.2, 3, 3.9], "width": 100});
        if song {
            args["song"] = json!(score);
        }
        let (meta, media) = review(&mut server, "preview_video", args);
        (meta, widths(&media))
    };
    let own = "audio=\"tide.lace\"";
    for name in ["audio_rms", "audio_peak", "audio_bass", "audio_mid", "stem_lead", "stem_echo"] {
        let (_, paired) = see(name, "", true);
        let (_, linked) = see(name, own, false);
        let near = paired.iter().zip(&linked).all(|(a, b)| a.abs_diff(*b) <= 2);
        assert!(near, "{name}: {paired:?} with the song and {linked:?} with audio=");
        assert!(paired.iter().max() > Some(&70), "{name} hardly moves: {paired:?}");
    }

    // A soundtrack of its own wins over the song.
    let silent = LOUD_THEN_SILENT.replace("A3:1", "r:1").replace("C5:1", "r:1");
    std::fs::write(dir.path().join("silent.lace"), silent).unwrap();
    let (meta, both) = see("audio_rms", "audio=\"silent.lace\"", true);
    assert_eq!(meta["soundtrack"], "document");
    assert_eq!(both, [10; 6]);

    let (meta, still) = see("stem_leed", "", true);
    let note = meta["timeline"]["note"].as_str().unwrap();
    assert!(note.contains("did you mean $stem_lead?") && note.contains("$stem_echo, $stem_lead"), "{note}");
    assert_eq!(still, [10; 6]);
}

#[test]
fn the_parts_of_a_song_are_moments_in_its_picture_also_when_it_is_saved() {
    let dir = tempfile::tempdir().unwrap();
    let score = dir.path().join("tide.lace");
    let project = dir.path().join("tide.lvld");
    std::fs::write(&score, LOUD_THEN_SILENT).unwrap();
    let source = "documentsize 100x20
shape card template=rectangle
  fill #ff0000
place bar shape=card at=0,0 size=10x20
timeline duration=4bars
  drop..drop+1beat bar size 10x20 -> 90x20 ease=linear
";
    let mut server = Server::start();
    server.ok("write_video", json!({"song": score, "source": source, "save_to": project}));
    let args = json!({"song": project, "at": [3.9, 5], "width": 100});
    let (meta, media) = review(&mut server, "preview_video", args);
    let parts = &meta["timeline"]["clock"]["sections"];
    assert_eq!(*parts, json!([["calm", 0.0], ["drop", 4.0]]));
    assert_eq!(widths(&media), [10, 90]);
    let own = source.replace("4bars", "4bars audio=\"tide.lace\"");
    let args = json!({"source": own, "path": dir.path().join("own.strok"), "at": []});
    let (meta, _) = review(&mut server, "preview_video", args);
    assert_eq!(meta["timeline"]["clock"]["sections"], *parts);
    let error = server.error("write_video", json!({"song": score, "source": source.replace("drop", "outro"), "save_to": project, "overwrite": true}));
    assert!(error.contains("There is calm, drop"), "{error}");
}

#[test]
#[ignore = "requires ffmpeg and ffprobe"]
fn an_exported_movie_moves_with_the_song_like_its_preview() {
    let dir = tempfile::tempdir().unwrap();
    let score = dir.path().join("tide.lace");
    std::fs::write(&score, LOUD_THEN_SILENT).unwrap();
    let out = dir.path().join("tide.mp4");
    let mut server = Server::start();
    let source = meter("stem_lead", "").replace("100x20", "200x40").replace("x20\n", "x40\n").replace("(10+80*", "(20+160*");
    let (_, media) = review(&mut server, "preview_video", json!({"song": score, "source": source, "at": [1, 3], "width": 200}));
    let result = server.ok_json("render_video", json!({"song": score, "source": source, "save_to": out}));
    assert_eq!((&result["soundtrack"], &result["frames"]), (&json!("song"), &json!(80)));
    check_streams(&out, 4.0);
    for (at, seen) in ["1", "3"].iter().zip(widths(&media)) {
        let png = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-ss", at, "-i"])
            .arg(&out)
            .args(["-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "-"])
            .output()
            .unwrap();
        let frame = strok_render::decode_png(&png.stdout).unwrap();
        let exported = (0..frame.width()).filter(|x| frame.get_pixel(*x, 10).0[0] > 127).count();
        assert!(exported.abs_diff(seen) <= 2, "at {at}s: {exported} and {seen}");
    }
}

/// The names after a dollar sign, as in `$beat`.
fn dollar_names(text: &str) -> impl Iterator<Item = &str> {
    text.split('$').skip(1).map(|rest| {
        let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_');
        &rest[..end.unwrap_or(rest.len())]
    })
}

#[test]
fn every_example_in_the_guide_works() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::start();
    let guide = server.ok_json("composition_guide", json!({}));
    let guide = guide.as_object().unwrap();
    let models = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../strok/strok-core/tests/models");
    std::fs::copy(models.join("crate.glb"), dir.path().join("chair.glb")).unwrap();
    let (_, logo) = review(&mut server, "preview_video", json!({"source": "documentsize 20x10", "width": 20}));
    std::fs::write(dir.path().join("logo.png"), bytes(&logo[0], "image", "image/png")).unwrap();

    let scores = ["music", "sounds", "voice", "voice_phrase"];
    let pictures = ["picture", "logo", "effects", "landscape", "room", "model"];
    for name in scores {
        let score = dir.path().join(format!("{name}.lace"));
        server.ok("write_song_text", json!({"text": guide[name], "save_to": score}));
    }
    let page = guide["picture"].as_str().unwrap();
    for name in pictures {
        let mut source = guide[name].as_str().unwrap().to_owned();
        if name == "logo" {
            source = format!("{page}\n{source}");
        }
        let world = source.contains("\nworld ");
        let at = match world && !strok_render::world::available() {
            true => json!([]),
            false => json!([0]),
        };
        let args = json!({"song": dir.path().join("sounds.lace"), "source": source, "width": 64,
                          "path": dir.path().join("main.strok"), "at": at, "layers": true});
        let (info, _) = review(&mut server, "preview_video", args);
        assert_eq!(info["timeline"]["note"], Value::Null, "{name}");
        assert_eq!(info.get("things").is_some(), world && at != json!([]), "{name}");
    }
    // Everything else is prose. An example with a new name has to be tried too.
    for (name, text) in guide {
        let tried = scores.contains(&name.as_str()) || pictures.contains(&name.as_str());
        let prose = !text.to_string().contains("\\n");
        assert_ne!(tried, prose, "is {name} an example or prose?");
    }
}

#[test]
fn every_name_in_the_guide_has_a_value() {
    let mut server = Server::start();
    let guide = server.ok_json("composition_guide", json!({}));
    let prose: Vec<String> = guide
        .as_object()
        .unwrap()
        .values()
        .map(Value::to_string)
        .filter(|text| !text.contains("\\n"))
        .collect();
    let names: std::collections::BTreeSet<&str> = prose.iter().flat_map(|text| dollar_names(text)).collect();
    for name in &names {
        let source = format!(
            "documentsize 40x40\nshape dot template=ellipse\n  fill #ff0000\nplace dot shape=dot at=${name},0 size=4x4\ntimeline duration=1s\n"
        );
        server.ok("preview_video", json!({"source": source, "at": []}));
    }
    for name in ["rms", "peak", "bass", "mid", "high", "onset"] {
        assert!(names.contains(format!("audio_{name}").as_str()), "{name} is not in the guide");
    }
    assert!(names.contains("stem_"), "stems are not in the guide");

    // An agent that still writes the short name is told the whole one.
    let source = "documentsize 40x40\nshape dot template=ellipse\n  fill #ff0000\nplace dot shape=dot at=$rms,0 size=4x4\n";
    let error = server.error("preview_video", json!({"source": source}));
    assert!(error.contains("unknown name '$rms'; did you mean '$audio_rms'?"), "{error}");
}

#[test]
fn a_model_is_as_large_and_turned_as_the_guide_says() {
    if !strok_render::world::available() {
        eprintln!("SKIPPED: worlds need a graphics card with ray tracing");
        return;
    }
    let models = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../strok/strok-core/tests/models/room.strok");
    let source = "documentsize 200x100
solid chair template=model src=\"crate.glb\"
world hall
  place own solid=chair at=0,0,0
  place double solid=chair at=3,0,0 scale=2
  place sized solid=chair at=6,0,0 size=0.5
  place middle solid=chair center=9,2,0
  place arrow solid=box at=0,0,4 size=0.2x0.2x2 rotation=30
  place turned solid=box at=0,0,8 size=2x0.2x0.2 rotation=90,90,0
  camera front from=0,1,20 look=0,1,0
";
    let mut server = Server::start();
    let args = json!({"source": source, "path": models, "at": [0], "width": 32, "layers": true});
    let (info, _) = review(&mut server, "preview_video", args);
    let things = info["things"].as_array().unwrap();
    let thing = |name: &str| {
        let found = things.iter().find(|t| t["name"].as_str().unwrap().ends_with(name));
        &found.unwrap_or_else(|| panic!("{name}: {info}"))["world"]
    };
    let side = |name: &str, i: usize| thing(name)["size"][i].as_f64().unwrap();
    let longest = |name: &str| (0..3).map(|i| side(name, i)).fold(0.0, f64::max);
    assert!((longest("double") - 2.0 * longest("own")).abs() < 1e-5);
    assert!((longest("sized") - 0.5).abs() < 1e-5);
    assert_eq!(thing("middle")["center"], json!([9.0, 2.0, 0.0]));
    // The front, which points at the viewer, turns to the right.
    let near = &thing("arrow")["extremes"]["max_z"];
    assert!(near[0].as_f64().unwrap() > 0.4, "{near}");
    // Around x first, which only rolls this rod, and then around y.
    let reach = thing("turned");
    let length = |i: usize| reach["max"][i].as_f64().unwrap() - reach["min"][i].as_f64().unwrap();
    assert!((length(2) - 2.0).abs() < 1e-5, "{reach}");
}
