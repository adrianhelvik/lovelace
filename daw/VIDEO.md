# Video in Lovelace

Choose **Video** in the desktop app. If the song has no drawing, you can
experiment with [Afterlight](src/video/afterlight.strok). Opening the view
leaves the song untouched. **Add to song** or your first edit keeps the
example with the song. **Blank** starts a new drawing. **Open…** brings in
an existing Strøk document, including a sequence. Undo restores the previous
drawing. **Music** returns to the arrangement or phrase canvas.

## Try an edit

1. Select **sun** in Layers or click the sun on the stage. Drag it, then
   drag the lower-right handle to resize it. Hold Shift to constrain a move
   to one axis or keep the proportions while resizing. The inspector also
   accepts exact values.
2. Click the ruler at two seconds. Use the arrow-shaped frame controls to
   step one frame at a time. In the inspector, click the keyframe control
   beside Position. Change the destination coordinates and choose an easing
   curve. Drag either diamond on the timeline to retime that endpoint.
3. Select **boat** and drag it. Both ends of the existing motion path move
   together. Use **Edit keyframes** to change just one end.
4. Select **Source** to see the Strøk document. Double-click a layer or
   shot to jump to its line. Changes in the text update the stage. During
   an invalid edit the last good frame stays visible and export waits for a
   valid drawing. Undo and redo use the project history.
5. Choose **Scene** to change canvas dimensions, duration or frame rate.
   Changing the page size keeps the coordinates of the artwork. A drawing
   without a timeline can use the length of the song.

Use the toolbar to add a rectangle, ellipse or text. **Media** places a
local image or movie as a layer. Set a clip's in point and playback speed
in the inspector. Its sound is separate from the composition soundtrack.
Graphical controls edit literal values on top-level declarations. A lock
or **Edit in source** leads to expressions, gradients, nested artwork and
other constructs that require the [full language](../strok/DSL_SPEC.md).

## Two play buttons

- The main transport plays the DAW song. The picture follows the song's
  playhead, including seeks, loops and tempo changes. Scrubbing the picture
  seeks the song. The song clock supplies beats and bars to silent drawings
  unless the drawing defines its own tempo.
- The control below the picture plays the film on its own. Use it to watch
  past the end of the song or audition an attached `.lace` or `.wav` score.
  With no linked score it plays the picture silently. Starting the song
  takes over playback.

## Rooms with depth

A drawing can hold a `world`: a table, a chair or solid letters in real light.
[Make it real](../examples/make-it-real/) starts as a flat page and pulls back to show
that the page stands on a table. While you work the stage first shows a quick
draft, and lights it better when you pause. The language is described under
[Worlds](../strok/DSL_SPEC.md#worlds-solid-things-in-real-light).

The timeline shows every line of a `timeline` block, also those that use a named
moment such as `drop` or a section of the song. Things that enter or leave have a
**Look** in the inspector.

To assemble a film, choose **Sequence…** on the starting example or a
blank canvas and select one or more Strøk scenes. **Add shots…** appends
more. Stills start with a four-second hold. Move or remove a shot in its
inspector. Section-bound shots follow their score.

For a multi-shot example, open [Paper Sun](../examples/paper-sun/paper-sun.strok).
The first preview synthesizes the linked score. Click a shot to jump to its
start. Edit its duration and transition in the inspector. Shot times come
from the Strøk motion planner, including overlaps. Open a shot's own file
to edit its artwork separately.

## What is saved

The project stores the root Strøk source on each song, along with the
original path of an imported drawing. That path locates relative references.
A new drawing uses the saved project's folder. Artwork, media, scores and
shot files stay on disk. Keep those files available when moving a project.
The reload button next to **Scene** or **Sequence** rereads linked resources.
To replace the root text from disk, use **Open…** again.

- Save the project to keep edits in the `.lvld` file. **Save copy** writes
  a standalone `.strok` to the location you choose. Relative references
  in a copy still need their original folder layout.
- **PNG** saves the current frame at document resolution.
- **Export MP4** uses the drawing's soundtrack when it specifies one.
  Otherwise the DAW bounces the active song mix. The picture determines
  the duration. FFmpeg with H.264 and AAC support is required. Video clips
  also use ffprobe. Both programs must be on the desktop app's PATH.

The desktop app handles live rendering and local files. The browser-only
development page can edit source but has no native renderer.

## Working with an agent

The [Lovelace MCP server](../docs/mcp.md) can inspect the film without
changing the window. Call `preview_video` with `{"song":"open","at":[0,"1bar"],"audio_duration_s":2}`
to see two frames and hear the first two seconds. To watch the first bar
with sound, call `preview_motion` with `{"song":"open","range":"0bars..1bar"}`
and play the temporary MP4 at `saved`. Both tools accept `source` to audition
a replacement. Use `write_video` for a project on disk, or `render_video`
to export a movie.

For an edit in the window, use `read_open_video` then `write_open_video`. The result includes the active song, the
root source and its path if present, and a `base` token. Pass that token
and the complete revised `source` to the write tool. A concurrent edit,
song switch or busy window can prevent a write. Read again and reconcile
changes. A successful write preserves the reference path and takes one
undo step. Save the project to persist it.

The [Strøk CLI and MCP server](../strok/README.md) work directly on
standalone drawings. From the repository root, render a frame with

```sh
cargo run --locked --manifest-path strok/Cargo.toml -p strok-cli -- \
  -f daw/src/video/afterlight.strok render --at 3s --out frame.png
```
