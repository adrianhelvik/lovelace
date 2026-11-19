//! Tauri builds the menu before `setup` runs, when the path resolver that
//! locates the recents file is not managed yet. Building the app with the
//! menu must not need it.

fn main() {
    tauri::test::mock_builder()
        .menu(lovelace_daw_lib::menu::build_menu)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("the app builds with the menu");
    println!("menu_startup: the menu builds before setup runs");
}
