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

The movie uses [Strøk](https://github.com/adhvfed/strok/commit/a94dd87887ad9dfa390eede7707c382957e84d20)
with animated group scaling and Bézier handles, plus FFmpeg with H.264 and
AAC support. To build that exact version in a local directory and render
the film, run

```sh
cargo install --locked --root target/paper-sun --git https://github.com/adhvfed/strok \
  --rev a94dd87887ad9dfa390eede7707c382957e84d20 strok-cli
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
