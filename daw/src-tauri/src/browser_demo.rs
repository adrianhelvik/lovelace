//! The demo song for a plain browser, where the app has no backend to ask.
//! The page loads `daw/src/demoSession.json`, and the test below keeps that
//! file equal to [`crate::project::default_session`].
//!
//! After a change to the demo, rewrite the file with
//! `LOVELACE_WRITE_DEMO=1 cargo test -p lovelace-daw browser_demo`.

#[cfg(test)]
mod tests {
    use crate::project::default_session;

    const PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/demoSession.json");

    #[test]
    fn the_browser_demo_is_the_app_demo() {
        let demo = serde_json::to_string_pretty(&default_session()).expect("the demo as JSON") + "\n";
        if std::env::var_os("LOVELACE_WRITE_DEMO").is_some() {
            std::fs::write(PATH, &demo).expect("write the browser demo");
            return;
        }
        let file = std::fs::read_to_string(PATH).expect("read daw/src/demoSession.json");
        assert!(
            file == demo,
            "daw/src/demoSession.json is not the demo of project.rs. Rewrite it with \
             `LOVELACE_WRITE_DEMO=1 cargo test -p lovelace-daw browser_demo`."
        );
    }
}
