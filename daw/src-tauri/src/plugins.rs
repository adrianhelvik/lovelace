//! Plugin discovery for the DAW.
//!
//! Tier-1 plugins are Lovelace packages — `.lace` files in the plugins
//! directory that declare and `export` instruments/effects. This module scans
//! that directory and asks the runtime ([`lovelace::inspect_package`]) what each
//! file exposes, so the frontend can list devices and build parameter controls.
//!
//! It is read-only: it never renders or executes a package, just parses it.

use std::path::{Path, PathBuf};

use serde::Serialize;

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
}
