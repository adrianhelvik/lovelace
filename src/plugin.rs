//! Plugin / package introspection.
//!
//! Tier-1 Lovelace plugins are ordinary Lovelace packages: a `.lace` file that
//! declares `instrument`s and `effect`s and `export`s them by name. A host —
//! the DAW, an editor, a registry — needs to know *what* a package exposes and
//! *which parameters* each device takes so it can build a picker and
//! auto-generate parameter controls (knobs with sane ranges and defaults).
//!
//! This module answers that question by parsing a package's surface syntax and
//! reading the parameter declarations. It deliberately does **not** lower or
//! execute anything: introspection is a pure, side-effect-free read, cheap
//! enough to run over a whole plugin directory on startup.
//!
//! Parameter metadata is recovered straight from the language. An instrument
//! parameter `cutoff: 200..4000 = 1000` yields `min: 200`, `max: 4000`,
//! `default: 1000`; a literal default carrying a unit (`6db`, `440hz`, `50ms`)
//! also yields a `unit` hint the host can render next to the control.

use crate::lexer::{DurationUnit, FrequencyUnit};
use crate::parser::ast::{self, Expr, Item, TypeExpr};
use crate::parser::Parser;

/// Whether an exposed device is a sound source or a signal processor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    /// Declared with `instrument` — a note-driven sound source.
    Instrument,
    /// Declared with `effect` — a signal processor.
    Effect,
}

/// A single tunable parameter of a device.
///
/// Every field except `name` is best-effort: it is populated only when the
/// declaration expresses it as a numeric literal (or a range of them). A
/// string-union parameter such as `vowel: "a" | "o"`, for instance, carries a
/// name but no numeric bounds.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamSchema {
    /// Parameter name as written in the declaration.
    pub name: String,
    /// Default value, when the declaration provides a numeric-literal default.
    pub default: Option<f64>,
    /// Lower bound from a range constraint (`min..max`), when present.
    pub min: Option<f64>,
    /// Upper bound from a range constraint (`min..max`), when present.
    pub max: Option<f64>,
    /// Unit hint inferred from a literal (`hz`, `khz`, `db`, `ms`, `s`,
    /// `beats`, `bars`), when the constraint or default carries one.
    pub unit: Option<String>,
}

/// One instrument or effect a package exposes.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceSchema {
    /// Device name, used as the import identifier.
    pub name: String,
    /// Whether this is an instrument or an effect.
    pub kind: DeviceKind,
    /// Parameters in declaration order.
    pub params: Vec<ParamSchema>,
    /// Whether the package explicitly `export`s this device (its public API).
    pub exported: bool,
}

/// Everything a single package file exposes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PackageManifest {
    /// Every top-level instrument and effect, in declaration order.
    pub devices: Vec<DeviceSchema>,
}

impl PackageManifest {
    /// The package's public API: only the devices it `export`s.
    ///
    /// As a convenience for ad-hoc packages that declare devices without an
    /// explicit `export` block, this falls back to *all* devices when the
    /// package exports none.
    pub fn public_devices(&self) -> Vec<&DeviceSchema> {
        let exported: Vec<&DeviceSchema> = self.devices.iter().filter(|d| d.exported).collect();
        if exported.is_empty() {
            self.devices.iter().collect()
        } else {
            exported
        }
    }
}

/// Why introspection failed.
#[derive(Debug)]
pub enum InspectError {
    /// The package source did not parse.
    Parse(String),
}

impl std::fmt::Display for InspectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InspectError::Parse(s) => write!(f, "parse error: {}", s),
        }
    }
}

impl std::error::Error for InspectError {}

/// Parse a package's source and extract the instruments and effects it exposes.
///
/// This never executes the package; it only reads declarations. The returned
/// devices are in source order, each tagged with whether the package
/// `export`s it.
pub fn inspect_package(source: &str) -> Result<PackageManifest, InspectError> {
    let parsed = Parser::parse(source);
    if !parsed.errors.is_empty() {
        return Err(InspectError::Parse(
            parsed
                .errors
                .iter()
                .map(|e| format!("{}", e))
                .collect::<Vec<_>>()
                .join("; "),
        ));
    }
    let program = parsed
        .ast
        .ok_or_else(|| InspectError::Parse("empty program".to_string()))?;

    let exported = collect_exported_names(&program.items);

    let mut devices = Vec::new();
    for item in &program.items {
        match &item.node {
            Item::Instrument(decl) => {
                let name = decl.name.node.clone();
                devices.push(DeviceSchema {
                    exported: exported.contains(&name),
                    name,
                    kind: DeviceKind::Instrument,
                    params: decl.params.iter().map(instrument_param_schema).collect(),
                });
            }
            Item::Effect(decl) => {
                let name = decl.name.node.clone();
                devices.push(DeviceSchema {
                    exported: exported.contains(&name),
                    name,
                    kind: DeviceKind::Effect,
                    params: decl.params.iter().map(effect_param_schema).collect(),
                });
            }
            _ => {}
        }
    }

    Ok(PackageManifest { devices })
}

/// Names made public by `export instrument`/`export effect`/`export <name>`.
fn collect_exported_names(items: &[ast::Spanned<Item>]) -> Vec<String> {
    let mut names = Vec::new();
    for item in items {
        if let Item::Export(decl) = &item.node {
            for export_item in &decl.items {
                if let ast::ExportItem::Named { name, .. } = export_item {
                    names.push(name.node.clone());
                }
            }
        }
    }
    names
}

/// Build a parameter schema from an instrument parameter.
///
/// Instruments express bounds as a constraint expression (`cutoff: 200..4000`)
/// and an optional default (`= 1000`).
fn instrument_param_schema(param: &ast::InstrumentParam) -> ParamSchema {
    let mut schema = ParamSchema {
        name: param.name.node.clone(),
        default: None,
        min: None,
        max: None,
        unit: None,
    };

    if let Some(constraint) = &param.constraint {
        if let Some((start, end)) = range_bounds(&constraint.node) {
            schema.min = literal_value(start);
            schema.max = literal_value(end);
            schema.unit = literal_unit(start).or_else(|| literal_unit(end));
        }
    }
    if let Some(default) = &param.default {
        schema.default = literal_value(&default.node);
        schema.unit = schema.unit.or_else(|| literal_unit(&default.node));
    }

    schema
}

/// Build a parameter schema from an effect parameter.
///
/// Effects express bounds as a type annotation (`cutoff: 20..18000`) and an
/// optional default (`= 2000`).
fn effect_param_schema(param: &ast::Param) -> ParamSchema {
    let mut schema = ParamSchema {
        name: param.name.node.clone(),
        default: None,
        min: None,
        max: None,
        unit: None,
    };

    if let Some(ty) = &param.ty {
        if let TypeExpr::Range { start, end } = &ty.node {
            schema.min = literal_value(&start.node);
            schema.max = literal_value(&end.node);
            schema.unit = literal_unit(&start.node).or_else(|| literal_unit(&end.node));
        }
    }
    if let Some(default) = &param.default {
        schema.default = literal_value(&default.node);
        schema.unit = schema.unit.or_else(|| literal_unit(&default.node));
    }

    schema
}

/// Extract the `(start, end)` of a range constraint.
///
/// Lovelace parses `a..b` as a binary `Range`/`RangeInclusive` operator rather
/// than a dedicated range node in this position, so accept both spellings.
fn range_bounds(expr: &Expr) -> Option<(&Expr, &Expr)> {
    match expr {
        Expr::Range { start, end, .. } => Some((&start.node, &end.node)),
        Expr::Binary {
            op: ast::BinaryOp::Range | ast::BinaryOp::RangeInclusive,
            left,
            right,
        } => Some((&left.node, &right.node)),
        _ => None,
    }
}

/// Collapse a numeric-literal expression to an `f64`, following unary negation.
///
/// Returns `None` for anything that is not a plain numeric literal (identifiers,
/// calls, strings, …) — the host simply gets no bound for that field.
fn literal_value(expr: &Expr) -> Option<f64> {
    match expr {
        Expr::Integer(i) => Some(*i as f64),
        Expr::Float(f) => Some(*f),
        Expr::Frequency { value, unit } => Some(match unit {
            FrequencyUnit::Hz => *value,
            FrequencyUnit::Khz => *value * 1000.0,
        }),
        Expr::Duration { value, unit } => Some(match unit {
            // Normalise time units to milliseconds so a host comparing bounds
            // sees one consistent scale.
            DurationUnit::Ms => *value,
            DurationUnit::S => *value * 1000.0,
            DurationUnit::Beats | DurationUnit::Bars => *value,
        }),
        Expr::Decibel(db) => Some(*db),
        Expr::Ratio { num, denom } if *denom != 0 => Some(*num as f64 / *denom as f64),
        Expr::Unary {
            op: ast::UnaryOp::Neg,
            operand,
        } => literal_value(&operand.node).map(|v| -v),
        _ => None,
    }
}

/// Infer a display unit string from a literal that carries one.
fn literal_unit(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Frequency { unit, .. } => Some(
            match unit {
                FrequencyUnit::Hz => "hz",
                FrequencyUnit::Khz => "khz",
            }
            .to_string(),
        ),
        Expr::Duration { unit, .. } => Some(
            match unit {
                DurationUnit::Ms => "ms",
                DurationUnit::S => "s",
                DurationUnit::Beats => "beats",
                DurationUnit::Bars => "bars",
            }
            .to_string(),
        ),
        Expr::Decibel(_) => Some("db".to_string()),
        Expr::Unary {
            op: ast::UnaryOp::Neg,
            operand,
        } => literal_unit(&operand.node),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_exported_instrument_with_range_and_default() {
        let src = r#"
            instrument wobble(cutoff: 200..4000 = 1000) {
              out = saw(freq: @pitch) -> lpf(freq: cutoff)
            }
            export instrument wobble
        "#;
        let manifest = inspect_package(src).expect("should parse");
        assert_eq!(manifest.devices.len(), 1);
        let dev = &manifest.devices[0];
        assert_eq!(dev.name, "wobble");
        assert_eq!(dev.kind, DeviceKind::Instrument);
        assert!(dev.exported);

        assert_eq!(dev.params.len(), 1);
        let p = &dev.params[0];
        assert_eq!(p.name, "cutoff");
        assert_eq!(p.min, Some(200.0));
        assert_eq!(p.max, Some(4000.0));
        assert_eq!(p.default, Some(1000.0));
    }

    #[test]
    fn non_exported_device_is_marked_unexported() {
        let src = r#"
            instrument helper(x: 0..1 = 0.5) {
              out = sine(freq: @pitch)
            }
        "#;
        let manifest = inspect_package(src).expect("should parse");
        assert_eq!(manifest.devices.len(), 1);
        assert!(!manifest.devices[0].exported);
        // Fallback: with no explicit exports, public_devices() returns all.
        assert_eq!(manifest.public_devices().len(), 1);
    }

    #[test]
    fn infers_units_from_literals() {
        let src = r#"
            instrument bass(cutoff: 20hz..18khz = 800hz, gain: -24db..6db = 0db) {
              out = saw(freq: @pitch)
            }
            export instrument bass
        "#;
        let manifest = inspect_package(src).expect("should parse");
        let params = &manifest.devices[0].params;
        let cutoff = params.iter().find(|p| p.name == "cutoff").unwrap();
        assert_eq!(cutoff.min, Some(20.0));
        assert_eq!(cutoff.max, Some(18000.0)); // khz normalised to hz
        assert_eq!(cutoff.default, Some(800.0));
        assert_eq!(cutoff.unit.as_deref(), Some("hz"));

        let gain = params.iter().find(|p| p.name == "gain").unwrap();
        assert_eq!(gain.min, Some(-24.0));
        assert_eq!(gain.max, Some(6.0));
        assert_eq!(gain.unit.as_deref(), Some("db"));
    }

    #[test]
    fn public_devices_filters_to_exported_when_some_exist() {
        let src = r#"
            instrument helper(x = 1) { out = sine(freq: @pitch) }
            instrument lead(x = 1) { out = saw(freq: @pitch) }
            export instrument lead
        "#;
        let manifest = inspect_package(src).expect("should parse");
        assert_eq!(manifest.devices.len(), 2);
        let public = manifest.public_devices();
        assert_eq!(public.len(), 1);
        assert_eq!(public[0].name, "lead");
    }

    #[test]
    fn extracts_exported_effect_with_params() {
        let src = r#"
            effect warmth(drive: 0.0..1.0 = 0.3, mix: 0.0..1.0 = 0.5) = saturate(drive) -> lpf(freq: 8000)
            export effect warmth
        "#;
        let manifest = inspect_package(src).expect("should parse");
        assert_eq!(manifest.devices.len(), 1);
        let dev = &manifest.devices[0];
        assert_eq!(dev.name, "warmth");
        assert_eq!(dev.kind, DeviceKind::Effect);
        assert!(dev.exported);
        assert_eq!(dev.params.len(), 2);

        let drive = dev.params.iter().find(|p| p.name == "drive").unwrap();
        assert_eq!(drive.min, Some(0.0));
        assert_eq!(drive.max, Some(1.0));
        assert_eq!(drive.default, Some(0.3));
    }

    #[test]
    fn effect_param_with_unit_range_extracts_bounds() {
        // Guards parse_type handling of unit-bearing range bounds (`2000hz..`),
        // which only flows through the effect/fn param path.
        let src = r#"
            effect tone(cut: 2000hz..18000hz = 9000hz) = lpf(freq: cut)
            export effect tone
        "#;
        let manifest = inspect_package(src).expect("should parse");
        let p = &manifest.devices[0].params[0];
        assert_eq!(p.min, Some(2000.0));
        assert_eq!(p.max, Some(18000.0));
        assert_eq!(p.default, Some(9000.0));
        assert_eq!(p.unit.as_deref(), Some("hz"));
    }

    #[test]
    fn mixed_package_lists_instruments_and_effects() {
        let src = r#"
            instrument lead(cutoff: 200..4000 = 1200) { out = saw(freq: @pitch) }
            effect warmth(drive: 0.0..1.0 = 0.3) = saturate(drive)
            export instrument lead
            export effect warmth
        "#;
        let manifest = inspect_package(src).expect("should parse");
        assert_eq!(manifest.devices.len(), 2);
        assert_eq!(manifest.devices[0].kind, DeviceKind::Instrument);
        assert_eq!(manifest.devices[1].kind, DeviceKind::Effect);
        assert_eq!(manifest.public_devices().len(), 2);
    }

    #[test]
    fn parse_error_is_reported() {
        let src = "instrument broken( {{{ ";
        assert!(matches!(inspect_package(src), Err(InspectError::Parse(_))));
    }
}
