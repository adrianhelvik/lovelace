//! Reads the pads of a kit sound, `kit { C2: pad("Kick", kick()), … }`, so the
//! app and the MCP tools can show which pitch plays which sound.

use lovelace::ast::{Expr, Item, SynthBody};
use lovelace::Parser;
use serde::Serialize;

/// One pad of a kit, as written.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pad {
    /// The MIDI pitch a note plays the pad at.
    pub pitch: u8,
    /// The pitch as a note name, like "C2".
    pub note: String,
    /// The pad's name, when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The pad's sound, as written.
    pub sound: String,
    /// The pad's level in dB, when it is not 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level_db: Option<f64>,
    /// The pad's pan, when it is not centred.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pan: Option<f64>,
    /// The whole entry after the pitch, as written, like
    /// `pad("Kick", kick(0.72))`.
    #[serde(skip)]
    pub entry: String,
}

impl Pad {
    /// The words for the pad: its name, or its pitch when it has none.
    pub fn label(&self) -> String {
        self.name.clone().filter(|name| !name.trim().is_empty()).unwrap_or_else(|| self.note.clone())
    }
}

/// A kit with only the pad on `pitch` of the kit `expression`, as song text.
/// Its level and pan stay, the stages after the kit go. `None` when the
/// expression is not a kit or has no pad on `pitch`.
pub fn only_pad(expression: &str, pitch: u8) -> Option<String> {
    let pad = pads(expression)?.into_iter().find(|pad| pad.pitch == pitch)?;
    Some(format!("kit {{\n  {}: {},\n}}", pad.note, pad.entry))
}

/// Whether a sound's expression is a kit of sounds.
pub fn is_kit(expression: &str) -> bool {
    let text = expression.trim_start();
    text.strip_prefix("kit").is_some_and(|rest| rest.trim_start().starts_with('{'))
}

/// The pads of a kit sound, in pitch order. `None` when the expression is not
/// a kit or does not parse.
pub fn pads(expression: &str) -> Option<Vec<Pad>> {
    if !is_kit(expression) {
        return None;
    }
    let source = format!("synth kit_sound = {expression}");
    let parsed = Parser::parse(&source);
    let program = parsed.ast?;
    let body = program.items.iter().find_map(|item| match &item.node {
        Item::Synth(synth) => match &synth.body {
            SynthBody::Chain(expr) => Some(expr),
            SynthBody::Graph(_) => None,
        },
        _ => None,
    })?;
    // `kit { … } -> reverb()` is a kit with effects after it.
    let mut head = body;
    while let Expr::Binary { op: lovelace::ast::BinaryOp::Arrow, left, .. } = &head.node {
        head = left;
    }
    let Expr::Kit { pads } = &head.node else { return None };
    let slice = |span: lovelace::lexer::Span| source[span.start.offset..span.end.offset].to_string();
    let mut out: Vec<Pad> = pads
        .iter()
        .filter_map(|(pitch, value)| {
            let pitch = match &pitch.node {
                Expr::Integer(n) if (0..=127).contains(n) => *n as u8,
                other => crate::lace_import::pitch_to_midi(other)?,
            };
            let mut pad = Pad {
                pitch,
                note: lovelace::drums::pitch_name(pitch),
                name: None,
                sound: slice(value.span),
                level_db: None,
                pan: None,
                entry: slice(value.span),
            };
            if let Expr::Call { callee, args } = &value.node {
                if matches!(&callee.node, Expr::Ident(name) if name == "pad") {
                    let positional: Vec<_> = args.iter().filter(|a| a.name.is_none()).collect();
                    let named = |key: &str| args.iter().find(|a| a.name.as_ref().is_some_and(|n| n.node == key));
                    pad.name = positional.first().and_then(|a| match &a.value.node {
                        Expr::String(name) => Some(name.clone()),
                        _ => None,
                    });
                    pad.sound = positional.get(1).map(|a| slice(a.value.span)).unwrap_or_default();
                    pad.level_db = named("level").or(positional.get(2).copied()).and_then(|a| decibels(&a.value.node));
                    pad.pan = named("pan").or(positional.get(3).copied()).and_then(|a| number(&a.value.node));
                }
            }
            Some(pad)
        })
        .collect();
    out.sort_by_key(|pad| pad.pitch);
    Some(out)
}

fn number(expr: &Expr) -> Option<f64> {
    match expr {
        Expr::Integer(n) => Some(*n as f64),
        Expr::Float(f) => Some(*f),
        Expr::Unary { op: lovelace::ast::UnaryOp::Neg, operand } => number(&operand.node).map(|v| -v),
        Expr::Paren(inner) => number(&inner.node),
        _ => None,
    }
}

/// A level written as decibels (`-3db`) or as a linear gain (`0.5`), in dB.
fn decibels(expr: &Expr) -> Option<f64> {
    match expr {
        Expr::Decibel(db) => Some(*db),
        Expr::Unary { op: lovelace::ast::UnaryOp::Neg, operand } => match &operand.node {
            Expr::Decibel(db) => Some(-db),
            _ => None,
        },
        other => number(other).filter(|v| *v > 0.0).map(|v| 20.0 * v.log10()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_each_pad_with_its_pitch_name_and_sound() {
        let pads = pads(
            r#"kit {
  D2: pad("Snare", snare(0.58), level: -3db, pan: -0.2),
  C2: pad("Kick", kick(0.72)),
  42: hat(0.035),
} -> reverb(0.3)"#,
        )
        .expect("a kit");
        assert_eq!(pads.len(), 3);
        assert_eq!((pads[0].pitch, pads[0].note.as_str(), pads[0].name.as_deref()), (36, "C2", Some("Kick")));
        assert_eq!(pads[0].sound, "kick(0.72)");
        assert_eq!((pads[1].level_db, pads[1].pan), (Some(-3.0), Some(-0.2)));
        assert_eq!((pads[2].pitch, pads[2].name.as_deref(), pads[2].sound.as_str()), (42, None, "hat(0.035)"));
    }

    #[test]
    fn only_pad_keeps_one_pad_with_its_level_and_drops_the_stages_after_the_kit() {
        let kit = r#"kit {
  C2: pad("Kick", kick(0.72), level: -2db),
  D2: snare(0.58),
} -> reverb(0.3)"#;
        assert_eq!(only_pad(kit, 36).as_deref(), Some("kit {\n  C2: pad(\"Kick\", kick(0.72), level: -2db),\n}"));
        assert_eq!(only_pad(kit, 38).as_deref(), Some("kit {\n  D2: snare(0.58),\n}"));
        assert_eq!(only_pad(kit, 40), None);
        assert_eq!(only_pad("saw(@pitch)", 36), None);
    }

    #[test]
    fn another_sound_is_not_a_kit() {
        assert!(!is_kit("drum_kit()"));
        assert!(!is_kit("kick(0.7)"));
        assert_eq!(pads("saw(@pitch)"), None);
        assert!(is_kit("  kit {\n}"));
    }
}
