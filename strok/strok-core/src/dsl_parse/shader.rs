//! `shader` and `finish` blocks, and the `shader(...)` paint.

use super::{eval_scalar_l, parse_err, split_layout_args, top_level_eq_pos, Line};
use crate::diagnostics::suggest;
use crate::error::{Result, StrokError};
use crate::expr::{Env, STEM};
use crate::shader::{validate_param, FinishOp, Shader, ShaderArg, ShaderPaint, MAX_PARAMS};
use crate::types::{validate_ident, Color};

/// `shader <name> [param=default …] [samples=N]` followed by a WGSL body.
pub(super) fn parse_shader_block(line: &Line, body: &[Line], env: &Env) -> Result<Shader> {
    let name = line
        .tokens
        .get(1)
        .ok_or_else(|| parse_err(line, "shader requires a name"))?;
    validate_ident(name).map_err(|e| parse_err(line, &format!("invalid shader name: {e}")))?;

    let mut samples = 1;
    let mut params: Vec<(String, ShaderArg)> = Vec::new();
    for token in &line.tokens[2..] {
        let Some((key, value)) = token.split_once('=') else {
            return Err(parse_err(
                line,
                &format!("unexpected '{token}' — shader parameters are written name=default"),
            ));
        };
        if key == "samples" {
            samples = match value.parse() {
                Ok(n) if (1..=64).contains(&n) => n,
                _ => {
                    return Err(parse_err(
                        line,
                        "samples must be a whole number from 1 to 64",
                    ))
                }
            };
            continue;
        }
        validate_param(key).map_err(|e| parse_err(line, &e.to_string()))?;
        if params.iter().any(|(n, _)| n == key) {
            return Err(parse_err(
                line,
                &format!("parameter '{key}' is declared twice"),
            ));
        }
        params.push((key.to_string(), parse_arg(line, value, env)?));
    }
    if params.len() > MAX_PARAMS {
        return Err(parse_err(
            line,
            &format!("a shader can have at most {MAX_PARAMS} parameters"),
        ));
    }
    let Some(first) = body.first() else {
        return Err(parse_err(
            line,
            "shader requires an indented body that returns a color (e.g. `return vec4f(uv, 0, 1);`)",
        ));
    };

    // Rebuild the source with its gaps, so a compiler error on line n of the
    // body can be reported as a line of this file.
    let indent = body.iter().map(|l| l.indent).min().unwrap_or(0);
    let mut source = String::new();
    let mut next = first.line_num;
    for l in body {
        while next < l.line_num {
            source.push('\n');
            next += 1;
        }
        source.push_str(l.raw.get(indent..).unwrap_or_else(|| l.raw.trim_start()));
        source.push('\n');
        next += 1;
    }
    Ok(Shader {
        name: name.clone(),
        params,
        samples,
        body: source,
        first_line: first.line_num,
    })
}

/// `shader(<name>[, param=value …])`
pub(super) fn parse_shader_paint(line: &Line, raw: &str, env: &Env) -> Result<ShaderPaint> {
    let inner = raw
        .strip_prefix("shader(")
        .and_then(|rest| rest.strip_suffix(')'))
        .ok_or_else(|| parse_err(line, "a shader paint is written shader(name, param=value)"))?;
    let mut parts = split_layout_args(inner).into_iter();
    let name = parts.next().unwrap_or_default().trim().to_string();
    if name.is_empty() || name.contains('=') {
        return Err(parse_err(line, "shader(...) starts with the shader's name"));
    }
    let mut args = Vec::new();
    for part in parts {
        let part = part.trim();
        let Some(eq) = top_level_eq_pos(part) else {
            return Err(parse_err(
                line,
                &format!("shader argument '{part}' needs a name (e.g. `wind={part}`)"),
            ));
        };
        let value = parse_arg(line, part[eq + 1..].trim(), env)?;
        args.push((part[..eq].trim().to_string(), value));
    }
    Ok(ShaderPaint { name, args })
}

/// A color literal, a color token, or a scalar expression. `$name` is a number
/// when a variable of that name exists, and a color token otherwise. A stem is
/// always a number, so `$stem_kick-1` is one less than it.
fn parse_arg(line: &Line, raw: &str, env: &Env) -> Result<ShaderArg> {
    let color_token = raw.strip_prefix('$').is_some_and(|name| {
        env.get(name).is_none()
            && !name.starts_with(STEM)
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    });
    if raw.starts_with('#') || color_token {
        let color = Color::parse(raw).map_err(|e| parse_err(line, &e.to_string()))?;
        return Ok(ShaderArg::Color(color.to_string()));
    }
    Ok(ShaderArg::Number(eval_scalar_l(line, raw, env)?))
}

const FINISH_PASSES: &[&str] = &["shutter", "bloom", "grade", "vignette", "grain", "shader"];

pub(super) fn parse_finish_block(line: &Line, body: &[Line], env: &Env) -> Result<Vec<FinishOp>> {
    if body.is_empty() {
        return Err(parse_err(
            line,
            "finish requires at least one pass: shutter, bloom, grade, vignette, grain or shader(...)",
        ));
    }
    body.iter().map(|l| parse_finish_pass(l, env)).collect()
}

fn parse_finish_pass(line: &Line, env: &Env) -> Result<FinishOp> {
    let keyword = line.tokens[0].as_str();
    if keyword.starts_with("shader(") {
        return parse_shader_paint(line, &line.tokens.join(" "), env).map(FinishOp::Shader);
    }
    let mut options = Options::read(line, env)?;
    let op = match keyword {
        "shutter" => {
            let angle = options.amount(180.0);
            let samples = options.take("samples", 8.0);
            if !(0.0..=360.0).contains(&angle) {
                return Err(parse_err(
                    line,
                    "a shutter angle is between 0 and 360 degrees",
                ));
            }
            if !(1.0..=64.0).contains(&samples) {
                return Err(parse_err(line, "shutter samples must be between 1 and 64"));
            }
            FinishOp::Shutter {
                angle,
                samples: samples.round() as u32,
            }
        }
        "bloom" => FinishOp::Bloom {
            amount: options.amount(0.5).max(0.0),
            threshold: options.take("threshold", 0.7).clamp(0.0, 1.0),
            radius: options.take("radius", 40.0).max(0.0),
        },
        "grade" => FinishOp::Grade {
            exposure: options.take("exposure", 0.0),
            contrast: options.take("contrast", 1.0).max(0.0),
            saturation: options.take("saturation", 1.0).max(0.0),
        },
        "vignette" => FinishOp::Vignette {
            amount: options.amount(0.3).clamp(0.0, 1.0),
        },
        "grain" => FinishOp::Grain {
            amount: options.amount(0.04).max(0.0),
            size: options.take("size", 1.5).max(0.1),
        },
        _ => {
            let mut d = line.diag(0, format!("unknown finish pass '{keyword}'"));
            if let Some(s) = suggest(keyword, FINISH_PASSES) {
                d = d.with_suggestion(s);
            }
            return Err(StrokError::ParseDiagnostics(vec![d]));
        }
    };
    options.finish(line)?;
    Ok(op)
}

/// One optional leading amount followed by `key=value` options.
struct Options {
    amount: Option<f64>,
    named: Vec<(String, f64)>,
    known: Vec<&'static str>,
}

impl Options {
    fn read(line: &Line, env: &Env) -> Result<Self> {
        // An expression may contain spaces, so a token without `=` continues
        // the value before it.
        let mut amount = String::new();
        let mut named: Vec<(String, String)> = Vec::new();
        for token in &line.tokens[1..] {
            match (top_level_eq_pos(token), named.last_mut()) {
                (Some(eq), _) => {
                    named.push((token[..eq].to_string(), token[eq + 1..].to_string()));
                }
                (None, Some((_, value))) => value.push_str(token),
                (None, None) => amount.push_str(token),
            }
        }
        Ok(Self {
            amount: if amount.is_empty() {
                None
            } else {
                Some(eval_scalar_l(line, &amount, env)?)
            },
            named: named
                .into_iter()
                .map(|(key, value)| Ok((key, eval_scalar_l(line, &value, env)?)))
                .collect::<Result<_>>()?,
            known: Vec::new(),
        })
    }

    fn amount(&mut self, default: f64) -> f64 {
        self.amount.take().unwrap_or(default)
    }

    fn take(&mut self, key: &'static str, default: f64) -> f64 {
        self.known.push(key);
        match self.named.iter().position(|(k, _)| k == key) {
            Some(i) => self.named.remove(i).1,
            None => default,
        }
    }

    /// Anything left over is a typo.
    fn finish(self, line: &Line) -> Result<()> {
        if self.amount.is_some() {
            return Err(parse_err(
                line,
                &format!("{} only accepts named options", line.tokens[0]),
            ));
        }
        if let Some((key, _)) = self.named.first() {
            let hint = match suggest(key, &self.known) {
                Some(s) => format!("did you mean `{s}=`?"),
                None if self.known.is_empty() => "it accepts only an amount".to_string(),
                None => format!("valid: {}=", self.known.join("=, ")),
            };
            return Err(parse_err(
                line,
                &format!("unknown option '{key}=' for {} — {hint}", line.tokens[0]),
            ));
        }
        Ok(())
    }
}
