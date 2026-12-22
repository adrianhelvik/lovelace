//! Per-pixel paints and the finishing passes of a frame.
//!
//! A `shader` block holds a small WGSL program that computes one color per
//! pixel. `fill shader(sea, wind=0.4)` paints any shape, stroke, or text with
//! it, the same way a gradient does. A `finish` block lists the passes that
//! run over the whole rendered frame.
//!
//! This module owns the document model. The resolved SVG carries each program
//! with its evaluated arguments (see [`ShaderJob::to_href`]), so a frame is
//! still one self-contained string and every renderer entry point supports
//! shaders without extra plumbing. `strok-render` runs the programs.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::diagnostics::suggest;
use crate::error::{Result, StrokError};
use crate::types::fmt_num;

/// Prefix of the `<image href>` that carries an encoded [`ShaderJob`].
pub const SHADER_HREF: &str = "strok-shader:";
/// Id of the `<metadata>` element that carries an encoded [`FinishJob`].
pub const FINISH_ID: &str = "strok-finish";

/// The uniform block has room for this many parameters.
pub const MAX_PARAMS: usize = 32;

/// Names the runtime already defines inside a shader body.
const RESERVED: &[&str] = &[
    "uv", "pos", "size", "time", "frame", "samples", "hash", "hash3", "noise", "noise3", "fbm",
    "fbm3", "voronoi", "rotate", "linear", "srgb", "tonemap", "luma", "smin",
];

/// Lowercase words that WGSL keeps for itself and that read like parameters.
const WGSL_WORDS: &[&str] = &[
    "active",
    "alias",
    "as",
    "async",
    "become",
    "break",
    "case",
    "cast",
    "catch",
    "class",
    "common",
    "const",
    "continue",
    "continuing",
    "default",
    "delete",
    "demote",
    "diagnostic",
    "discard",
    "do",
    "else",
    "enable",
    "enum",
    "explicit",
    "export",
    "extends",
    "extern",
    "external",
    "false",
    "filter",
    "final",
    "finally",
    "fn",
    "for",
    "friend",
    "from",
    "get",
    "goto",
    "groupshared",
    "highp",
    "if",
    "impl",
    "implements",
    "import",
    "inline",
    "instanceof",
    "interface",
    "layout",
    "let",
    "loop",
    "lowp",
    "macro",
    "match",
    "mediump",
    "meta",
    "mod",
    "module",
    "move",
    "mut",
    "mutable",
    "namespace",
    "new",
    "nil",
    "noexcept",
    "noinline",
    "null",
    "of",
    "operator",
    "override",
    "package",
    "pass",
    "patch",
    "precise",
    "precision",
    "premerge",
    "private",
    "protected",
    "pub",
    "public",
    "readonly",
    "ref",
    "regardless",
    "register",
    "require",
    "requires",
    "resource",
    "return",
    "self",
    "set",
    "shared",
    "smooth",
    "snorm",
    "static",
    "std",
    "struct",
    "subroutine",
    "super",
    "switch",
    "target",
    "template",
    "this",
    "throw",
    "trait",
    "true",
    "try",
    "type",
    "typedef",
    "typename",
    "union",
    "unless",
    "unorm",
    "unsafe",
    "unsized",
    "use",
    "using",
    "var",
    "varying",
    "virtual",
    "volatile",
    "wgsl",
    "where",
    "while",
    "with",
    "writeonly",
    "yield",
];

/// An evaluated argument: a number or a color (`#rrggbb` or `$token`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ShaderArg {
    Number(f64),
    Color(String),
}

impl fmt::Display for ShaderArg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ShaderArg::Number(n) => write!(f, "{}", fmt_num(*n)),
            ShaderArg::Color(c) => write!(f, "{c}"),
        }
    }
}

/// A `shader` block: declared parameters with defaults, and a WGSL body.
#[derive(Debug, Clone)]
pub struct Shader {
    pub name: String,
    pub params: Vec<(String, ShaderArg)>,
    /// Colors averaged per pixel, spread across its area. Higher values smooth
    /// edges that the program draws itself.
    pub samples: u32,
    /// Body lines without the block's own indentation. Comments and blank
    /// source lines are kept as empty lines, so line `n` of the body is line
    /// `first_line + n` of the file.
    pub body: String,
    pub first_line: usize,
}

/// `first_line` only locates diagnostics, so it does not take part in the
/// `parse(emit(scene)) == scene` comparison. Neither do empty lines.
impl PartialEq for Shader {
    fn eq(&self, other: &Self) -> bool {
        let code = |s: &Shader| -> Vec<String> {
            s.body
                .lines()
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect()
        };
        self.name == other.name
            && self.params == other.params
            && self.samples == other.samples
            && code(self) == code(other)
    }
}

/// A use of a shader: `shader(sea, wind=0.4, glow=$ember)`.
#[derive(Debug, Clone, PartialEq)]
pub struct ShaderPaint {
    pub name: String,
    pub args: Vec<(String, ShaderArg)>,
}

impl fmt::Display for ShaderPaint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "shader({}", self.name)?;
        for (name, value) in &self.args {
            write!(f, ", {name}={value}")?;
        }
        write!(f, ")")
    }
}

/// One pass of a `finish` block, in the order it runs.
#[derive(Debug, Clone, PartialEq)]
pub enum FinishOp {
    /// Exposure time as a shutter angle. 360 degrees is one whole frame.
    Shutter {
        angle: f64,
        samples: u32,
    },
    /// Light spilling out of the bright areas. `radius` is in document units.
    Bloom {
        amount: f64,
        threshold: f64,
        radius: f64,
    },
    Grade {
        exposure: f64,
        contrast: f64,
        saturation: f64,
    },
    Vignette {
        amount: f64,
    },
    /// Film grain that changes every frame. `size` is in document units.
    Grain {
        amount: f64,
        size: f64,
    },
    /// A shader that reads the picture so far through `frame(uv)`.
    Shader(ShaderPaint),
}

impl fmt::Display for FinishOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let n = |v: &f64| fmt_num(*v);
        match self {
            FinishOp::Shutter { angle, samples } => {
                write!(f, "shutter {} samples={samples}", n(angle))
            }
            FinishOp::Bloom {
                amount,
                threshold,
                radius,
            } => write!(
                f,
                "bloom {} threshold={} radius={}",
                n(amount),
                n(threshold),
                n(radius)
            ),
            FinishOp::Grade {
                exposure,
                contrast,
                saturation,
            } => write!(
                f,
                "grade exposure={} contrast={} saturation={}",
                n(exposure),
                n(contrast),
                n(saturation)
            ),
            FinishOp::Vignette { amount } => write!(f, "vignette {}", n(amount)),
            FinishOp::Grain { amount, size } => write!(f, "grain {} size={}", n(amount), n(size)),
            FinishOp::Shader(paint) => write!(f, "{paint}"),
        }
    }
}

/// A shader with concrete arguments, ready to run over one rectangle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShaderJob {
    pub name: String,
    pub body: String,
    pub first_line: usize,
    pub samples: u32,
    pub args: Vec<(String, ShaderArg)>,
    pub time: f64,
    /// The painted rectangle in document units: x, y, width, height.
    pub area: [f64; 4],
    /// The shape's own box. `uv` runs from 0 to 1 across it.
    pub shape: [f64; 4],
}

/// The passes of a `finish` block, apart from `shutter`, which needs several
/// moments in time and is handled where frames are scheduled.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FinishJob {
    pub steps: Vec<FinishStep>,
    /// Seeds the grain. Every sub-exposure of a frame shares it.
    pub frame: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FinishStep {
    Bloom {
        amount: f64,
        threshold: f64,
        radius: f64,
    },
    Grade {
        exposure: f64,
        contrast: f64,
        saturation: f64,
    },
    Vignette {
        amount: f64,
    },
    Grain {
        amount: f64,
        size: f64,
    },
    Shader(ShaderJob),
}

impl ShaderJob {
    pub fn to_href(&self) -> String {
        format!("{SHADER_HREF}{}", encode(self))
    }

    pub fn from_href(href: &str) -> Option<Self> {
        decode(href.strip_prefix(SHADER_HREF)?)
    }
}

impl FinishJob {
    pub fn to_svg(&self) -> String {
        format!("<metadata id=\"{FINISH_ID}\">{}</metadata>\n", encode(self))
    }

    pub fn from_svg(svg: &str) -> Option<Self> {
        let open = format!("<metadata id=\"{FINISH_ID}\">");
        let start = svg.rfind(&open)? + open.len();
        let end = start + svg[start..].find('<')?;
        decode(&svg[start..end])
    }
}

/// Hex keeps the payload free of characters that XML or a URL would escape.
pub(crate) fn encode(value: &impl Serialize) -> String {
    use fmt::Write;
    let bytes = bincode::serialize(value).unwrap_or_default();
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub(crate) fn decode<T: serde::de::DeserializeOwned>(hex: &str) -> Option<T> {
    let digit = |b: u8| (b as char).to_digit(16);
    let bytes: Option<Vec<u8>> = hex
        .as_bytes()
        .chunks(2)
        .map(|pair| match pair {
            [hi, lo] => Some((digit(*hi)? * 16 + digit(*lo)?) as u8),
            _ => None,
        })
        .collect();
    bincode::deserialize(&bytes?).ok()
}

/// Parameter names become WGSL variables, so they follow its identifier rules.
pub fn validate_param(name: &str) -> Result<()> {
    let mut chars = name.chars();
    let valid = chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !valid {
        return Err(StrokError::ParseError(format!(
            "shader parameter '{name}' must start with a lowercase letter and use only letters, digits and _"
        )));
    }
    if RESERVED.contains(&name) {
        return Err(StrokError::ParseError(format!(
            "shader parameter '{name}' is already defined inside every shader — choose another name"
        )));
    }
    if WGSL_WORDS.contains(&name) {
        return Err(StrokError::ParseError(format!(
            "shader parameter '{name}' is a word WGSL keeps for itself — choose another name"
        )));
    }
    Ok(())
}

/// Find the shader a paint refers to and check each argument against its
/// declared parameters.
pub fn check_paint<'a>(paint: &ShaderPaint, shaders: &'a [Shader]) -> Result<&'a Shader> {
    let hint = |wanted: &str, known: &[&str]| match suggest(wanted, known) {
        Some(s) => format!(" (did you mean `{s}`?)"),
        None if known.is_empty() => String::new(),
        None => format!(" (known: {})", known.join(", ")),
    };
    let Some(shader) = shaders.iter().find(|s| s.name == paint.name) else {
        let known: Vec<&str> = shaders.iter().map(|s| s.name.as_str()).collect();
        return Err(StrokError::ParseError(format!(
            "unknown shader '{}'{}",
            paint.name,
            hint(&paint.name, &known)
        )));
    };
    for (name, value) in &paint.args {
        let Some((_, default)) = shader.params.iter().find(|(n, _)| n == name) else {
            let known: Vec<&str> = shader.params.iter().map(|(n, _)| n.as_str()).collect();
            return Err(StrokError::ParseError(format!(
                "shader '{}' has no parameter '{name}'{}",
                shader.name,
                hint(name, &known)
            )));
        };
        let (wants, matches) = match default {
            ShaderArg::Number(_) => ("a number", matches!(value, ShaderArg::Number(_))),
            ShaderArg::Color(_) => ("a color", matches!(value, ShaderArg::Color(_))),
        };
        if !matches {
            return Err(StrokError::ParseError(format!(
                "shader '{}' expects {wants} for '{name}', got '{value}'",
                shader.name
            )));
        }
    }
    Ok(shader)
}

impl Shader {
    /// Combine the declared defaults with the arguments of one use.
    pub fn job(
        &self,
        paint: &ShaderPaint,
        time: f64,
        area: [f64; 4],
        shape: [f64; 4],
    ) -> ShaderJob {
        let args = self
            .params
            .iter()
            .map(|(name, default)| {
                let given = paint.args.iter().rev().find(|(n, _)| n == name);
                (name.clone(), given.map_or(default, |(_, v)| v).clone())
            })
            .collect();
        ShaderJob {
            name: self.name.clone(),
            body: self.body.clone(),
            first_line: self.first_line,
            samples: self.samples,
            args,
            time,
            area,
            shape,
        }
    }
}
