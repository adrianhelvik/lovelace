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

## License

Licensed under [AGPL-3.0](LICENSE). Commercial licensing available on request.
