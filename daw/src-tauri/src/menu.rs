//! The native menu bar.
//!
//! The menu is described as plain data ([`Item`]) by [`menu_spec`], then built
//! into a Tauri menu by [`build_menu`]. A click on an app item emits
//! `menu://action` with the item's id, and a click on a recent project emits
//! `menu://open-recent` with its path. The frontend runs the same code as the
//! matching keyboard shortcut or button.
//!
//! Keyboard shortcuts reach the page before the menu: WKWebView hands a ⌘ key
//! to the page first, and passes it on to the menu only when the page did not
//! call `preventDefault`. A key without ⌘ is different. AppKit offers it to
//! the menu before the page sees it, so a menu item with such a shortcut would
//! take the key away from text fields. Every shortcut here therefore uses ⌘
//! (Ctrl outside macOS).
//!
//! Text fields need the system's own Undo, Cut, Copy and Paste. The frontend
//! reports when a text field has focus ([`menu_set_text_editing`]), and the
//! Edit menu switches between the native items and the app's items.

use std::sync::Mutex;

use tauri::menu::{
    AboutMetadata, IsMenuItem, Menu, MenuItem, MenuItemKind, PredefinedMenuItem, Submenu,
    HELP_SUBMENU_ID, WINDOW_SUBMENU_ID,
};
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::recents;

/// The Edit submenu's id, so it can be refilled when focus moves.
const EDIT_ID: &str = "edit";
/// The Open Recent submenu's id, so it can be refilled when the list changes.
const RECENT_ID: &str = "open-recent";
/// Prefix of a recent project's item id. The rest of the id is its path.
const RECENT_ITEM_PREFIX: &str = "open-recent:";

/// A system item that macOS or the webview carries out by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Native {
    About,
    Services,
    Hide,
    HideOthers,
    ShowAll,
    Quit,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Fullscreen,
    Minimize,
    Zoom,
    CloseWindow,
}

/// One entry of the menu bar, as data.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// An item the app carries out. A click emits `menu://action` with `id`.
    Action {
        id: String,
        label: String,
        accelerator: Option<&'static str>,
        enabled: bool,
    },
    Native(Native),
    Separator,
    Submenu {
        id: Option<&'static str>,
        label: String,
        items: Vec<Item>,
    },
}

fn action(id: &str, label: &str, accelerator: Option<&'static str>) -> Item {
    Item::Action {
        id: id.into(),
        label: label.into(),
        accelerator,
        enabled: true,
    }
}

fn disabled(id: &str, label: &str, accelerator: Option<&'static str>) -> Item {
    Item::Action {
        id: id.into(),
        label: label.into(),
        accelerator,
        enabled: false,
    }
}

fn submenu(id: Option<&'static str>, label: &str, items: Vec<Item>) -> Item {
    Item::Submenu {
        id,
        label: label.into(),
        items,
    }
}

/// The ids of every app item. The frontend handles exactly these.
pub const ACTIONS: &[&str] = &[
    "new",
    "open",
    "open-demo",
    "save",
    "save-as",
    "export-audio",
    "export-stems",
    "export-midi",
    "audio-settings",
    "undo",
    "redo",
    "cut",
    "copy",
    "paste",
    "duplicate",
    "delete",
    "select-all",
    "view-mixer",
    "view-patch",
    "view-mix-check",
    "view-sounds",
    "view-shortcuts",
    "view-source",
    "help-shortcuts",
];

/// The whole menu bar. `recents` are project paths, most recent first.
/// `text_editing` is true while a text field has focus.
pub fn menu_spec(app_name: &str, recents: &[String], text_editing: bool) -> Vec<Item> {
    let mac = cfg!(target_os = "macos");
    let mut bar = Vec::new();
    if mac {
        bar.push(submenu(
            None,
            app_name,
            vec![
                Item::Native(Native::About),
                Item::Separator,
                action("audio-settings", "Audio Settings…", None),
                Item::Separator,
                Item::Native(Native::Services),
                Item::Separator,
                Item::Native(Native::Hide),
                Item::Native(Native::HideOthers),
                Item::Native(Native::ShowAll),
                Item::Separator,
                Item::Native(Native::Quit),
            ],
        ));
    }
    let mut file = vec![
        action("new", "New", Some("CmdOrCtrl+N")),
        action("open", "Open…", Some("CmdOrCtrl+O")),
        submenu(Some(RECENT_ID), "Open Recent", recent_items(recents)),
        action("open-demo", "Open Demo Song", None),
        Item::Separator,
        action("save", "Save", Some("CmdOrCtrl+S")),
        action("save-as", "Save As…", Some("CmdOrCtrl+Shift+S")),
        Item::Separator,
        action("export-audio", "Export audio…", Some("CmdOrCtrl+B")),
        action("export-stems", "Export stems…", None),
        action("export-midi", "Export MIDI…", None),
    ];
    if !mac {
        file.push(Item::Separator);
        file.push(action("audio-settings", "Audio Settings…", None));
        file.push(Item::Separator);
        file.push(Item::Native(Native::Quit));
    }
    bar.push(submenu(None, "File", file));
    bar.push(submenu(Some(EDIT_ID), "Edit", edit_items(text_editing)));
    bar.push(submenu(
        None,
        "View",
        vec![
            action("view-mixer", "Mixer", None),
            action("view-patch", "Patch Canvas", None),
            action("view-mix-check", "Mix Check", None),
            action("view-sounds", "Sounds", None),
            action("view-source", "Source", Some("CmdOrCtrl+Shift+L")),
            Item::Separator,
            action("view-shortcuts", "Shortcuts", None),
            Item::Separator,
            Item::Native(Native::Fullscreen),
        ],
    ));
    bar.push(submenu(
        Some(WINDOW_SUBMENU_ID),
        "Window",
        vec![
            Item::Native(Native::Minimize),
            Item::Native(Native::Zoom),
            Item::Separator,
            Item::Native(Native::CloseWindow),
        ],
    ));
    let mut help = vec![action("help-shortcuts", "Keyboard shortcuts", None)];
    if !mac {
        help.push(Item::Separator);
        help.push(Item::Native(Native::About));
    }
    bar.push(submenu(Some(HELP_SUBMENU_ID), "Help", help));
    bar
}

/// The Edit menu. While a text field has focus, the system edits the text,
/// and the items that only act on the project are off.
pub fn edit_items(text_editing: bool) -> Vec<Item> {
    if text_editing {
        vec![
            Item::Native(Native::Undo),
            Item::Native(Native::Redo),
            Item::Separator,
            Item::Native(Native::Cut),
            Item::Native(Native::Copy),
            Item::Native(Native::Paste),
            disabled("duplicate", "Duplicate", Some("CmdOrCtrl+D")),
            disabled("delete", "Delete", None),
            Item::Separator,
            Item::Native(Native::SelectAll),
        ]
    } else {
        vec![
            action("undo", "Undo", Some("CmdOrCtrl+Z")),
            action("redo", "Redo", Some("CmdOrCtrl+Shift+Z")),
            Item::Separator,
            action("cut", "Cut", Some("CmdOrCtrl+X")),
            action("copy", "Copy", Some("CmdOrCtrl+C")),
            action("paste", "Paste", Some("CmdOrCtrl+V")),
            action("duplicate", "Duplicate", Some("CmdOrCtrl+D")),
            action("delete", "Delete", None),
            Item::Separator,
            action("select-all", "Select All", Some("CmdOrCtrl+A")),
        ]
    }
}

/// The Open Recent menu: one item per project, by file name.
pub fn recent_items(recents: &[String]) -> Vec<Item> {
    if recents.is_empty() {
        return vec![disabled("open-recent-none", "No recent projects", None)];
    }
    recents
        .iter()
        .map(|path| {
            let name = std::path::Path::new(path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.clone());
            action(&format!("{RECENT_ITEM_PREFIX}{path}"), &name, None)
        })
        .collect()
}

/// What a click on the item `id` tells the frontend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuEvent {
    Action(String),
    OpenRecent(String),
}

pub fn event_for(id: &str) -> Option<MenuEvent> {
    if let Some(path) = id.strip_prefix(RECENT_ITEM_PREFIX) {
        return Some(MenuEvent::OpenRecent(path.to_string()));
    }
    ACTIONS
        .contains(&id)
        .then(|| MenuEvent::Action(id.to_string()))
}

/// Emit the frontend event for a click on the item `id`.
pub fn handle_event<R: Runtime>(app: &AppHandle<R>, id: &str) {
    let result = match event_for(id) {
        Some(MenuEvent::Action(action)) => app.emit("menu://action", action),
        Some(MenuEvent::OpenRecent(path)) => app.emit("menu://open-recent", path),
        None => Ok(()),
    };
    if let Err(err) = result {
        eprintln!("menu event {id}: {err}");
    }
}

fn build_item<R: Runtime>(app: &AppHandle<R>, item: &Item) -> tauri::Result<MenuItemKind<R>> {
    Ok(match item {
        Item::Action {
            id,
            label,
            accelerator,
            enabled,
        } => MenuItemKind::MenuItem(MenuItem::with_id(
            app,
            id.as_str(),
            label,
            *enabled,
            *accelerator,
        )?),
        Item::Separator => MenuItemKind::Predefined(PredefinedMenuItem::separator(app)?),
        Item::Native(native) => MenuItemKind::Predefined(build_native(app, *native)?),
        Item::Submenu { id, label, items } => {
            let menu = match id {
                Some(id) => Submenu::with_id(app, *id, label, true)?,
                None => Submenu::new(app, label, true)?,
            };
            fill(app, &menu, items)?;
            MenuItemKind::Submenu(menu)
        }
    })
}

fn build_native<R: Runtime>(app: &AppHandle<R>, native: Native) -> tauri::Result<PredefinedMenuItem<R>> {
    match native {
        Native::About => {
            let info = app.package_info();
            let metadata = AboutMetadata {
                name: Some("Lovelace".into()),
                version: Some(info.version.to_string()),
                ..Default::default()
            };
            PredefinedMenuItem::about(app, Some("About Lovelace"), Some(metadata))
        }
        Native::Services => PredefinedMenuItem::services(app, None),
        Native::Hide => PredefinedMenuItem::hide(app, Some("Hide Lovelace")),
        Native::HideOthers => PredefinedMenuItem::hide_others(app, None),
        Native::ShowAll => PredefinedMenuItem::show_all(app, None),
        Native::Quit => PredefinedMenuItem::quit(app, Some("Quit Lovelace")),
        Native::Undo => PredefinedMenuItem::undo(app, None),
        Native::Redo => PredefinedMenuItem::redo(app, None),
        Native::Cut => PredefinedMenuItem::cut(app, None),
        Native::Copy => PredefinedMenuItem::copy(app, None),
        Native::Paste => PredefinedMenuItem::paste(app, None),
        Native::SelectAll => PredefinedMenuItem::select_all(app, None),
        Native::Fullscreen => PredefinedMenuItem::fullscreen(app, None),
        Native::Minimize => PredefinedMenuItem::minimize(app, None),
        Native::Zoom => PredefinedMenuItem::maximize(app, Some("Zoom")),
        Native::CloseWindow => PredefinedMenuItem::close_window(app, None),
    }
}

/// Replace the items of `menu` with `items`.
fn fill<R: Runtime>(app: &AppHandle<R>, menu: &Submenu<R>, items: &[Item]) -> tauri::Result<()> {
    for old in menu.items()? {
        menu.remove(&old as &dyn IsMenuItem<R>)?;
    }
    for item in items {
        menu.append(&build_item(app, item)? as &dyn IsMenuItem<R>)?;
    }
    Ok(())
}

/// Runs before `setup`, when the app's path resolver does not exist yet, so
/// Open Recent starts empty. `setup` fills it with `refresh_recents`.
pub fn build_menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let menu = Menu::new(app)?;
    for item in menu_spec("Lovelace", &[], false) {
        menu.append(&build_item(app, &item)? as &dyn IsMenuItem<R>)?;
    }
    Ok(menu)
}

/// Whether a text field has focus, as last reported by the frontend.
#[derive(Default)]
pub struct MenuState {
    text_editing: Mutex<bool>,
}

fn top_submenu<R: Runtime>(app: &AppHandle<R>, id: &str) -> Option<Submenu<R>> {
    app.menu()?.get(id)?.as_submenu().cloned()
}

/// Rebuild Open Recent from the stored list.
pub fn refresh_recents<R: Runtime>(app: &AppHandle<R>) {
    let recents = recents::load_paths(app);
    let Some(file) = app.menu().and_then(|menu| {
        menu.items().ok()?.into_iter().find_map(|item| {
            let submenu = item.as_submenu()?.clone();
            submenu.get(RECENT_ID).is_some().then_some(submenu)
        })
    }) else {
        return;
    };
    if let Some(recent) = file.get(RECENT_ID).and_then(|item| item.as_submenu().cloned()) {
        if let Err(err) = fill(app, &recent, &recent_items(&recents)) {
            eprintln!("menu: refresh recents: {err}");
        }
    }
}

/// The frontend reports whether a text field has focus. The Edit menu then
/// uses the native items for text, or the app's items for the project.
#[tauri::command]
pub fn menu_set_text_editing<R: Runtime>(
    app: AppHandle<R>,
    state: tauri::State<'_, MenuState>,
    editing: bool,
) -> Result<(), String> {
    {
        let mut current = state.text_editing.lock().map_err(|e| e.to_string())?;
        if *current == editing {
            return Ok(());
        }
        *current = editing;
    }
    let Some(edit) = top_submenu(&app, EDIT_ID) else {
        return Ok(());
    };
    fill(&app, &edit, &edit_items(editing)).map_err(|e| e.to_string())
}

/// Register the menu state. Call from `setup`.
pub fn manage<R: Runtime>(app: &AppHandle<R>) {
    app.manage(MenuState::default());
}

#[cfg(test)]
mod tests {
    use super::*;


    fn top(spec: &[Item], label: &str) -> Vec<Item> {
        spec.iter()
            .find_map(|item| match item {
                Item::Submenu { label: l, items, .. } if l == label => Some(items.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no {label} menu"))
    }

    fn labels(items: &[Item]) -> Vec<String> {
        items
            .iter()
            .map(|item| match item {
                Item::Action { label, .. } | Item::Submenu { label, .. } => label.clone(),
                Item::Native(native) => format!("{native:?}"),
                Item::Separator => "-".into(),
            })
            .collect()
    }

    fn walk(items: &[Item], out: &mut Vec<Item>) {
        for item in items {
            out.push(item.clone());
            if let Item::Submenu { items, .. } = item {
                walk(items, out);
            }
        }
    }

    fn all_items(text_editing: bool) -> Vec<Item> {
        let mut out = Vec::new();
        walk(
            &menu_spec("Lovelace", &["/songs/a.lvld".into()], text_editing),
            &mut out,
        );
        out
    }

    fn shortcut_of(items: &[Item], wanted: &str) -> Option<&'static str> {
        items.iter().find_map(|item| match item {
            Item::Action { id, accelerator, .. } if id == wanted => Some(accelerator.unwrap_or("")),
            _ => None,
        })
    }

    #[test]
    fn the_menu_bar_has_the_app_file_edit_view_window_and_help_menus() {
        let spec = menu_spec("Lovelace", &[], false);
        let mut expected = vec!["File", "Edit", "View", "Window", "Help"];
        if cfg!(target_os = "macos") {
            expected.insert(0, "Lovelace");
        }
        assert_eq!(labels(&spec), expected);
    }

    #[test]
    fn the_file_menu_lists_the_project_commands() {
        let file = top(&menu_spec("Lovelace", &[], false), "File");
        let mut expected = vec![
            "New",
            "Open…",
            "Open Recent",
            "Open Demo Song",
            "-",
            "Save",
            "Save As…",
            "-",
            "Export audio…",
            "Export stems…",
            "Export MIDI…",
        ];
        // Only macOS has an app menu. Elsewhere the Audio settings and Quit
        // close the File menu.
        if !cfg!(target_os = "macos") {
            expected.extend(["-", "Audio Settings…", "-", "Quit"]);
        }
        assert_eq!(labels(&file), expected);
    }

    #[test]
    fn shortcuts_match_the_ones_in_the_app() {
        let items = all_items(false);
        let expected = [
            ("new", "CmdOrCtrl+N"),
            ("open", "CmdOrCtrl+O"),
            ("save", "CmdOrCtrl+S"),
            ("save-as", "CmdOrCtrl+Shift+S"),
            ("export-audio", "CmdOrCtrl+B"),
            ("undo", "CmdOrCtrl+Z"),
            ("redo", "CmdOrCtrl+Shift+Z"),
            ("cut", "CmdOrCtrl+X"),
            ("copy", "CmdOrCtrl+C"),
            ("paste", "CmdOrCtrl+V"),
            ("duplicate", "CmdOrCtrl+D"),
            ("select-all", "CmdOrCtrl+A"),
            ("view-source", "CmdOrCtrl+Shift+L"),
        ];
        for (id, accelerator) in expected {
            assert_eq!(shortcut_of(&items, id), Some(accelerator), "{id}");
        }
    }

    #[test]
    fn every_shortcut_uses_command_so_text_fields_keep_their_keys() {
        for editing in [false, true] {
            for item in all_items(editing) {
                if let Item::Action {
                    id,
                    accelerator: Some(accelerator),
                    ..
                } = item
                {
                    assert!(
                        accelerator.starts_with("CmdOrCtrl+"),
                        "{id} uses {accelerator}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_edit_menu_lets_a_text_field_edit_its_own_text() {
        let text = edit_items(true);
        for native in [
            Native::Undo,
            Native::Redo,
            Native::Cut,
            Native::Copy,
            Native::Paste,
            Native::SelectAll,
        ] {
            assert!(text.contains(&Item::Native(native)), "{native:?}");
        }
        for id in ["duplicate", "delete"] {
            assert!(
                text.iter().any(|item| matches!(item,
                    Item::Action { id: i, enabled: false, .. } if i == id)),
                "{id} is off while typing"
            );
        }
    }

    #[test]
    fn the_edit_menu_acts_on_the_project_outside_text_fields() {
        let project = edit_items(false);
        assert!(!project.iter().any(|item| matches!(item, Item::Native(_))));
        for id in [
            "undo", "redo", "cut", "copy", "paste", "duplicate", "delete", "select-all",
        ] {
            assert!(
                project.iter().any(|item| matches!(item,
                    Item::Action { id: i, enabled: true, .. } if i == id)),
                "{id}"
            );
        }
    }

    #[test]
    fn every_app_item_reaches_the_frontend() {
        for editing in [false, true] {
            for item in all_items(editing) {
                if let Item::Action { id, enabled: true, .. } = item {
                    assert!(event_for(&id).is_some(), "{id} emits nothing");
                }
            }
        }
        assert_eq!(event_for("save"), Some(MenuEvent::Action("save".into())));
        assert_eq!(event_for("unknown"), None);
    }

    #[test]
    fn item_ids_are_unique() {
        let mut ids: Vec<String> = all_items(false)
            .into_iter()
            .filter_map(|item| match item {
                Item::Action { id, .. } => Some(id),
                _ => None,
            })
            .collect();
        let count = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), count);
    }

    #[test]
    fn open_recent_lists_projects_by_file_name_and_opens_their_path() {
        let items = recent_items(&["/songs/Night Drive.lvld".into(), "/old/demo.lvld".into()]);
        assert_eq!(labels(&items), ["Night Drive.lvld", "demo.lvld"]);
        let Item::Action { id, .. } = &items[0] else {
            panic!("not an item")
        };
        assert_eq!(
            event_for(id),
            Some(MenuEvent::OpenRecent("/songs/Night Drive.lvld".into()))
        );
    }

    #[test]
    fn open_recent_says_when_there_is_nothing_to_open() {
        let items = recent_items(&[]);
        assert_eq!(labels(&items), ["No recent projects"]);
        assert!(matches!(items[0], Item::Action { enabled: false, .. }));
    }
}
