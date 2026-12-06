# Lovelace

Lovelace is a music programming language, audio synthesis engine, and digital
audio workstation (`.lace` source ↔ live DAW UI).

## Quick Start

```sh
cargo run --release -- examples/electronic/track.lace --render --output out.wav
cargo run --release -- analyze examples/electronic/track.lace
```

See [SPEC.md](SPEC.md) for the language specification and [PRODUCT.md](PRODUCT.md)
for the DAW overview.

## License

Licensed under [AGPL-3.0](LICENSE). Commercial licensing available on request.
