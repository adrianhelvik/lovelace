//! Deprecated: use `lovelace analyze` (engine) or `lovelace-daw analyze`
//! (a DAW project, rendered the way the app plays it). This binary runs the
//! same code as `lovelace analyze`.

fn main() {
    eprintln!("debug_analyze is deprecated. Use `lovelace analyze <song.lace | file.wav>` instead; it runs the same analysis.");
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(lovelace::analysis::cli::run(&args));
}
