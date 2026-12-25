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
