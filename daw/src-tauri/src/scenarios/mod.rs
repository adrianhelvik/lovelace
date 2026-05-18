//! Reusable seeded sessions for testing and reproducible manual QA.
//!
//! A `Scenario` is a deterministic builder that returns a fully-formed
//! [`Session`] plus a short human-readable description. The same scenario
//! feeds two consumers:
//!
//! 1. The integration test suite (`tests/scenarios_integration.rs`) asserts
//!    each scenario round-trips through `to_lace() → render_to_samples` to
//!    non-silent audio, and through `ProjectFile::save → load` bit-for-bit.
//!    This catches "the scenario builder went stale" the moment a field or
//!    emitter contract changes.
//!
//! 2. The manual-QA CLI (`bin/scenario.rs`) writes a scenario to a `.lvld`
//!    file the user can open in the DAW (`Cmd-O`) to reproduce a known state
//!    every time. Useful for "I'm trying to fix the mixer's solo-defeat icon
//!    — open the same arrangement every time so the test isn't flaky."
//!
//! Adapted from Plenora's scenarios pattern: the builder *is* the source of
//! truth; both the automated and manual paths consume it. Adding a scenario
//! is a single new submodule + a row in [`all`].

use crate::session::Session;

mod active_arrangement;
mod dense_piano_roll;
mod effect_rack_stress;

/// A seeded session plus enough metadata to surface it in lists and CLIs.
///
/// Scenarios are pure values — building one never touches disk or IPC, so
/// integration tests and the CLI both run them at full speed.
#[derive(Debug, Clone)]
pub struct Scenario {
    /// Short, machine-friendly identifier (matches the registry key in
    /// [`all`]). Use this in CLI args and test names.
    pub name: &'static str,
    /// One-line human summary — what the scenario contains and why it's
    /// useful. Shown by `scenario list`.
    pub description: &'static str,
    /// The fully-formed session, ready to render or save.
    pub session: Session,
}

/// Registry of every known scenario. Append-only — `tests/` and the CLI both
/// iterate this list. A scenario absent here is invisible to both consumers.
pub fn all() -> &'static [(&'static str, fn() -> Scenario)] {
    &[
        ("active-arrangement", active_arrangement::build),
        ("effect-rack-stress", effect_rack_stress::build),
        ("dense-piano-roll", dense_piano_roll::build),
    ]
}

/// Look up and build a scenario by name. Returns `None` if the name doesn't
/// match any registered scenario — the CLI surfaces this as a useful error
/// listing the known names.
pub fn build(name: &str) -> Option<Scenario> {
    all().iter().find(|(n, _)| *n == name).map(|(_, f)| f())
}

// Re-export the per-scenario id constants so tests can write
// `scenarios::active_arrangement::LEAD_TRACK_ID` without reaching into private
// submodules. Each scenario module exposes its canonical ids as `pub const`s
// so tests assert by name, not by index.
pub use active_arrangement as active_arrangement_ids;
pub use dense_piano_roll as dense_piano_roll_ids;
pub use effect_rack_stress as effect_rack_stress_ids;
