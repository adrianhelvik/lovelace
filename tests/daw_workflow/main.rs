//! DAW workflow validation — proves Lovelace is correct enough for professional
//! digital composition.
//!
//! Four categories of evidence:
//!
//! 1. **Real-world composition rendering** — smoke-render every example in
//!    `examples/` that is syntactically valid.  Verifies that realistic,
//!    multi-section, multi-track songs compile and produce non-silent audio
//!    without panicking or clipping.
//!
//! 2. **Feature coverage** — one canonical test per synthesis primitive
//!    (oscillator, filter, envelope, effect).  Each test checks that the
//!    feature actually does something to the signal (changes amplitude,
//!    introduces spectral content, etc.) so a silently-broken node can't hide.
//!
//! 3. **Performance and stability** — render a complex multi-track piece for
//!    10 seconds and verify the output is non-silent throughout, never clips,
//!    and stays in a reasonable amplitude range (no unbounded growth).
//!
//! 4. **Timing accuracy** — verify that notes appear at the sample positions
//!    the scheduler predicts, not arbitrarily late.

// Split into modules in sprint 595: this file was 10130 lines and 262 flat
// test fns, the repo's worst churn x size (69 of 200 commits), which made it
// a standing merge-conflict magnet. Structure now matches the four categories
// the doc above already claimed.

mod common;
mod composition;
mod stability;
mod timing;
mod feature;
