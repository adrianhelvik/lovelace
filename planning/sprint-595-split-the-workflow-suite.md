# Sprint 595 — Split the workflow suite

## The pain, in one sentence

`tests/daw_workflow.rs` was 10130 lines and 262 flat test fns with zero `mod`
blocks — the repo's worst churn×size by 2× (69 of the last 200 commits) — which
made it both hard to navigate and a standing merge-conflict magnet.

## Why now

This session opened by resolving a three-file merge conflict between two
machines. A file this hot and this large is where the next one happens: two
authors adding tests "somewhere in the flat list" collide by default. Sprint 594
made the suite fast (256s → 71s); this one makes it *editable*.

## What was already true

The structure existed in convention and had never been made real. The module doc
has claimed four categories of evidence since it was written, and the test names
follow them: `realworld_`/`composition_`, `stability_`, `timing_`, `feature_`.
The problem was category 2: **235 of 262 tests were `feature_*`**, a prefix that
classifies nothing.

## Tasks

1. **Split into modules.** `tests/daw_workflow/main.rs` (cargo's
   test-target-as-directory layout, so it stays ONE binary and one link) plus
   `common.rs` and 9 module files. `feature` subdivides by what each test
   actually exercises: lang, osc, filter, fx, pattern, routing.
2. **One owner for the scaffolding.** A `song()` / `song_at()` helper for the
   canonical one-synth/one-pattern/one-track shape.

## Done when

- All 262 tests survive as a **bijection** — every old name maps to exactly one
  new name, none lost, none invented. (Count alone is not sufficient evidence.)
- Zero compiler warnings.
- Targeted runs work: `cargo test --test daw_workflow feature::filter`.
- No test logic changed — only the redundant `feature_` prefix stripped.

## Results

| | Before | After |
|---|---|---|
| Files | 1 | 12 |
| Largest file | 10130 lines | 2611 (`feature/lang.rs`) |
| Total lines | 10130 | 9416 (−714) |
| `mod` blocks | 0 | 9 |
| Targeted run (`feature::filter`) | not possible | 10 tests, 0.07s |
| Tests | 262 | 262, verified bijective |

Module split: lang 68, fx 55, pattern 43, osc 34, routing 25, composition 17,
filter 10, timing 7, stability 3.

70 canonical source literals replaced by `song(…)`; `osc_test` and `filter_test`
rebuilt on top of it, so the scaffolding has one owner rather than three.
`render` now takes `impl AsRef<str>`, so a built `String` needs no `&` and every
existing call site was untouched.

## Reflection (honest)

- **The headline number was wrong and I should say so.** The survey reported
  "`synth S = sine(@pitch)` appears 235 times", which reads as 235 extractable
  duplicates. Only **70** matched the canonical template exactly. The 235 counted
  occurrences of one line; the six lines of scaffolding around it vary more than
  that implied — different track counts, named sections, extra declarations. I
  converted the 70 that were unambiguous rather than loosening the pattern to
  hit a number, because a regex that "mostly" matches a source literal produces
  a silently different test, and 262 green tests would not necessarily catch it.

- **Verifying by count would have been insufficient.** 262-before and 262-after
  is satisfied by any transformation that loses one test and duplicates another.
  I built an explicit old→new mapping and asserted it was a bijection against
  `cargo test -- --list` on both sides. That check is the only reason I believe
  this refactor.

- **The parse had to be proven lossless before it was trusted.** Splitting a 10k
  file by regex is exactly where a test quietly disappears, so the parser first
  reported *zero uncovered non-comment lines* across the whole file, and its
  test count (262) had to match cargo's independently. Only then did it write
  anything.

- **One real design choice:** submodules of an integration-test crate root
  resolve to `tests/<name>.rs`, not a subdirectory, so the first split failed to
  compile. The options were `#[path]` attributes or the `tests/daw_workflow/`
  directory layout with `main.rs`. Chose the directory layout: it is the
  idiomatic form, keeps one test binary (so no extra link time and targeted
  filters still work across all modules), and needs no attributes.

- **Not confident about: the module boundaries.** `lang` at 68 tests is doing a
  lot of work — it holds VM/language semantics (closures, upvalues, match, loops)
  which is arguably two concerns, and `rng_seed_determinism` and
  `synth_if_else_*` are judgement calls that could as easily sit elsewhere. The
  classifier had exactly one unclassified test (`transpose_curve_pitch_sweep`),
  which I put with the other curve tests in `routing`. If a later sprint finds
  itself repeatedly opening `lang.rs` to find one thing, split it again.

- **Deliberately not done:** the tests still each hand-roll their assertions on
  rms/peak. There is a case for assertion helpers (`assert_attenuates`,
  `assert_audible`), but that changes what failures *say*, and good failure
  messages are the reason these tests are useful. Left alone on purpose.
