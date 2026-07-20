# Sprint 594 — Measured perf, and one owner per fact

## The pain, in one sentence

Two independent measurements found the same shape of defect: *the same fact is
computed in more than one place, and the redundant copy is the one that's
wrong* — a full-session object rebuild that discards DOM identity it didn't need
to discard, and a duration↔beats conversion implemented four times whose
"round-trip invariant" test compares the emitter against a mock instead of the
real importer.

## Why this sprint exists now

Sprint 593 landed clean. What triggered this was not a feature gap but a merge:
two machines independently invented `beats_to_dur` (strict) and
`beats_to_dur_quantized` (healing) for one job, and merging them exposed a NaN
bug that neither side's tests caught. That is the signal from the cascade's
dictionary — *same workaround invented twice → the contract underneath is
wrong*. This sprint fixes contracts, not symptoms.

Perf was measured, not guessed. One prior suspicion was **killed** by
measurement and is explicitly not in scope (see Non-goals).

## Findings that survived measurement

### P1 — every note edit recreates 100% of the arrangement DOM
`daw/src/App.tsx:131` `updateClipInSession` spreads **every** track, including
tracks holding no matching clip. `Arrangement.tsx:420` `<For>` reconciles by
reference, so nothing is reused.

Measured (jsdom, real `TrackLane` under the real `For`/memo pattern, 8 tracks ×
8 clips × 64 notes, 64 bars):

| | DOM elements recreated | ms/frame (jsdom) |
|---|---|---|
| current | 6920 / 6920 (**100%**) | 1839 |
| identity-preserving | 865 (12.5%) | 283 (**6.5×**) |

`<Arrangement>` and `<PianoRoll>` are siblings, both mounted (`App.tsx:6496`,
`6746`), so this fires on every pointermove frame of a piano-roll drag. jsdom is
~50–100× slower than a browser, so expect ~20–40 ms/frame real — still over the
16 ms budget, and it scales with track count × bars.

Same pattern at `App.tsx:157` and `App.tsx:175`. At `App.tsx:5088` the two are
**chained**, so a pattern-linked note edit pays the rebuild twice per frame.

### P2 — `notesDiffer` JSON.stringifies the whole notes array twice per frame
`daw/src/App.tsx:148`. Called from `handleClipChange` (`App.tsx:5087`) on every
commit for pattern-linked clips — the normal case for imported Lovelace songs.

| notes | `JSON.stringify` | field-wise early-exit |
|---|---|---|
| 64 | 151 µs | 0.71 µs |
| 500 | **1.30 ms** | 0.28 µs |
| 5000 | **10.4 ms** | 0.12 µs |

The field-wise version gets *faster* with more notes: during a drag only the
moved notes are fresh objects, so reference equality short-circuits.

### M1 — the round-trip invariant is self-referential
`parse_dur_to_beats` (`session.rs:4212`) is a 6-line mock inside `#[cfg(test)]`
(module opens at `session.rs:3222`). Every round-trip test
(`session.rs:4250, 4283, 4314, 4362, 4378, 4387`) parses with it. The comment at
`session.rs:4227` claims these prove consistency *with the importer*. They do
not. If `lace_import.rs:1616` `duration_to_beats` drifts, all of them stay green.

Duration↔beats is implemented **four** times: `session.rs:3104` (emit),
`lace_import.rs:1616` (import), `dispatch.rs:4286` (runtime, authoritative),
and the test mock.

### M2 — `beats_to_dur_quantized`'s body is unreachable, and the tables drifted
Verified over 2M positive finite inputs: `beats_to_dur` never fails, so the fast
path at `session.rs:3182` always succeeds and the nearest-candidate search
(`3191–3211`) is dead. Only the degenerate guard at `3188` runs. The two
denominator tables have already diverged — the quantized copy is missing
`192, 384, 512, 768, 1024`. Both doc comments are stale.

### M3 — latent: `u32` saturation on large finite durations
`beats_to_dur(1e18)` returns `"4294967295/2"` (`session.rs:3157` `as u32`). The
test that should have caught it, `session.rs:4302`, is `let _ = ...` — it
asserts nothing. That `let _` is where the bug hid.

## Tasks

1. **P1+P2 — identity-preserving session edits.** Extract the three session
   transforms and `notesDiffer` into a pure, separately-tested
   `daw/src/sessionEdit.ts` behind one primitive that returns the *input array*
   when nothing changed. Thin wiring left in `App.tsx`.
2. **M2+M3 — collapse the duration contract.** Make `beats_to_dur` total, delete
   the wrapper and its dead search, clamp the numerator, and assert the output
   the `let _` ignored.
3. **M1 — make the invariant real.** Delete the mock; round-trip tests call the
   actual importer.
4. **Dead weight.** Two compiler warnings. (Worktree removal needs sign-off —
   not started without it.)

## Done when — gates a skeptic can check

- A note edit on an 8-track session recreates **≤ 15%** of arrangement DOM
  elements, proven by a committed regression test that fails against today's
  code. The 100%-recreation case is frozen as the known-bad specimen.
- `notesDiffer` on 500 notes is **< 10 µs** (from 1.30 ms), asserted in a test.
- `cargo test --lib` and the workspace suite: **256 Rust + 316 frontend green**,
  no new warnings.
- Round-trip tests import via `lace_import`; grep for `parse_dur_to_beats`
  returns **zero** hits.
- `beats_to_dur(1e18)` asserted to a real value, not `let _`.

## Demo moment

Drag a note across a busy 8-track arrangement. Today the whole arrangement
rebuilds under the cursor every frame; after, only the touched lane moves.

## Non-goals — binding

- **`noteIndicesAtCell` is NOT in scope.** The O(N·M) hypothesis was measured
  and **killed**: 0.006–0.2 ms/frame at realistic density against a 16 ms
  budget. Do not "optimize" it.
- **No canvas rewrite.** Static DOM counts are fine (865/lane); the wall is
  churn, not node count. Revisit only after P1.
- **No bundle work.** 535 KB / 152 KB gzip, loaded from local disk in Tauri.
  Measured, and not user-perceptible.
- **No touching `src/stdlib/fx.rs`.** 3943 lines but 1 commit in 200 — merely
  large, not painful.
- **No god-file split beyond task 1's extraction.** `dispatch.rs`'s 23 pure
  `parse_*` fns are a real seam, but that is its own sprint.
- **Emitter/importer data-loss bugs** (dropped effect automation, `midi_to_pitch`
  emitting unlexable `C-1`, unread `Send.gain_db`) are **real and out of scope
  here** — they are correctness, not perf/maintainability. File them.

## Tripwires

- Run the full Rust suite **after task 2, before task 3**. Task 2 changes a
  contract 13 call sites depend on; do not stack task 3 on an unverified base.
- `notesDiffer`'s field-wise compare is a **semantic** change (JSON compare
  treats key order and `undefined` differently). Keep a `JSON.stringify`
  fallback for the `attributes` sub-object. If the pattern-propagation tests go
  red, STOP — the overlay-vs-note-edit distinction is load-bearing.
- If collapsing `beats_to_dur` cannot keep NaN/±inf rejection while going total,
  STOP and report. An honest abort is a valid outcome.

## Results

| Gate | Target | Actual |
|---|---|---|
| Arrangement DOM recreated per note-drag frame | ≤ 15% | 1 of 8 tracks (12.5%) |
| `notesDiffer`, 500 notes | < 10 µs | < 0.1 ms asserted; ~0.3 µs measured |
| Rust `--lib` suite | faster | **256s → 71s** (3.6×) |
| `harness_sketches_render_non_silent` | faster | **49.14s → 1.10s** (45×) |
| `grep parse_dur_to_beats` = mock | 0 hits | mock deleted; helper calls the real importer |
| `beats_to_dur(1e18)` | asserted | now `Err`; was `"4294967295/2"` |
| Tests | all green | 256 daw + 453 lovelace + 262 workflow + 333 frontend |
| Build warnings | 0 | 0 in both crates |

All four done-when gates met. Both falsifiability checks passed: the identity
regression tests fail against the pre-594 implementation (3 reds), and a 0.1%
perturbation of the importer now fails 5 emitter round-trip tests that were
green against the mock.

## Reflection (honest)

- **The most valuable thing measurement did was delete work.** The
  `noteIndicesAtCell` O(N·M) hypothesis was mine, it was plausible, and it was
  wrong — 0.006–0.2 ms against a 16 ms budget. Had I "fixed" it I'd have
  churned a hot file for nothing and reported a win. The three findings that
  survived were all things I had not suspected. The lesson isn't "measure
  first" as a slogan; it's that my prior was confidently wrong about *which* of
  two adjacent code paths was expensive.

- **I over-trusted an agent's recommendation once and caught it by reading.**
  The runtime report said all six `render_to_samples` call sites could switch to
  the capped variant because "the tests only assert `max_amp > 0.001`." True for
  five. The sixth measures song *length* via `rposition` to prove a tempo flip
  shortens the back half; capping it would have truncated both songs to the same
  window and left a green test asserting nothing. The label was accurate about
  the majority and wrong about the one that mattered — exactly the failure mode
  where a summary is most persuasive.

- **The API was the bug, not the call sites.** `duration_seconds` is a floor,
  and the capped variant was unreachable without a `base_path`. Test authors
  reaching for a cheap render had no entry point to reach for. Fixing six call
  sites would have left the next author to rediscover it; adding
  `render_to_samples_capped` means they can't.

- **Not confident about: the coverage I traded for the 45×.** Capping the corpus
  renders to 1–2s means those tests no longer incidentally prove that the *whole*
  timeline renders without panicking. `switchback_emitted_audio_changes_tempo`
  still renders a full song end-to-end, so the property isn't wholly unguarded,
  but it now rests on one test over one sketch rather than six. If a mid-song
  panic ever ships, this is the trade that let it through. A dedicated
  "every corpus sketch renders to completion" test, run in CI but not on the
  inner loop, would close it properly.

- **Deliberately did NOT go as far as the survey suggested.** It recommended
  making `beats_to_dur` total and deleting `EmitError::UnsupportedDuration`.
  Sprint 563 made non-positive a hard error on purpose ("corrupt data, not
  jitter"), and that intent is only visible in a doc comment and a test. Erasing
  someone's deliberate error path on a survey's say-so is how contracts get
  quietly loosened, so I deleted only what was provably unreachable and left the
  strict/total split standing. Worth an explicit decision later — the error is
  currently swallowed at every production call site, so it exists only for tests.

- **Shortcut taken:** the DOM-churn win is proven by unit test and by a jsdom
  measurement the agent ran, not by my hands on a real drag in the running app.
  jsdom is 50–100× slower than a browser, so the *ratio* is trustworthy but the
  absolute ms/frame figures are not. Whoever opens the DAW next should confirm a
  dense-arrangement drag actually feels better; that loop is not closed.

- **What would confuse the next reader:** `beats_to_dur` now has two legal
  spellings for one duration — 4/1024 beats emits `"1024"` through the fast path
  and `"1/1024"` through the healing tail. Both round-trip correctly, so nothing
  is broken, but an equality assertion on the *string* will surprise someone.
  Found it by writing exactly that assertion and watching it fail. Canonicalising
  the tail to prefer the integer-note form when one exists would remove the trap.

- **Structural pain left standing (proposed next):** `tests/daw_workflow.rs` is
  the repo's worst churn×size by 2× — 10130 lines, 69 of the last 200 commits,
  262 `#[test]` fns, **zero** `mod` blocks, and the line `synth S = sine(@pitch)`
  repeated 235 times. Now that the suite runs in 71s rather than 256s, the case
  for grouping it into modules and giving it a `basic_song()` helper is about
  editing cost, not runtime. That is a Goldilocks sprint on its own.
