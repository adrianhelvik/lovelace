# Sprint 585 (Goldilocks): `debug_analyze` — mix-truth song analysis CLI

## The pain (one sentence)
Agents (and humans) compose blind: the default song shipped audibly thin — mid-heavy (250–2k dominates by ~10 dB), bass-light (60–120 Hz at −12 dB rel.), essentially mono (side/mid −27.4 dB), quiet and unglued (RMS −20.4 dBFS, crest 15.8 dB) — and nothing in the toolchain could have said so before a human listened.

## Goal
A single CLI that renders a `.lace` song (or reads a WAV) and reports the measurements needed to judge mix quality — as human tables AND `--json` so agents can gate on it. Judgment, not just numbers: report deviation from a genre reference curve, not absolute band energies.

## Tasks (scope: exactly these, no more)
1. **Analysis core** (`src/analysis.rs`, unit-tested on synthetic signals):
   - Band energy (8 bands, sub→air) relative to total, and **deviation from a reference curve** (start with one built-in "electronic" target; pink-noise-slope fallback).
   - Loudness: integrated RMS dBFS (K-weighting optional/deferred — plain RMS is fine v1), peak, crest factor.
   - Stereo: side/mid ratio overall AND per band (bass width = mud flag, high width = sheen).
   - Time series at bar resolution: short-term RMS, spectral centroid, width → detects flatline arrangements.
2. **CLI** `scripts/debug_analyze.rs` (`cargo run --bin debug_analyze -- song.lace | file.wav [--json] [--section NAME]`):
   - `.lace` input renders via the existing render path; `--section` renders just that section (reuse section render machinery if present, else beat-range slice).
   - Human output: aligned table + one-line verdict flags ("BASS-LIGHT −8dB vs ref", "MONO", "FLAT ARRANGEMENT").
3. **Per-track/stem mode** (`--stems`): render each track solo (mute others via the existing model) and report per-track band profile + pairwise masking hint (band where two tracks' energy overlaps within X dB in 250–2k). Keep the masking heuristic simple and honest.
4. **Acceptance = catch the known-bad**: run on the current Copper Sunrise render; the tool MUST flag bass-light, mono, and low loudness without being told. Pin as an integration test using the checked-in default song source.

## Done when
- `cargo run --bin debug_analyze -- <copper sunrise .lace>` prints flags matching the numpy findings (±1 dB tolerances).
- `--json` schema stable and documented in the CLI `--help`.
- All suites green; committed to main.

## Non-goals
- No "goodness score". Flags catch bad; they don't certify good.
- No melodic/harmonic critique (that's a future model-layer tool, no DSP).
- No genre-reference library — ONE built-in curve.
