# Lovelace

Lovelace is a desktop studio for music and moving pictures. Write music in
[`.lace`](SPEC.md), draw and animate in [Strøk](strok/DSL_SPEC.md), or edit
both in the DAW. A project keeps the song and its picture together.

## Install

On a Mac, [Homebrew](https://brew.sh) builds the desktop app and the command line
tools from source.

```sh
brew install adhvfed/tap/lovelace   # the app, `lovelace` and `lovelace-daw`
brew install adhvfed/tap/strok      # `strok`, for drawings and films
```

## Quick Start

Render [Paper Sun](examples/paper-sun/), a 36-bar instrumental with a
synchronized Strøk animation. The score synthesizes every sound.

```sh
cargo run --release -- examples/paper-sun/paper-sun.lace --render --full-song --output paper-sun.wav
cargo run --release -- analyze paper-sun.wav
```

See [SPEC.md](SPEC.md) for the language specification and [PRODUCT.md](PRODUCT.md)
for the DAW overview.

## Write a voice

Give `speak` an IPA pronunciation or give `sing` a melody. A single voice can
[start talking, carry a word across three notes, then speak again](examples/voice/in-a-dream.wav).
Listen to the long vowels in [Can you hear me now?](examples/voice/can-you-hear-me.wav)
and edit the singers' [breath and vibrato](examples/voice/can-you-hear-me.lace).
Hear three voices enter one at a time in [A little longer](examples/voice/a-little-longer.wav).
Or listen to two people talk their way into a waltz in
[Just like that](examples/voice/just-like-that.wav) and open the
[score](examples/voice/just-like-that.lace) to change their delivery.
Use [phrases and gestures](examples/voice/phrases.md) to score a hum,
place consonants ahead of the beat or widen a note as it ends.
Ada in [Falling slow](examples/voice/falling-slow.wav) learned her
movements from a synthetic speaker. [Play her live](crates/voice/README.md): type
a sentence, then press a key to sing each syllable.
Listen to [Window](examples/voice/window.wav) for the synthetic voice,
then [edit the singer](examples/voice/window.lace) or try the same line
with the [optional local Kokoro pack](examples/voice/README.md#voices).
In [Under the ice](examples/voice/under-the-ice.wav), air pressure sets
two layers of vocal-fold tissue in motion. Open the
[score](examples/voice/under-the-ice.lace) to change the singer's
larynx, mouth and nasal passage. Both instruments run without a voice pack.
[The voice lab](docs/voice-physics.md) lets you compare a take with its
reference, inspect the harmonics and play the fitted movements in a new key.

## Edit a film

With Rust, pnpm and the Tauri desktop prerequisites installed, run

```sh
cd daw
pnpm install --frozen-lockfile
pnpm tauri dev
```

Select **Video** in the header. Drag the sun in *Afterlight* and switch to
**Source** to see its new coordinates. Choose **Open…** and select
[paper-sun.strok](examples/paper-sun/paper-sun.strok) to try a nine-shot
sequence with a score. The lower play button auditions the film. The main
transport plays the active DAW song. Install FFmpeg and ffprobe for movie
export and video clips.

For a picture with depth, render [Make it real](examples/make-it-real/). A flat page
turns out to stand on a table, and its shapes drop out of it as solid things.

See the [Video workspace guide](daw/VIDEO.md) for editing, file references,
export and agent access.

## Compose with an agent

Start the [local MCP server](docs/mcp.md) with `lovelace-daw mcp`. Ask the
agent for `composition_guide` to get a working [two-bar example](examples/first-cut/).
It can listen to WAV excerpts, inspect frames on particular beats, try a
revision in memory, and save music and picture together in a `.lvld` project.
Open that project in Lovelace to keep editing, or export an MP4 with `render_video`.

## Audition a passage

Loop the four bars where the reed enters *Paper Sun*. Save the score to hear
the edit on a loop boundary. A failed render leaves the previous take playing.
Press Ctrl+C to stop.

```sh
score=examples/paper-sun/paper-sun.lace
cargo run --release -- "$score" --range 12bars..16bars --solo reed --loop
```

Compare the same passage with the reed muted, or print a mix report for it.

```sh
cargo run --release -- "$score" --range 12bars..16bars --mute reed --render backing.wav
cargo run --release -- "$score" --range 12bars..16bars --render refrain.wav --analyze
```

- Positions start at zero, as in `bar(0)`. The end is exclusive. Mix units
  freely, for example `1500ms..6beats`. A bare number means seconds. Both
  ends follow the score's tempo map and opening meter.
- Use `--section verse` to hear the first occurrence of a named song section.
  Choose one of `--range`, `--section`, `--duration` and `--full-song`.
- Repeat `--solo` or `--mute` for multiple track or group identifiers.
  These filters narrow the score's existing mix. Mute wins when both match.
  Unrouted one-shot clips stay audible.
- The renderer processes earlier blocks to preserve held notes, delays and
  master effects, then stops at the end of the selection. A later passage
  can take longer to prepare. Loops replay the rendered samples until you
  save the main score file. Edits to imported files alone do not reload it.

[Strøk](strok/) accepts the same `--range` and
`--section` for a synchronized filmstrip or movie.

## License

Licensed under [AGPL-3.0](LICENSE). Commercial licensing available on request.
