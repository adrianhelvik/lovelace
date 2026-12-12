# Paper Sun

![A white and vermilion koi swimming toward the reflection of the sun between water lilies](cover.webp)

A koi follows the sun out of a lily pond. A second fish meets it during an
eclipse, and they find their way back together.

The [score](paper-sun.lace) opens with a struck tine and a plucked string.
Listen for the first four notes, C♯–A–G♯–E, an octave lower under the reed
at 0:30. The drums fall away at 0:50. When they return at 1:00, a bowed
countermelody rises above the two fish.

## Render

Run these commands from the Lovelace repository root. Every sound and shape
is defined in this directory. The WAV and the movie render independently.

```sh
cargo run --release -- examples/paper-sun/paper-sun.lace --render --full-song --output paper-sun.wav
```

In the desktop app, choose **Video → Open…** and select
[paper-sun.strok](paper-sun.strok). Press the play button below the picture
to hear the score. Select a shot to change its duration or transition.

The CLI uses the same [Strøk renderer](../../strok/strok-motion/) as the
desktop app. To render the film from the repository root, install FFmpeg
with H.264 and AAC support and run

```sh
cargo install --locked --root target/paper-sun --path strok/strok-cli
strok=target/paper-sun/bin/strok
film=examples/paper-sun/paper-sun.strok
"$strok" -f "$film" animate --width 1920 --crf 16 --out paper-sun.mp4
```

To check the composition quickly, render a contact sheet or a single frame
with the same score and instrument levels.

```sh
"$strok" -f "$film" animate --filmstrip 16 --columns 4 --width 360 --out sheet.png
"$strok" -f "$film" render --at 4.5s --width 1280 --out pond.png
```

## Work on the refrain

The reed enters at 30 seconds. Both tools count from bar zero, so
`12bars..16bars` selects the ten seconds from that entrance up to the
eclipse. Run these commands from the repository root after building Strøk
above.

Loop the reed and save the score to hear changes. Add a second
`--solo chime` to hear the two melodies against each other, or replace
`--solo reed` with `--mute reed` to hear the accompaniment.

```sh
cargo run --release -- examples/paper-sun/paper-sun.lace --range 12bars..16bars --solo reed --loop
```

To edit the flight over the waves, run the next command in a second
terminal. Try changing the tilt of the fish in [sky.strok](shots/sky.strok).
Strøk rebuilds the preview on save and reuses the score while you edit
the drawing. The movie always includes the full mix. The solo settings
apply to Lovelace playback only.

```sh
target/paper-sun/bin/strok -f examples/paper-sun/paper-sun.strok animate \
  --range 12bars..16bars --fps 12 --width 640 --watch --out refrain.mp4
```

For a quick sheet of poses, add `--filmstrip 6` and change the output to
`refrain.png`. Press Ctrl+C in each terminal to stop.

## How the music moves the picture

The [sequence](paper-sun.strok) reads the score directly. At 96 BPM and
48 fps, a beat lasts 30 frames. The first eight shots each span four bars.
The last holds the pond through the reverb tail.

| Sound | Motion |
| --- | --- |
| Beat | A wave travels from the [koi’s shoulder to its tail](art/koi.strok) with a longer delay and a wider swing at each joint. |
| Tine | The [sun’s glow](art/pond.strok) brightens and the [ring of pollen](shots/bloom.strok) expands. |
| Drums | Hits lift [foam above the waves](art/sky.strok) and send pulses through the [fish’s orbit](shots/orbit.strok). |
| Reed | The sun swells and [rays stretch across the sky](shots/rise.strok). |

Each shot has its own local clock, `$t`, and progress, `$p`. The score
supplies a continuous `$beat` and the `$stem_*` levels. Preview the sequence
to see those levels change. An isolated shot uses Strøk’s fallback clock
and silent stems.
