use std::env;
use std::fs;
use std::process;

use lovelace::lexer::{Lexer, TokenKind};
use lovelace::parser::Parser;
use lovelace::playback;
use lovelace::{render_file_to_samples, RenderConfig};

fn main() {
    let args: Vec<String> = env::args().collect();

    if args.len() < 2 {
        eprintln!("Usage: {} <file.lace> [--lex | --parse | --render <output.wav>]", args[0]);
        process::exit(1);
    }

    let path = &args[1];
    let mode = args.get(2).map(|s| s.as_str());

    match mode {
        Some("--lex") => {
            let source = read_source(path);
            lex_file(&source);
        }
        Some("--parse") => {
            let source = read_source(path);
            parse_file(&source);
        }
        Some("--render") => {
            let output = args.get(3).map(|s| s.as_str()).unwrap_or("output.wav");
            render_to_wav(path, output);
        }
        None => play_file(path),
        Some(flag) => {
            eprintln!("Unknown flag: {}. Use --lex, --parse, or --render", flag);
            process::exit(1);
        }
    }
}

fn read_source(path: &str) -> String {
    match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Error reading {}: {}", path, e);
            process::exit(1);
        }
    }
}

fn default_config() -> RenderConfig {
    RenderConfig {
        sample_rate: 44100.0,
        duration_seconds: 3.0,
        channels: 2,
    }
}

fn play_file(path: &str) {
    let config = default_config();
    let sample_rate = config.sample_rate as u32;
    let channels = config.channels as u16;

    let samples = match render_file_to_samples(path, &config) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Render error: {}", e);
            process::exit(1);
        }
    };

    if let Err(e) = playback::play_samples(&samples, sample_rate, channels) {
        eprintln!("Playback error: {}", e);
        process::exit(1);
    }
}

fn render_to_wav(path: &str, output_path: &str) {
    let config = default_config();
    match lovelace::render_file(path, output_path, config) {
        Ok(()) => println!("Rendered to {}", output_path),
        Err(e) => {
            eprintln!("Render error: {}", e);
            process::exit(1);
        }
    }
}

fn lex_file(source: &str) {
    let mut lexer = Lexer::new(source);

    loop {
        let token = lexer.next_token();
        let is_eof = matches!(token.kind, TokenKind::Eof);

        println!(
            "{:4}:{:<3} {:?}{}{}",
            token.span.start.line,
            token.span.start.column,
            token.kind,
            if token.preceded_by_whitespace { " [pre-ws]" } else { "" },
            if token.followed_by_whitespace { " [post-ws]" } else { "" },
        );

        if is_eof {
            break;
        }
    }
}

fn parse_file(source: &str) {
    let result = Parser::parse(source);

    if result.has_errors() {
        eprintln!("Parse errors:");
        for error in &result.errors {
            eprintln!("  {}", error);
        }
    }

    if let Some(ast) = result.ast {
        println!("Parsed {} items:", ast.items.len());
        for item in &ast.items {
            println!("  {:4}:{:<3} {:?}",
                item.span.start.line,
                item.span.start.column,
                item_summary(&item.node),
            );
        }
    }
}

fn item_summary(item: &lovelace::parser::ast::Item) -> String {
    use lovelace::parser::ast::Item;
    match item {
        Item::Const(c) => format!("const {}", c.name.node),
        Item::Let(l) => format!("let {}", l.name.node),
        Item::Var(v) => format!("var {}", v.name.node),
        Item::Ctx(c) => format!("ctx {}", c.name.node),
        Item::Fn(f) => format!("fn {}", f.name.node),
        Item::Type(t) => format!("type {}", t.name.node),
        Item::Synth(s) => format!("synth {}", s.name.node),
        Item::Instrument(i) => format!("instrument {}", i.name.node),
        Item::Effect(e) => format!("effect {}", e.name.node),
        Item::Pattern(p) => format!("pattern {}", p.name.node),
        Item::Drums(d) => format!("drums {}", d.name.node),
        Item::Track(t) => format!("track {}", t.name.node),
        Item::Section(s) => format!("section {}", s.name.node),
        Item::Song(s) => format!("song {}", s.name.node),
        Item::Piece(p) => format!("piece {}", p.name.node),
        Item::Audio(a) => format!("audio {}", a.name.node),
        Item::Sample(s) => format!("sample {}", s.name.node),
        Item::Duck(_) => "duck".to_string(),
        Item::Bus(b) => format!("bus {}", b.name.node),
        Item::Master(_) => "master".to_string(),
        Item::Import(i) => format!("import from \"{}\"", i.path.node),
        Item::Export(_) => "export".to_string(),
        Item::Expr(_) => "expr".to_string(),
        Item::Error => "error".to_string(),
    }
}
