//! macOS menu bar: app menu (About/Hide/Quit), Edit (so Cmd+C/V/A work in
//! inputs), View (Command Palette → emits `menu://palette`), Window.
//!
//! The palette item deliberately has no accelerator: a menu key equivalent would
//! swallow Cmd+K before the webview's own shortcut handler sees it.

use tauri::menu::{AboutMetadata, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, Runtime};

pub const PALETTE_ID: &str = "palette";
pub const CLOSE_WINDOW_ID: &str = "close-window";
pub const EVENT_PALETTE: &str = "menu://palette";

pub fn build<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let pkg = app.package_info();
    let about = AboutMetadata {
        name: Some("PortLab".into()),
        version: Some(pkg.version.to_string()),
        copyright: Some("© PortLab contributors · MIT License".into()),
        website: Some("https://github.com/trungdoanhong/PortLab".into()),
        website_label: Some("github.com/trungdoanhong/PortLab".into()),
        ..Default::default()
    };

    let app_menu = Submenu::with_items(
        app,
        "PortLab",
        true,
        &[
            &PredefinedMenuItem::about(app, Some("About PortLab"), Some(about))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::services(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, None)?,
            &PredefinedMenuItem::hide_others(app, None)?,
            &PredefinedMenuItem::show_all(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::quit(app, None)?,
        ],
    )?;

    let edit_menu = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ],
    )?;

    let view_menu = Submenu::with_items(
        app,
        "View",
        true,
        &[
            &MenuItem::with_id(app, PALETTE_ID, "Command Palette…  ⌘K", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::fullscreen(app, None)?,
        ],
    )?;

    let window_menu = Submenu::with_items(
        app,
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(app, None)?,
            &PredefinedMenuItem::maximize(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            // Not the predefined item: its ⌘W would close the window instead of
            // letting the UI close the current session tab.
            &MenuItem::with_id(
                app,
                CLOSE_WINDOW_ID,
                "Close Window",
                true,
                Some("Shift+CmdOrCtrl+W"),
            )?,
        ],
    )?;

    Menu::with_items(app, &[&app_menu, &edit_menu, &view_menu, &window_menu])
}

pub fn handle<R: Runtime>(app: &AppHandle<R>, event: MenuEvent) {
    if event.id() == PALETTE_ID {
        if let Err(e) = app.emit(EVENT_PALETTE, ()) {
            tracing::warn!(error = %e, "failed to emit {EVENT_PALETTE}");
        }
    } else if event.id() == CLOSE_WINDOW_ID {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.close();
        }
    }
}
