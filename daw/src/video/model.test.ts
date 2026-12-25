import { describe, expect, it } from "vitest";
import {
  addVideoMedia, addVideoPrimitive, addVideoTrack, appendShots, arrangeShot, deleteVideoLayer, deleteVideoTrack, duplicateVideoLayer,
  editVideoCanvas, editVideoLayer, editVideoShot, editVideoTimeline, editVideoTrack, parseVideoSource,
} from "./model";

describe("graphical source edits", () => {
  it("resizes only a literal canvas and preserves the drawing", () => {
    const text = "documentsize 640x480 # sketch\nplace title shape=title at=10,20\n";
    const portrait = { width: 720, height: 1280 };
    expect(editVideoCanvas(text, portrait)).toBe(text.replace("640x480", "720x1280"));
    expect(editVideoCanvas(text, { ...portrait, height: 0 })).toBe(text);
    const dynamic = text.replace("640", "$width");
    expect(editVideoCanvas(dynamic, portrait)).toBe(dynamic);
  });

  it("patches literals in place while preserving spacing, comments, and CRLF", () => {
    const source = [
      "documentsize 640x360",
      "place orb shape=orb  center= 32, 50 size=50 x 100 rotation=12 deg # orb",
      "  fill #aabbccdd  // paint",
      "  opacity .7 # shade",
      "group sky opacity=0.5 at=0,0 clip=a,b",
      "  place star shape=orb at=0,0",
      "instance mark from=wordmark label=\"A #1 // literal\"",
      "",
    ].join("\r\n");
    const parsed = parseVideoSource(source);
    expect(parsed).toMatchObject({ width: 640, height: 360 });
    expect(parsed.layers).toMatchObject([
      { id: 1, position: { x: 32, y: 50, kind: "center" }, rotation: 12, fill: "#aabbccdd", opacity: 0.7 },
      { id: 4, name: "sky", opacity: 0.5, editable: { size: false, fill: false } },
      { id: 6, name: "mark", shape: "wordmark", editable: { position: true, size: true, rotation: false } },
    ]);
    const edited = editVideoLayer(source, 1, {
      position: { x: 14, y: 25 }, size: { width: 11, height: 12 }, rotation: -15, opacity: 0.3, fill: "#223344",
    });
    expect(edited).toBe(source.replace("32, 50", "14, 25").replace("50 x 100", "11 x 12")
      .replace("12 deg", "-15 deg").replace("#aabbccdd", "#223344").replace(".7", "0.3"));
    expect(editVideoLayer(source, 1, { opacity: 0.7 })).toBe(source);
  });

  it("keeps expressions, anchored locations, auto sizing and gradients intact", () => {
    const source = [
      "let gain 0.25",
      "shape shared template=ellipse",
      "  fill linear(left, right, #112233, #445566)",
      "group intro at=10, 30 + sin($t) rotation=(30 * $t)deg opacity=$gain",
      "  place nested shape=shared at=0,0",
      "place badge shape=shared at=intro.center size=20xauto",
      "  opacity 0.1 + $gain",
      "place line shape=shared from=2,2 to=15,15",
    ].join("\n");
    const patch = {
      position: { x: 10, y: 10 }, size: { width: 11, height: 12 }, rotation: 20, opacity: 0.4, fill: "#ffffff",
    };
    expect(editVideoLayer(source, 3, patch)).toBe(source);
    expect(editVideoLayer(source, 4, patch)).toBe(source);
    expect(editVideoLayer(source, 5, patch)).toBe(source.replace("size=20xauto", "size=20xauto rotation=20deg"));
    expect(editVideoLayer(source, 7, { size: patch.size, position: patch.position })).toBe(source);
    expect(parseVideoSource(source).layers[1]?.opacity).toBeNull();
  });

  it("adds scoped overrides to a placement of a shared shape", () => {
    const source = "shape card template=rectangle\r\n  fill #123456\r\nplace other shape=card\r\nplace card shape=card";
    const edited = editVideoLayer(source, 3, { position: { x: 2, y: 3 }, opacity: 0.5, fill: "#abcdef" });
    expect(edited).toBe(source + " at=2,3\r\n  opacity 0.5\r\n  fill #abcdef");
    expect(parseVideoSource(edited).layers.map((layer) => layer.fill)).toEqual(["#123456", "#abcdef"]);
  });

  it("adds primitives with unique names and keeps the authored scene when duplicating or removing a layer", () => {
    const source = "documentsize 640x360\r\n# heading\r\n";
    const rect = addVideoPrimitive(source, "rect");
    const ellipse = addVideoPrimitive(rect, "ellipse", { name: "rect" });
    const complete = addVideoPrimitive(ellipse, "text", { text: "A # mark // here" });
    const layers = parseVideoSource(complete).layers;
    expect(layers.map((layer) => layer.name)).toEqual(["rect", "rect-2", "text"]);
    expect(complete).toContain('content "A # mark // here"\r\n');
    expect(complete.replace(/\r\n/g, "")).not.toContain("\n");
    const id = layers[0]!.id;
    const copied = duplicateVideoLayer(complete, id);
    expect(parseVideoSource(copied).layers.map((layer) => layer.name)).toEqual(["rect", "rect-copy", "rect-2", "text"]);
    expect(deleteVideoLayer(copied, id + 1)).toBe(complete);
  });

  it("preserves inline and standalone comments on deletion", () => {
    const source = "place card shape=card # heading\n  fill #abcdef // paint\n# keep\nplace other shape=card";
    expect(deleteVideoLayer(source, 0)).toBe("# heading\n  // paint\n# keep\nplace other shape=card");
  });

  it("protects references when removing a layer", () => {
    const source = [
      "group card",
      "  place label shape=label",
      "place footer shape=box below=label",
      "timeline duration=6s",
      "  0s..1s card opacity 0 -> 1",
    ].join("\n");
    expect(deleteVideoLayer(source, 0)).toBe(source);
    const withoutAnchor = source.replace(" below=label", "");
    expect(deleteVideoLayer(withoutAnchor, 0)).toBe(withoutAnchor);
  });
});

describe("opacity, blend and blur", () => {
  const shape = "shape orb template=ellipse\n  opacity 0.9\n  blur 4\n";
  const only = (source: string) => parseVideoSource(source).layers[0]!;
  const styled = { opacity: 0.5, blend: "screen", blur: 2 };
  const editable = { opacity: true, blend: true, blur: true };
  const patch = { opacity: 0.25, blend: "multiply", blur: 6 };

  it("reads and rewrites them where they are written", () => {
    for (const [source, edited] of [
      ["place a shape=orb opacity=0.5 blend=screen blur=2 at=1,2 # keep",
        "place a shape=orb opacity=0.25 blend=multiply blur=6 at=1,2 # keep"],
      ["place a shape=orb at=1,2\n  opacity 0.5 # keep\n  blend screen\n  blur 2",
        "place a shape=orb at=1,2\n  opacity 0.25 # keep\n  blend multiply\n  blur 6"],
      ["place a shape=orb blend=screen\n  opacity 0.5\n  blur 2",
        "place a shape=orb blend=multiply\n  opacity 0.25\n  blur 6"],
    ] as const) {
      const layer = only(shape + source);
      expect(layer).toMatchObject({ ...styled, editable });
      expect(editVideoLayer(shape + source, layer.id, patch)).toBe(shape + edited);
      expect(editVideoLayer(shape + source, layer.id, styled)).toBe(shape + source);
    }
  });

  it("adds each of them once, and falls back to what the shape says", () => {
    const source = `${shape}place a shape=orb`;
    const layer = only(source);
    expect(layer).toMatchObject({ opacity: 0.9, blend: null, blur: 4, editable });
    const edited = editVideoLayer(source, layer.id, patch);
    expect(edited).toBe(`${source}\n  opacity 0.25\n  blend multiply\n  blur 6`);
    const again = editVideoLayer(edited, layer.id, styled);
    expect(again).toBe(`${source}\n  opacity 0.5\n  blend screen\n  blur 2`);
  });

  it("leaves expressions and values that mean nothing alone", () => {
    for (const source of [
      "place a shape=orb opacity=$gain blur=2 + $t blend=screen",
      "place a shape=orb blend=screen\n  opacity $gain\n  blur 2 + $t",
    ]) {
      const layer = only(shape + source);
      expect(layer).toMatchObject({ opacity: null, blur: null, editable: { opacity: false, blur: false, blend: true } });
      expect(editVideoLayer(shape + source, layer.id, { opacity: 0.2, blur: 3 })).toBe(shape + source);
    }
    const plain = `${shape}place a shape=orb`;
    expect(editVideoLayer(plain, 3, { opacity: 2, blend: "glow", blur: -1 })).toBe(plain);
  });

  it("knows that a group has no blur, and an instance has none of them", () => {
    const group = "group sky opacity=0.5 blend=screen\n  place a shape=orb\n    blur 3";
    expect(only(group)).toMatchObject({ opacity: 0.5, blend: "screen", blur: null, editable: { opacity: true, blend: true, blur: false } });
    expect(editVideoLayer(group, 0, patch)).toBe(group.replace("0.5", "0.25").replace("screen", "multiply"));
    const instance = "instance a from=card";
    expect(only(instance)).toMatchObject({ editable: { opacity: false, blend: false, blur: false } });
    expect(editVideoLayer(instance, 0, patch)).toBe(instance);
  });
});

describe("media placements", () => {
  it("adds an image with a quoted path and fits it to the composition proportionally", () => {
    const source = "documentsize 640x360\r\n# keep\r\n";
    const path = "/Users/Example/Media Folder/City #2.JPG";
    const edited = addVideoMedia(source, path, 1200, 600);
    expect(edited).toBe(source + [
      "", "shape city-2 template=image", `  src "${path}"`, "  fit contain",
      "place city-2 shape=city-2 center=320,180 size=640x320", "",
    ].join("\r\n"));
    expect(parseVideoSource(edited).layers[0]).toMatchObject({
      media: { kind: "image", filename: "City #2.JPG", path },
      size: { width: 640, height: 320 },
    });
  });

  it("handles supported extensions and leaves unsafe paths or dimensions untouched", () => {
    const source = "documentsize 640x360";
    for (const extension of ["png", "jpg", "jpeg", "gif", "webp", "svg"]) {
      expect(addVideoMedia(source, `assets/still.${extension}`, 40, 60)).toContain("template=image");
    }
    for (const extension of ["mp4", "mov", "webm", "m4v"]) {
      expect(addVideoMedia(source, `C:\\My Media\\clip.${extension}`, 40, 60)).toContain("template=video");
    }
    for (const path of ['a"b.png', "a\nb.png", "https://example.com/x.png", "asset.pdf", "path/"]) {
      expect(addVideoMedia(source, path, 200, 100)).toBe(source);
    }
    expect(addVideoMedia(source, "clip.mp4", 0, 100)).toBe(source);
  });

  it("adds local overrides without changing shared or dynamic video operations", () => {
    const source = [
      "shape reel template=video",
      '  src "clips/first cut.mp4"',
      "  from .75  # source in point",
      "  speed 1 + $t",
      "place a shape=reel at=0,0 size=480x270",
      "  from 1.25 # take A",
      "place b shape=reel at=500,0 size=480x270",
    ].join("\n");
    expect(editVideoLayer(source, 4, { mediaOffset: 2.5, mediaSpeed: 2 })).toBe(source.replace("1.25", "2.5"));
    expect(editVideoLayer(source, 6, { mediaOffset: 3 })).toBe(source + "\n  from 3");
    expect(parseVideoSource(source).layers[0]).toMatchObject({
      media: { kind: "video", filename: "first cut.mp4", offset: 1.25, speed: null },
      editable: { mediaOffset: true, mediaSpeed: false },
    });
  });
});

describe("timeline and sequence source edits", () => {
  it("shows ordinary, camera, scheme and token tracks with source line IDs", () => {
    const source = [
      "timeline duration=4bars bpm=80 fps=24",
      "  0s..1s moon at 0,0 -> 20,40 ease=out",
      "  0s..1s camera view 0,0,640,360 -> 10,10,320,180",
      "  0s..1s scheme base -> morning",
      "  0s..1s token $ink #abcdef -> #000000",
    ].join("\n");
    expect(parseVideoSource(source).timeline).toMatchObject({
      duration: "4bars", fps: 24, bpm: 80,
      tracks: [
        { id: 1, target: "moon", property: "at", ease: "out" },
        { id: 2, target: "camera", property: "view" },
        { id: 3, target: "scheme", property: "", from: "base" },
        { id: 4, target: "token", property: "$ink", from: "#abcdef" },
      ],
    });
  });

  it("edits timings and literal endpoints without replacing dynamic ones", () => {
    const source = "timeline fps=24 duration=5s\r\n\t0s..3s moon  at ($x + 1, 0) -> 40,50  # glide\r\n";
    const edited = editVideoTrack(source, 1, { start: "750ms", end: "4s", from: "10,20", to: "50,40", ease: "in-out" });
    expect(edited).toBe(source.replace("0s..3s", "750ms..4s").replace("40,50", "50,40 ease=in-out"));
    expect(editVideoTrack(edited, 1, { start: "5s" })).toBe(edited);
    expect(editVideoTimeline(edited, { duration: "6s", fps: 30 })).toBe(edited.replace("24 duration=5s", "30 duration=6s"));
  });

  it("shows lines that leave things out, and edits them in place", () => {
    const source = [
      "timeline duration=8bars",
      "  cue drop 4bars",
      "  drop..drop+1beat title enter",
      "  1s..2s dots leave fall by=20 stagger=0.1s",
      "  1s..2s moon at -> 40,50",
      "  0s..3s moon opacity 0 -> 1 -> 0.5 ease=out",
      "  0s..3s room.camera flat -> wide",
      "  0s..3s moon at 0,0 40,50",
    ].join("\n");
    expect(parseVideoSource(source).timeline).toMatchObject({
      cues: [{ name: "drop", time: "4bars" }],
      tracks: [
        { id: 2, target: "title", property: "enter", from: null, to: "fade", start: "drop", end: "drop+1beat" },
        { id: 3, target: "dots", property: "leave", to: "fall" },
        { id: 4, target: "moon", property: "at", from: null, to: "40,50" },
        { id: 5, from: "0", through: ["1"], to: "0.5", ease: "out" },
        { id: 6, target: "room.camera", property: "", from: "flat", to: "wide" },
      ],
    });
    expect(editVideoTrack(source, 2, { to: "rise" })).toBe(source.replace("title enter", "title enter rise"));
    expect(editVideoTrack(source, 3, { to: "pop" })).toBe(source.replace("leave fall", "leave pop"));
    expect(editVideoTrack(source, 3, { to: "sideways" })).toBe(source);
    expect(editVideoTrack(source, 4, { to: "1,2" })).toBe(source.replace("-> 40,50", "-> 1,2"));
    const seconds = (time: string) => ({ drop: 8, "drop+1beat": 8.5, "drop+1bar": 10 })[time] ?? null;
    expect(editVideoTrack(source, 2, { end: "drop+1bar" }, seconds)).toBe(source.replace("drop+1beat", "drop+1bar"));
    expect(editVideoTrack(source, 2, { end: "chorus" }, seconds)).toBe(source);
  });

  it("uses resolved seconds for mixed-unit edits when available", () => {
    const source = 'timeline duration=2bars audio="./song.lace"\n  0s..1beat title opacity 0 -> 1';
    const resolve = (time: string) => time === "0.75s" ? 0.75 : 0.5;
    expect(editVideoTrack(source, 1, { start: "0.75s" }, resolve)).toBe(source);
  });

  it("creates a usable timeline, inserts tracks with existing indentation and retains inline comments on removal", () => {
    const source = "place moon shape=moon";
    const created = addVideoTrack(source, {
      target: "moon", property: "rotation", start: "1s", end: "8s", from: "-20deg", to: "10", ease: "spring",
    });
    expect(created).toBe(source + "\n\ntimeline duration=8s fps=30\n  1s..8s moon rotation -20deg -> 10 ease=spring");
    const id = parseVideoSource(created).timeline!.tracks[0]!.id;
    expect(deleteVideoTrack(created + " # motion", id)).toBe(source + "\n\ntimeline duration=8s fps=30\n  # motion");
    expect(editVideoTimeline(source, { fps: 60 })).toBe(source + "\n\ntimeline duration=6s fps=60");
  });

  it("edits only the selected shot, preserving quoted paths and musical transition syntax", () => {
    const source = [
      'sequence fps=30 audio="./a # b.lace"',
      '  shot "./1 // # intro.strok" section="opening bars" transition=fade(1beat, #ccddff)  // opening',
      '  shot "./2.strok" duration=4bars transition=crossfade:1beat',
    ].join("\r\n");
    const edit = editVideoShot(source, 1, { duration: "2bars", transition: "wipe-right(0.6s)" });
    expect(edit).toBe(source.replace("fade(1beat, #ccddff)", "wipe-right(0.6s) duration=2bars"));
    expect(parseVideoSource(edit).shots[0]).toEqual({
      id: 1, path: "./1 // # intro.strok", duration: "2bars", transition: "wipe-right(0.6s)", section: "opening bars",
    });
    expect(editVideoShot(edit, 1, { duration: null })).toBe(edit.replace(" duration=2bars", ""));
    expect(editVideoShot(source, 1, { duration: "0s", transition: "fade(1)" + "\nplace nope" })).toBe(source);
  });
});

it("assembles a sequence, moves complete declarations, and keeps the score and comments", () => {
  const root = 'documentsize 640x360\r\nsequence fps=24 audio="song.lace"\r\n  shot "one.strok" duration=2bars # start';
  const next = appendShots(root, [{ path: "/art/last scene.strok", timed: false }]);
  expect(next).toBe(root + '\r\n  shot "/art/last scene.strok" duration=4s');
  const moved = arrangeShot(next, 3, "earlier");
  expect(moved.split("\r\n").slice(-2)).toEqual([
    '  shot "/art/last scene.strok" duration=4s', '  shot "one.strok" duration=2bars # start',
  ]);
  expect(arrangeShot(moved, 2, "remove")).toBe(root);
  expect(arrangeShot(root, 2, "remove")).toBe(root);
  const tied = next.replace("duration=2bars", "section=intro");
  expect(arrangeShot(tied, 3, "earlier")).toBe(tied);
});
