# Compose music and pictures with Lovelace MCP

`lovelace-daw mcp` runs locally over standard input and output. An agent can
write music, animate a picture, listen to passages, inspect frames and leave a
project someone can continue editing in Lovelace. File tools work with the
app closed. Use `song: "open"` to work alongside someone in the editor.

The server uses the app's mixer without opening an audio device. It returns
WAV and PNG content directly to clients that support those media types.
Use this server with a trusted local client. It can access files as the
current user and does not provide a remote endpoint.

## Add it to Claude Code

Build the DAW binary once:

```bash
pnpm --dir daw install --frozen-lockfile
pnpm --dir daw build
cargo build --locked -p lovelace-daw --release
```

Then add the server, in the folder you want the agent to work in:

```bash
claude mcp add lovelace -- /path/to/lovelace/target/release/lovelace-daw mcp
claude mcp list        # lovelace: ... - ✔ Connected
```

Pass `--scope user` to have it in every folder.

## Add it to another MCP client

Any client that starts a stdio server takes the same command. In the common JSON form:

```json
{
  "mcpServers": {
    "lovelace": {
      "command": "/path/to/lovelace/target/release/lovelace-daw",
      "args": ["mcp"]
    }
  }
}
```

Set `LOVELACE_PLUGINS_DIR` in the server's environment to use a plugins folder other than the repo's `plugins/`.

## Make a first cut

Call `composition_guide` with `{}` for a complete two-bar score, matching
animation and an example of placing a logo. It also has short examples of
mixing sounds in a synth, light that follows the song, and a 3D model. The same sources are in
[first-cut](../examples/first-cut/). Its separate `voice` example moves
from speech to singing in one phrase. See [the voice guide](../examples/voice/)
for the IPA alphabet and optional local voice pack. The separate
`voice_phrase` example uses a named score and a reusable gesture.
See [phrases and gestures](../examples/voice/phrases.md) to inspect a
take's planned phone and note boundaries with `voice_plan`.

From the repository root an agent can
try the example with these calls. Each JSON object below is the tool's
arguments.

1. **Listen** with `preview_song`.

   ```json
   {"song":"examples/first-cut/first-cut.lace","start_s":0.6,"duration_s":2}
   ```

2. **Inspect individual frames** with `preview_video`. At 100 BPM the second image lands at 2.4 seconds.

   ```json
   {"song":"examples/first-cut/first-cut.lace","file":"examples/first-cut/first-cut.strok","at":[0,"1bar","7beats"],"audio_duration_s":4,"layers":true}
   ```

3. **Try a change** with `read_video` and the same `file`. Change the returned text, then call `preview_video` with `source` and its reference `path` in place of `file`. The draft stays in memory. To revise the music, use `edit_song` or `write_song_text` and give the preview the revised song.
4. **Save the editable composition** with `write_video`. This example uses the original drawing. Substitute the reviewed `source` and `path` to save your revision.

   ```json
   {"song":"examples/first-cut/first-cut.lace","file":"examples/first-cut/first-cut.strok","save_to":"first-cut.lvld"}
   ```

5. **Watch the cut** with `preview_motion`. Play the temporary MP4 at the path returned in `saved` to judge the timing against the score.

   ```json
   {"song":"first-cut.lvld","range":"0bars..1bar"}
   ```

6. **Export the movie** with `render_video`. Omit `range` for the whole movie.

   ```json
   {"song":"first-cut.lvld","save_to":"first-cut.mp4"}
   ```

## Preview and export tools

### `preview_song`

`start_s` defaults to zero. `duration_s` defaults to four seconds and can be
up to ten. The first text block gives the actual start, duration, sample rate
and channel count. An MCP `audio` block contains the 16-bit WAV. A late
excerpt processes the earlier audio so delays and releases sound right.
The mixer stops after the requested passage and only retains that excerpt.

### `preview_video`

Give a project `song`, `song: "open"`, a standalone Strøk `file`, or inline
`source`. Combine a file or source with a song to try them together. For a
project with several songs, choose one with `project_song`. Set `path` beside
the assets to resolve imports, logos, shots and audio for an inline draft.

- `at` accepts up to eight positions in any order. Numbers are seconds. Strings can use `ms`, `s`, `beats` or `bars`. Positions count from zero. The default is `[0]`. Use `[]` for the timeline and shot boundaries without rendering any frames.
- The first text block holds `timeline`, `times_s` and `soundtrack`. PNG image blocks follow in the requested order. The default width is 480 pixels, with a maximum width of 1280 and a combined limit of four megapixels per call.
- `layers: true` returns names and bounds at the first position in a single scene. For a sequence, use the timeline to find the shot and inspect that file on its own.
- With a `world` in that scene, the reply also has `things` and `cameras`. Each thing has its `name`, such as `room.mug`, its `kind`, whether it is `visible`, and its `bbox` on the page, which is null when it is hidden or behind the camera. Its `world` holds `at`, `center`, `size` and `rotation`, the box around it from `min` to `max`, and `extremes`: the point that reaches the furthest in each direction. For a GLB model these come from its triangles, in the pose they have at that moment. When a whole edge reaches equally far, you get the middle of it. Each camera has the `world` it films, its `eye` and the point it `look`s at. All of these are in the coordinates of the world.
- `audio_duration_s` adds a WAV starting at the first requested position, up to ten seconds or the end of the movie. An excerpt is limited to 960,000 interleaved samples. Request fewer seconds for higher sample rates or channel counts.
- A Strøk soundtrack takes priority over the song mix. A picture without one can still follow the song with `$audio_rms` and `$stem_bass`, and use its sections as moments. The mix is only rendered for that when the picture asks for it, and kept until the song changes. A section called "Big Drop" is the moment `big_drop`. `timeline.note` lists the stems when the picture asks for one that does not exist, and has the error when the song cannot be rendered. The preview then shows the picture as if the song was silent, and `render_video` fails. Inline listening supports a linked Lovelace score or WAV. Other soundtrack formats can be muxed during export. With no soundtrack, the song supplies the mix and its tempo map unless the drawing sets its own tempo.

Keep the same MCP process running between revisions. It retains one prepared
soundtrack. Self-contained scores are compared by their exact text. Scores
that import other modules or call `file()` are synthesized again so edits
to external files are heard. The server rereads picture files on each call.

### `preview_motion`

Use the same `song`, `project_song`, `file`, `source` and `path` inputs as
`preview_video`. The result is a playable MP4 on the server's filesystem.
Each call creates a new temporary file so you can compare two drafts.
The file survives server shutdown. Remove it after review.

- `range` selects a passage on the original timeline, for example
  `"1.5s..3s"` or `"2beats..2bars"`. Omit it to see the first four seconds
  or the full picture if shorter. The limit is ten seconds and 600 frames.
- `width` sets the preview width up to 1280 pixels. A preview defaults to
  the document width capped at 640 pixels and retains the source frame rate.
- `saved` gives the local path. The reply includes `start_s`, `duration_s`,
  `frames`, `fps`, `width`, `height` and the soundtrack source.

The preview uses the MP4 exporter, including linked video and the project
mix unless the drawing supplies a soundtrack. It needs FFmpeg and, for
linked footage, ffprobe. For a longer cut or a specific destination,
use `render_video`.

### `read_video` and `write_video`

Read a `.strok` with `file`, or a project's embedded drawing with `song`.
The result includes the source and its resource path. A project song with no
drawing has null source. `song_summary` reports `has_video` for a project.

To save a standalone `.strok`, supply `source` and `save_to`. For a `.lvld`
destination, give a song plus either `file` or `source`. The server checks
the drawing, imports and shot references before saving. It preserves the
other songs. The project embeds the root drawing and editable song data.
Keep any linked scores, images, shots and audio assets available at their
reference paths. A project imported from `.lace` contains the DAW's editable
interpretation. Keep the original text for constructs the editor cannot
represent.

For unsaved work in the app, `read_open_video` returns the active picture's
source, path and a `base` token. Pass the token and the revised `source` to
`write_open_video` for one undoable edit. Read again if the token is stale.
Save in the app to keep the edit.

### `render_video`

The input is the same composition as `preview_video`. Choose a `.mp4`
`save_to` and optionally a `range` and `width`. A range uses the original
timeline, including tempo changes. The output keeps the aspect ratio and
uses even dimensions for H.264. Install FFmpeg on the server's PATH. Video
assets also use ffprobe. A failed encode leaves the destination untouched.
Both file-writing video tools require `overwrite: true` to replace a file.

## Songs

Every tool that reads a song takes `song`:

- a path to a `.lvld` project, a `.lace` song text or a `.json` song,
- the word `demo`, for the demo song,
- or the word `open`, for the song showing in the running app, with its unsaved edits. See [The open song](#the-open-song).

A `.lvld` project can hold several songs. `project_song` picks one by its name, or by its number from 1. Without it, the tools use the first song. `list_songs` lists them, and `add_song` adds one.

Relative paths start from the server's working folder, which is the folder the client started it in. Absolute paths are safer.

A `.json` song is the form the app hands to the audio engine: tempo, tracks, clips, notes, effects, buses, sends, ducks, master effects. `get_song` shows it, and `edit_song` changes it.

### Audio clips and the song's tempo

An audio clip's `audio` is song text. `warp(file("loop.wav"), tempo: 128)` makes a loop played at 128 BPM land on the song's beats, at the song's tempo and through its tempo changes. Warp markers pin a second of the file to a beat of the clip: `warp(file("loop.wav"), tempo: 128, markers: [{ at: 0.96, beat: 2 }])`. Without `follow`, a clip plays as recorded. A slice of a loop is a clip of the same file through `trim` and a short `fade`. A kit of slices has one `pad("Slice n", …)` per slice. See `SPEC.md`, "Follow tempo".

## The loop

1. **`song_summary`**: get your bearings. Note each track's `path`.
2. **`analyze_song`**: measure the mix. Read the findings and their advice.
3. **`edit_song`** (or **`write_song_text`**): change the song, and save it to a new file. For the open song, change it in the window. To try a variation next to the song, **`add_song`** with `copy_of` adds a copy to the project.
4. **`analyze_song`** on the saved file, or on `open`: check that the change did what you meant.
5. Repeat 3 and 4.
6. **`preview_song`** returns a short listen. **`render_song`** writes a WAV or FLAC for a person to hear.
7. Save as `.lvld` when a person should carry on in the app.

## The open song

A person has a song open in the Lovelace window and asks their agent "make the bass sit better with the kick". With `song: "open"`, the agent works on that song.

- **The read tools** (`song_summary`, `get_song`, `get_song_text`, `analyze_song`, `render_song`) read the song as it is in the window now, with its unsaved edits.
- **`edit_song` with `song: "open"` and no `save_to`** changes the song in the window. With `save_to`, it saves the changed song to that file and leaves the window alone.
- **`open_song_state`** says what the person is looking at, so the agent can act on "this track".
- **Each result** carries a second text that says which app, project and song it was, for example ``The song open in Lovelace: `Night` in the project /songs/night.lvld, with unsaved edits. App profile: ….``
- **`project_song` does not apply.** The tools use the song that shows. To work on another song of the project, ask the person to open it, or give the project file.

### What the person sees

An agent's change is an ordinary edit, made through the same path as a person's edit:

- The song changes in the window at once.
- It is **one undo step**. The app's Undo (⌘Z) takes it back.
- A notice shows in the top right, such as **"Agent: 2 changes"**, with an **Undo** button. When the person made an edit after the agent, the button does not undo their edit. It says to use Undo instead.
- The project is marked as edited, in the title bar, and crash recovery saves it.
- Playback picks the change up as it picks up a person's edit: the mixer settings at once, and a playing loop re-renders the changed tracks.

### Safety

- **Same user only.** The running app listens on a Unix domain socket, `agent.sock` in its profile folder. Only the owner can read or write the socket file. When the profile folder's path is too long for a socket address (about 100 bytes), the socket lives in `/tmp/lovelace-agent-<user id>/`, a folder only the owner can enter.
- **Editor operations.** The socket takes `read`, `state`, `apply`, `read_video` and `write_video`. Rendering runs in the MCP process.
- **Checked before the window sees it.** `edit_song` checks the changes as it does for a file: all apply or none do, and the song must still read and compile. The error sentences are the same, and end with "Nothing changed in the window." The app checks again that the song reads as a song before it hands it to the page.
- **A drag is never broken.** While the person holds the mouse button down, or a control holds an undo step open, a change waits. It applies when they let go. If they still hold on after 10 seconds, the change is refused with "The person is dragging in the window. Try again in a moment."
- **The person's newer edits win.** The page refuses a change made against a song that changed after the agent read it. `edit_song` then reads the song again and applies the same changes to the newest song, up to three times. A `test` operation in the changes makes sure a path still points at the track you mean.
- **Not while recording, not over song text.** While the person records, or has unsaved song text open, a change is refused with a sentence that says why.

### Which app

The server reaches the app whose profile folder it would use itself: the folder `LOVELACE_PROFILE_DIR` gives, else the default (`~/Library/Application Support/com.lovelace.daw` on macOS, `~/.config/com.lovelace.daw` on Linux). For a copy of the app started with another `LOVELACE_PROFILE_DIR`, pass that folder as `app_profile`. Two apps never share a socket: a second app with the same profile folder leaves the socket to the first.

If no app runs with that profile, the tool says so: "The Lovelace app is not running with the profile …. Ask the person to start it and open the song, or give a song file instead of open."

The open song works on macOS and Linux.

## The tools

Results are compact JSON, without the notes, unless a tool's options ask for more. An error is a tool result with `isError: true` and a sentence that says what to do next.

### `song_summary`

Tempo, time signature, length, and each track with its id, JSON path, sound, volume in dB and as a linear gain, pan, mute, effects with their settings, sends and clip count. Then the buses, ducks and master. Effect settings are listed in the order of the effect's `params`.

```json
{"song": "demo"}
```

A track whose sound is a kit lists its pads. A note's pitch picks the pad, so to write a beat, give each note the `pitch` of the pad it should hit. A note on a pitch without a pad is silent.

Each duck lists `trigger` and `target` as the song JSON holds them, and `heard_from`, the words the app shows for the trigger: a track name, a bus name, or a track and one of its pads, like `Drums · Kick`. A duck that listens to one pad of a kit also lists `trigger_pad`, the pad's pitch, and `trigger_pad_note`, like `C2`. To make a duck listen to the kick pad only, set `trigger_pad` on it with `edit_song`, for example `{"op": "add", "path": "/ducks/0/trigger_pad", "value": 36}`. Remove `trigger_pad` to listen to the whole track again.

```json
{"id": 3, "path": "/tracks/2", "name": "Drums", "sound": "kit of 3 pads",
 "pads": [{"pitch": 36, "note": "C2", "name": "Kick", "sound": "kick(0.72)"},
          {"pitch": 38, "note": "D2", "name": "Snare", "sound": "snare(0.58)", "level_db": -3.0},
          {"pitch": 42, "note": "F#2", "name": "Closed hat", "sound": "hat(0.035)", "pan": 0.2}]}
```

### `open_song_state`

What the person sees in the window: the project path and whether it has unsaved edits, the song's name, the selected tracks and the track, bus or master in the Track panel, each with its JSON path, whether the song plays, the playhead and the loop. Positions are in bars from 0 at the song start, as `start_bars` is in the song JSON. `playhead_shown` is the position as the window shows it: bar.beat.tick, counted from 1.

```json
{}
```

```json
{"project_path": "/songs/night.lvld", "unsaved": true, "song_name": "Night",
 "selected_tracks": [{"id": 2, "name": "Bass", "path": "/tracks/1"}],
 "track_panel": {"kind": "track", "id": 2, "name": "Bass", "path": "/tracks/1"},
 "playing": false, "playhead_bars": 8, "playhead_shown": "9.1.00",
 "loop": {"start_bars": 8, "end_bars": 16, "on": true}}
```

### `get_song`

The song as JSON, the form `edit_song` patches. The notes are left out unless `notes` is true: each list of notes becomes a `note_count`. `tracks` returns only the tracks with those ids, each with its JSON path.

```json
{"song": "/songs/night.lvld", "tracks": [2, 5]}
```

### `get_song_text`

The song in the Lovelace song language. It plays the same as the app plays the song.

```json
{"song": "/songs/night.lvld", "project_song": "Verse idea"}
```

- **Identifiers come from the names.** A track called "Kick" is `track kick "Kick"`, its synth is `kick_sound` and its notes are `kick_notes`. When the identifier cannot give the name back, the name follows it as a string.
- **A chord track is one `track`.** Notes that start and end together are a chord, `[A3 C4 E4]:1`. Notes that overlap in any other way go on lines of their own in the pattern, joined with `+`. The track's effects run once, on the sum.
- **A tempo change is one line** before the tracks: `tempo 98 at bar(8)`. A change of meter is `time 3/4 at bar(16)`. Each track is written once and runs across the change, with its clips, its effects and its fader curve. To change the tempo of a part of the song, add, change or remove such a line.
- **A song with a different mix per section** is written as one section per part, and each track as one `track` per part: `track bass_seg0 "Bass"`, `track bass_seg1 "Bass"`. When the text is read back, the parts become one track again.
- **A track that a duck reaches** plays through a bus named after it, such as `kick_bus`. When one DAW track plays as several tracks, the bus carries its effects.
- **Text read back keeps the names.** Pass this text to `write_song_text`, and each track keeps its name.
- **A track block carries its settings,** one `key: value` per line after the play line: `mute: true`, `solo: true`, `solo_safe: true`, `bypass: true`, `group: beats`, `delay: 0.25beats`, `color: "#e0a030"`, `icon: "🎸"`, `note: "…"`. A setting at its default is left out. To mute or solo a track, add or change the line. Do not remove the track from the section.
- **An effect that is off** is written `off(lpf(800hz))`, in its place in the chain. It keeps its settings and passes the sound through.
- **A modulator moves an effect value** while the song plays. It follows the value after a `~`: `lpf(800.0 ~ lfo(1/4) * 2oct, 0.3)`. The sources are `lfo(rate, shape, phase:, free:)`, `random(rate, smooth:, seed:)`, `steps(rate, [values])` and `follow(track, attack:, release:)`, where `follow` takes the identifier of a track or a bus, such as `follow(kick)`. The amount carries the value's unit: `oct` for a frequency, `db` for a level, and `%` of the range of the value's control for the rest. A source that moves several values of one effect is written again at each value. SPEC.md §4.6.2a has the details.
- **A group** is declared once, `group beats "Drums" { volume: 0.8  mute: true }`, and each of its tracks says `group: beats`. A group has no sound of its own. Its level, mute and solo act on its tracks.
- **Markers and sections** are named places on the timeline: `marker "Drop" at bar(8)` and `section "Intro" at bar(0) to bar(8)`. `bar(0)` is the start of the song. They play nothing.
- **The song's title** is the string after the song's identifier: `song daw_session "Copper Sunrise" { … }`.
- **Text read back writes the same text.** Write a song as text, read it back, and write it again, and the text does not change.
- **A track's clips are a list,** one clip per line: `lead_sound plays [ lead_notes "Hook" at bar(8) for 8bars { loop: true }, … ]`. Each clip has its place (`bar(n)` or `beat(n)`, from 0), its length (`8bars`, `6beats`) and its settings: `loop`, `mute`, `transpose`, `gain`, `fade_in`, `fade_out`, `color`, `note`, `locked`. To move, cut, loop or mute a clip, change its line. To add a clip, add a line.
- **A clip of `<track>_notes` or `<track>_notes_2` plays notes of its own.** A clip of any other pattern plays a phrase. All clips of one phrase share it, so a change to the pattern changes each of them.
- **A track with one plain clip over the whole song** is written the short way: `bass_sound plays bass_notes`.
- **What the text does not carry:** the song's swing and master pan (they are folded into each track), the author and the song notes. In a song with a different mix per section, each track's notes are one pattern per part, so its clips are not kept either. A change made through the text loses these. Use `edit_song` to change a song that has them.

### `edit_song`

Applies JSON Patch operations ([RFC 6902](https://www.rfc-editor.org/rfc/rfc6902)) to the song JSON and saves the result to `save_to`. The extension picks the form: `.lvld`, `.json` or `.lace`. With `song: "open"` and no `save_to`, the changes apply in the app's window instead, as one undo step.

```json
{
  "song": "demo",
  "changes": [
    {"op": "test", "path": "/tracks/1/name", "value": "Bass"},
    {"op": "replace", "path": "/tracks/1/volume", "value": 0.58},
    {"op": "add", "path": "/tracks/1/effects/-", "value": {"kind": "eq_peak", "params": [250, -3, 1.2]}}
  ],
  "save_to": "/songs/demo-2.lvld"
}
```

- **All changes apply, or none do.** The changed song must read as a song and compile the way the app plays it. If it does not, nothing is saved, and the error gives the number of the change that broke it.
- **Track volume is a linear gain.** To change it by `d` dB, multiply it by `10^(d/20)`. A `gain` effect is in dB.
- **An effect's modulators** are its `modulators` list. Each has a `source` and the values it moves, `targets`, each with the index in `params` and an amount in the value's unit (octaves, dB or percent of the range, as `song_summary` shows):

  ```json
  {"op": "add", "path": "/tracks/1/effects/0/modulators", "value": [
    {"source": {"kind": "lfo", "rate": {"beats": 1}, "shape": "triangle"}, "targets": [{"param": 0, "amount": 2}]},
    {"source": {"kind": "follow", "track": 3, "attack_ms": 5, "release_ms": 120}, "targets": [{"param": 0, "amount": 1}]}
  ]}
  ```

  A rate is `{"hz": 2}` or `{"beats": 1}` (one cycle per quarter note). An `lfo` takes `shape` (`"sine"`, `"triangle"`, `"square"`, `"saw up"`, `"saw down"`), `phase` in degrees and `free`. A `random` takes `smooth_ms` and `seed`. A `steps` takes `values`, one to sixteen numbers from -1 to 1. A `follow` takes `track` (a track id) or `bus` (a bus name), `attack_ms` and `release_ms`. `song_summary` lists each effect's modulators, such as `lfo(1/4) on cutoff 2oct`.
- **A `test` operation** checks a value before the changes after it apply. Use it to make sure a path points at the track you mean.
- **A bus, send, duck or graph synth that came from `.lace` text** plays from that text until it is marked as changed. `edit_song` marks it when a change touches it, as the app does, and says so in `notes`.
- **Warnings** list effect settings outside the range of the app's controls, a wrong number of settings, and effect kinds the catalogue does not hold. The song is saved anyway.
- **For the open song,** `get_song` shows the song as the window holds it, and the paths in the changes point into that. Fields the server does not know are kept.
- **The input is never overwritten** unless `save_to` is the input and `overwrite` is true. Any file at `save_to` needs `overwrite: true`.
- **A `.lvld` from a `.lvld`** is the same project with this song replaced. The other songs stay. A `.lvld` from any other song is a new project with one song.

### `write_song_text`

Makes a song from `.lace` text and saves it. The text must parse, import and compile, or nothing is saved. A parse error gives its line and column. A `.lace` save keeps the text as written. A `.lvld` save makes a new project with this one song.

A track gets the name string after its identifier, or the identifier when there is none: `track lead_vocal "Lead Vocal" { … }` is a track called "Lead Vocal".

```json
{
  "text": "synth s = sine(440hz)\npattern p { A4:1 C5:1 }\ntrack t { s plays p }\nsection m { t }\nsong x { section m { t } }\nplay(x)\n",
  "save_to": "/songs/sketch.lace"
}
```

Relative `file("…")` paths in the text start from the folder of `save_to`.

To add the song to a project that exists, use `add_song` instead.

### `list_songs`

The songs of a `.lvld` project, in order: each song's number from 1, name, tempo, time signature, number of tracks and length. `project_song` in the other tools takes the number or the name.

```json
{"project": "/songs/album.lvld"}
```

```json
{"songs": [{"number": 1, "name": "Night", "tempo_bpm": 124.0, "time_signature": "4/4", "tracks": 7, "length_bars": 16.0, "length_s": 31.0},
           {"number": 2, "name": "Sketch", "tempo_bpm": 120.0, "time_signature": "4/4", "tracks": 1, "length_bars": 1.0, "length_s": 2.0}]}
```

### `add_song`

Adds a new song to a `.lvld` project and saves the project to `save_to`, which must end in `.lvld`. Give `text`, the song in the Lovelace song language, or `copy_of`, the name or number of a song of the project. The other songs stay as they are.

```json
{"project": "/songs/album.lvld", "name": "Sketch", "text": "synth s = sine(440hz)\npattern p { A4:1 C5:1 }\ntrack t { s plays p }\nsection m { t }\nsong x { section m { t } }\nplay(x)\n", "save_to": "/songs/album.lvld", "overwrite": true}
```

```json
{"project": "/songs/album.lvld", "name": "Night, quieter bass", "copy_of": "Night", "save_to": "/songs/album-2.lvld"}
```

- **The name must be new.** No other song of the project may have it.
- **A copy shares its phrases** with the song it copies, as songs of one project do in the app. A change to a phrase's notes shows in both songs.
- **A song from text gets its own phrases and instruments.** Ids the project already uses get new numbers, so the songs already there do not change.
- **A synth with a name the project already uses** must be the same synth, or nothing is saved. Rename the synth in the text.
- **The text is checked as `write_song_text` checks it.** It must parse, import and compile, or nothing is saved and the errors give line and column.
- **The input is never overwritten** unless `save_to` is the input and `overwrite` is true.

### `analyze_song`

Renders the song without sound and measures the mix. The digest holds the findings with their advice, the integrated loudness, true peak, loudness range, crest factor, stereo width, the tone against the profile's target, the most gain reduction of each compressor, limiter and clipper, and each track's loudness. `full: true` returns the whole report, which [analysis-report.md](analysis-report.md) describes.

```json
{"song": "/songs/demo-2.lvld", "profile": "streaming", "reference": "/refs/track.wav"}
```

`tracks: false` skips the per-track measurements, which is faster and leaves out the per-track findings.

### `render_song`

Writes a WAV or FLAC. `format` is `wav16`, `wav24`, `wav32f`, `flac16` or `flac24`. `normalize_lufs` turns the file to that loudness, held under a true peak of -1 dBTP. Returns the path, length, loudness and true peak of what was written.

```json
{"song": "/songs/demo-2.lvld", "save_to": "/songs/demo-2.wav", "normalize_lufs": -14}
```

### `list_effects`

The effects a track, bus or the master can hold: kind, label, what it does, and each setting with name, unit, range and default, in the order of `params`.

The EQ (`equalizer`) stores 28 numbers: seven bands of four. Its entry also has `layout`, a few lines that say which numbers belong to which band, what each number is, and how a band is switched on. With it, a JSON Patch can change one band:

```json
[{"op": "replace", "path": "/tracks/1/effects/0/params/12", "value": 2000},
 {"op": "replace", "path": "/tracks/1/effects/0/params/13", "value": -3}]
```

```json
{"kind": "compress"}
```

### `list_profiles`

The analysis profiles: `streaming`, `club` and `mix`, with their loudness and peak targets.

```json
{}
```

## The effect catalogue

The catalogue lives in `daw/src/effects.ts` (`EFFECT_CATALOG`). The server reads `daw/src/effectCatalog.json`, a copy that a frontend test keeps equal. After a change to `EFFECT_CATALOG`, write the copy again and commit it:

```bash
cd daw
UPDATE_EFFECT_CATALOG=1 pnpm vitest run src/effectCatalog.test.ts
```

## Protocol

- Transport: stdio. One JSON-RPC message per line, UTF-8. stdout carries protocol messages only. Logs go to stderr.
- Revisions: the `initialize` handshake of 2025-11-25 (and 2025-06-18, 2025-03-26, 2024-11-05), and the 2026-07-28 form, where each request carries its version in `_meta` and `server/discover` replaces the handshake.
- Methods: `initialize`, `notifications/initialized`, `server/discover`, `ping`, `tools/list`, `tools/call`.
- Requests run one at a time, in the order they arrive.
- The song language has a `print` function. On macOS and Linux, the server points stdout at stderr before it compiles anything, so a print lands in the log.

The code is `daw/src-tauri/src/mcp/`. The tests that drive the server through its stdin and stdout are `daw/src-tauri/tests/mcp_stdio.rs`. For the open song, they play the app with a fake page on the socket.

The link to the app is `daw/src-tauri/src/agent_link.rs`. One connection carries one request line and one answer line, both JSON. The app hands each call to the page as an `agent://request` event, and the page answers with the `agent_reply` command. The page's side is `daw/src/agentLink.ts`, tested in `daw/src/agentLink.app.test.tsx`.
