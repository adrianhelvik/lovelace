//! Plugin discovery for the DAW.
//!
//! Tier-1 plugins are Lovelace packages — `.lace` files in the plugins
//! directory that declare and `export` instruments/effects. This module scans
//! that directory and asks the runtime ([`lovelace::inspect_package`]) what each
//! file exposes, so the frontend can list devices and build parameter controls.
//!
//! It is read-only: it never renders or executes a package, just parses it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::session::{LaceImport, Session};

/// One tunable parameter of a plugin device. Mirrors [`lovelace::ParamSchema`]
/// in a serde-friendly shape for the frontend.
#[derive(Debug, Clone, Serialize)]
pub struct PluginParam {
    pub name: String,
    pub default: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub unit: Option<String>,
}

/// One instrument or effect a package exposes.
#[derive(Debug, Clone, Serialize)]
pub struct PluginDevice {
    pub name: String,
    /// `"instrument"` or `"effect"`.
    pub kind: String,
    pub params: Vec<PluginParam>,
    /// Import path the DAW emits to pull this device in — the package file stem
    /// relative to the plugins directory (e.g. `"bass"`). The session stores
    /// this on its imports list and the emitter writes
    /// `from "<import_path>" import { <name> }`.
    pub import_path: String,
}

/// A package file and the devices it exposes.
#[derive(Debug, Clone, Serialize)]
pub struct PluginPackage {
    /// File stem, e.g. `"bass"`.
    pub name: String,
    pub devices: Vec<PluginDevice>,
}

/// Where the DAW looks for plugin packages.
///
/// `LOVELACE_PLUGINS_DIR` overrides everything (used by tests and for future
/// user libraries). Otherwise the bundled repo `plugins/` directory, resolved
/// relative to this crate so it works regardless of the process working
/// directory under `cargo tauri dev`.
pub fn plugins_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("LOVELACE_PLUGINS_DIR") {
        return PathBuf::from(dir);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins")
}

/// Scan a directory for `.lace` plugin packages and extract their public
/// devices. Files that fail to read or parse are skipped (a broken plugin must
/// not take down the picker); packages with no public devices are omitted.
pub fn scan_plugins(dir: &Path) -> Vec<PluginPackage> {
    let mut packages = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return packages;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("lace") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()).map(str::to_string) else {
            continue;
        };
        let Ok(source) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(manifest) = lovelace::inspect_package(&source) else {
            continue;
        };

        let devices: Vec<PluginDevice> = manifest
            .public_devices()
            .into_iter()
            .map(|d| PluginDevice {
                name: d.name.clone(),
                kind: match d.kind {
                    lovelace::DeviceKind::Instrument => "instrument",
                    lovelace::DeviceKind::Effect => "effect",
                }
                .to_string(),
                params: d
                    .params
                    .iter()
                    .map(|p| PluginParam {
                        name: p.name.clone(),
                        default: p.default,
                        min: p.min,
                        max: p.max,
                        unit: p.unit.clone(),
                    })
                    .collect(),
                import_path: stem.clone(),
            })
            .collect();

        if !devices.is_empty() {
            packages.push(PluginPackage {
                name: stem,
                devices,
            });
        }
    }

    packages.sort_by(|a, b| a.name.cmp(&b.name));
    packages
}

/// List the plugin packages available to the DAW.
#[tauri::command]
pub fn list_plugins() -> Result<Vec<PluginPackage>, String> {
    Ok(scan_plugins(&plugins_dir()))
}

/// Whether `name` occurs in `haystack` as a whole identifier (not as a
/// substring of a longer name). Keeps a device called `sub` from matching
/// `subtle` inside an instrument expression.
fn references_identifier(haystack: &str, name: &str) -> bool {
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let bytes = haystack.as_bytes();
    let mut from = 0;
    while let Some(off) = haystack[from..].find(name) {
        let i = from + off;
        let before_ok = i == 0 || !is_ident(bytes[i - 1]);
        let end = i + name.len();
        let after_ok = end >= bytes.len() || !is_ident(bytes[end]);
        if before_ok && after_ok {
            return true;
        }
        from = i + 1;
    }
    false
}

/// Work out which plugin packages a session pulls in, by scanning its track
/// instruments and effect chains for names exported by packages in `dir`.
///
/// This is what makes plugins "just work": the frontend only has to set a
/// track's instrument to `round_bass(…)` or add an effect whose kind is a
/// plugin device — the imports are derived here at render time, so they always
/// match the actual content (and survive manual edits to the instrument
/// string) instead of being tracked imperatively and drifting out of sync.
pub fn resolve_imports(session: &Session, dir: &Path) -> Vec<LaceImport> {
    // (device name, owning package stem) for every public device on disk.
    let device_pkg: Vec<(String, String)> = scan_plugins(dir)
        .into_iter()
        .flat_map(|pkg| {
            pkg.devices
                .into_iter()
                .map(move |d| (d.name, pkg.name.clone()))
        })
        .collect();
    if device_pkg.is_empty() {
        return Vec::new();
    }

    // Instrument expressions are free-form text; effect kinds are exact device
    // names. Gather both so a device referenced either way is imported.
    let instruments: Vec<&str> = session.tracks.iter().map(|t| t.instrument.as_str()).chain(session.instruments.iter().map(|i| i.expression.as_str()))
        .collect();
    let effect_kinds: Vec<&str> = session
        .tracks
        .iter()
        .flat_map(|t| t.effects.iter())
        .chain(session.master_effects.iter())
        .map(|fx| fx.kind.as_str())
        .collect();

    // Group referenced device names by package, deduped, deterministic order.
    let mut by_pkg: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, pkg) in &device_pkg {
        let referenced = effect_kinds.iter().any(|k| k == name)
            || instruments.iter().any(|expr| references_identifier(expr, name));
        if referenced {
            let names = by_pkg.entry(pkg.clone()).or_default();
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
    }

    by_pkg
        .into_iter()
        .map(|(path, names)| LaceImport { path, names })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_the_bundled_repo_packs() {
        // The repo ships starter packs (bass.lace, fx.lace); the default
        // plugins_dir() should find them with their declared params.
        let packs = scan_plugins(&plugins_dir());
        let bass = packs
            .iter()
            .find(|p| p.name == "bass")
            .expect("bundled bass pack should be discovered");
        let round = bass
            .devices
            .iter()
            .find(|d| d.name == "round_bass")
            .expect("round_bass device");
        assert_eq!(round.kind, "instrument");
        assert_eq!(round.import_path, "bass");
        let cutoff = round
            .params
            .iter()
            .find(|p| p.name == "cutoff")
            .expect("cutoff param");
        assert_eq!(cutoff.min, Some(200.0));
        assert_eq!(cutoff.unit.as_deref(), Some("hz"));
    }

    #[test]
    fn missing_directory_yields_no_packages() {
        let packs = scan_plugins(Path::new("/no/such/plugins/dir"));
        assert!(packs.is_empty());
    }

    #[test]
    fn resolve_imports_finds_plugin_instrument_and_effect() {
        let mut session = crate::project::default_session();
        session.tracks[0].instrument = "round_bass(cutoff: 1500) -> warmth(0.4)".into();

        let imports = resolve_imports(&session, &plugins_dir());
        // round_bass lives in bass.lace, warmth in fx.lace.
        let bass = imports.iter().find(|i| i.path == "bass").expect("bass import");
        assert!(bass.names.contains(&"round_bass".to_string()));
        let fx = imports.iter().find(|i| i.path == "fx").expect("fx import");
        assert!(fx.names.contains(&"warmth".to_string()));
    }

    #[test]
    fn resolve_imports_ignores_builtins_and_substrings() {
        let mut session = crate::project::default_session();
        // `sub` is a real device; `subby` must not match it. Built-in `lpf`
        // is not a plugin, so it is never imported.
        session.tracks[0].instrument = "subby(@pitch) -> lpf(1000)".into();
        let imports = resolve_imports(&session, &plugins_dir());
        assert!(imports.is_empty(), "no plugin device is referenced: {imports:?}");
    }

    #[test]
    fn references_identifier_respects_word_boundaries() {
        assert!(references_identifier("round_bass(cutoff: 1)", "round_bass"));
        assert!(references_identifier("sub() -> lpf(1)", "sub"));
        assert!(!references_identifier("subtle(1)", "sub"));
        assert!(!references_identifier("my_sub(1)", "sub"));
    }
}
