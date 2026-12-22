//! Turns a shader body into a complete WGSL module and maps errors back.

use strok_core::shader::{ShaderArg, ShaderJob};

const PRELUDE: &str = include_str!("prelude.wgsl");
const ENTRY: &str = include_str!("entry.wgsl");

pub(super) struct Program {
    pub wgsl: String,
    /// Byte ranges of `wgsl` that hold the author's lines. Each one covers the
    /// whole body, with lines that belong to the other range left empty.
    author: [std::ops::Range<usize>; 2],
}

/// A body is written as statements, with helper functions beside them:
///
/// ```wgsl
/// fn ridge(x: f32) -> f32 { return 1.0 - abs(noise(vec2f(x, 0.0))); }
/// let h = ridge(uv.x * 4.0);
/// return vec4f(vec3f(h), 1.0);
/// ```
///
/// WGSL has no nested functions, so declarations move out to module scope and
/// the statements become the body of one function.
pub(super) fn assemble(job: &ShaderJob) -> Program {
    let mut declarations = String::new();
    let mut statements = String::new();
    let mut depth = 0_i32;
    let mut declaring = false;
    for line in job.body.lines() {
        if depth == 0 && !declaring {
            let first = line.split([' ', '<', '(']).next().unwrap_or("");
            declaring = matches!(first, "fn" | "struct" | "const" | "alias");
        }
        let (home, other) = if declaring {
            (&mut declarations, &mut statements)
        } else {
            (&mut statements, &mut declarations)
        };
        home.push_str(line);
        home.push('\n');
        other.push('\n');
        for c in line.chars() {
            match c {
                '{' | '(' | '[' => depth += 1,
                '}' | ')' | ']' => depth -= 1,
                _ => {}
            }
        }
        // A declaration ends with its closing brace or its semicolon.
        if declaring && depth <= 0 && line.trim_end().ends_with(['}', ';']) {
            declaring = false;
            depth = 0;
        }
    }

    let mut wgsl = String::from(PRELUDE);
    for (name, arg) in &job.args {
        let ty = match arg {
            ShaderArg::Number(_) => "f32",
            ShaderArg::Color(_) => "vec3f",
        };
        wgsl.push_str(&format!("var<private> {name}: {ty};\n"));
    }
    let first = wgsl.len()..wgsl.len() + declarations.len();
    wgsl.push_str(&declarations);
    wgsl.push_str("fn strok_paint() -> vec4f {\n");
    for (i, (name, arg)) in job.args.iter().enumerate() {
        let field = match arg {
            ShaderArg::Number(_) => "x",
            ShaderArg::Color(_) => "rgb",
        };
        wgsl.push_str(&format!("{name} = strok_input.params[{i}].{field};\n"));
    }
    let second = wgsl.len()..wgsl.len() + statements.len();
    wgsl.push_str(&statements);
    wgsl.push_str("}\n");
    wgsl.push_str(ENTRY);
    Program {
        wgsl,
        author: [first, second],
    }
}

/// Check a shader without a graphics device.
pub fn check(job: &ShaderJob) -> Result<(), String> {
    validate(job, &assemble(job))
}

pub(super) fn validate(job: &ShaderJob, program: &Program) -> Result<(), String> {
    let module = naga::front::wgsl::parse_str(&program.wgsl).map_err(|e| {
        let (offset, label) = match e.labels().next() {
            Some((span, label)) => (span.to_range().map(|r| r.start), label.to_string()),
            None => (None, String::new()),
        };
        report(job, program, offset, e.message(), &label)
    })?;
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::default(),
    )
    .validate(&module)
    .map_err(|e| {
        // The outer message only says which function is wrong. The innermost
        // cause says what is wrong with it.
        let mut cause: &dyn std::error::Error = e.as_inner();
        while let Some(next) = cause.source() {
            cause = next;
        }
        let message = cause.to_string();
        let mut offset = None;
        let mut label = String::new();
        for (span, text) in e.spans() {
            if let Some(range) = span.to_range() {
                offset = Some(range.start);
                label = text.clone();
            }
        }
        report(job, program, offset, &message, &label)
    })?;
    Ok(())
}

fn report(
    job: &ShaderJob,
    program: &Program,
    offset: Option<usize>,
    message: &str,
    label: &str,
) -> String {
    let mut out = format!("shader '{}': {message}", job.name);
    if !label.is_empty() && label != message {
        out.push_str(&format!(" ({label})"));
    }
    let Some(offset) = offset else { return out };
    let Some(range) = program.author.iter().find(|r| r.contains(&offset)) else {
        return out;
    };
    let before = &program.wgsl[range.start..offset];
    let index = before.matches('\n').count();
    let line = job.body.lines().nth(index).unwrap_or("");
    let column = before.len() - before.rfind('\n').map_or(0, |i| i + 1);
    let number = (job.first_line + index).to_string();
    let gutter = " ".repeat(number.len());
    let padding = " ".repeat(line.get(..column).map_or(0, |s| s.chars().count()));
    out.push_str(&format!(
        "\n {gutter} |\n {number} | {line}\n {gutter} | {padding}^"
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(body: &str) -> ShaderJob {
        ShaderJob {
            name: "test".into(),
            body: body.into(),
            first_line: 10,
            samples: 1,
            args: vec![
                ("wind".into(), ShaderArg::Number(0.5)),
                ("glow".into(), ShaderArg::Color("#ff8800".into())),
            ],
            time: 0.0,
            area: [0.0, 0.0, 10.0, 10.0],
            shape: [0.0, 0.0, 10.0, 10.0],
        }
    }

    #[test]
    fn helpers_constants_and_statements_mix_freely() {
        check(&job("\
const LAYERS = 3;
fn wave(x: f32) -> f32 {
  return sin(x * wind);
}
let h = wave(uv.x) + fbm(uv * 4.0, LAYERS);
fn lift(c: vec3f) -> vec3f { return c + 0.1; }
if (h > 0.5) {
  return vec4f(lift(glow), 1.0);
}
return vec4f(srgb(linear(glow)), smoothstep(0.0, 1.0, h));
"))
        .unwrap();
    }

    #[test]
    fn errors_point_at_the_line_in_the_document() {
        let in_statement = check(&job(
            "let a = 1.0;\nlet b = missing + a;\nreturn vec4f(b);\n",
        ));
        let message = in_statement.unwrap_err();
        assert!(message.contains(" 11 | let b = missing + a;"), "{message}");

        let in_helper = check(&job(
            "fn f() -> f32 {\n  return nope;\n}\nreturn vec4f(f());\n",
        ))
        .unwrap_err();
        assert!(in_helper.contains(" 11 |   return nope;"), "{in_helper}");
    }

    #[test]
    fn a_wrong_return_type_is_explained() {
        let message = check(&job("return vec3f(1.0);\n")).unwrap_err();
        assert!(message.contains("return vec3f(1.0)"), "{message}");
    }
}
