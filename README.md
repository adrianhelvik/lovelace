# Lovelace

Lovelace is a music programming language, audio synthesis engine, and digital
audio workstation (`.lace` source ↔ live DAW UI).

## Quick Start

Render [Paper Sun](examples/paper-sun/), a 36-bar instrumental with a
synchronized Strøk animation. The score synthesizes every sound.

```sh
cargo run --release -- examples/paper-sun/paper-sun.lace --render --full-song --output paper-sun.wav
cargo run --release -- analyze paper-sun.wav
```

See [SPEC.md](SPEC.md) for the language specification and [PRODUCT.md](PRODUCT.md)
for the DAW overview.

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

[Strøk](https://github.com/adhvfed/strok) accepts the same `--range` and
`--section` for a synchronized filmstrip or movie.

## License

Licensed under [AGPL-3.0](LICENSE). Commercial licensing available on request.
