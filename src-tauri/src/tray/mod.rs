//! System tray: a live menu of accounts (active one checked). Clicking one
//! switches identity with the same logic as the window, no UI needed.

use tauri::{
    menu::{CheckMenuItemBuilder, Menu, MenuItemBuilder},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Wry,
};

use crate::window::show_main;

/// Tray id, unique to this app. On Linux the tray library derives the
/// indicator id and the temp icon file (`$XDG_RUNTIME_DIR/tray-icon/tray-icon-<id>-N.png`)
/// from it, so a generic id like "main" collides with other Tauri apps: they
/// overwrite each other's icon file and show up as duplicate icons.
const TRAY_ID: &str = "gitswitch-tray";

const OPEN_ID: &str = "__open";
const QUIT_ID: &str = "__quit";
const NONE_ID: &str = "__none";
const UPDATE_ID: &str = "__update";

/// Settings-table key for the "show tray icon" preference. Stored in the DB
/// (not the webview's localStorage) because the tray is set up before, and
/// usually without, any window existing.
const TRAY_VISIBLE_KEY: &str = "show_tray_icon";

fn tray_visible_setting(app: &AppHandle) -> bool {
    crate::database::open(app)
        .ok()
        .and_then(|conn| crate::database::core::read_setting(&conn, TRAY_VISIBLE_KEY))
        .map(|v| v != "false")
        .unwrap_or(true)
}

fn build_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let (profiles, active) = crate::database::list_for_tray(app);
    let mut items = tauri::menu::MenuBuilder::new(app);

    if profiles.is_empty() {
        let empty = MenuItemBuilder::with_id(NONE_ID, "No accounts yet")
            .enabled(false)
            .build(app)?;
        items = items.item(&empty);
    } else {
        for (id, name) in &profiles {
            let entry = CheckMenuItemBuilder::with_id(id.clone(), name)
                .checked(active.as_deref() == Some(id.as_str()))
                .build(app)?;
            items = items.item(&entry);
        }
    }

    items = items.separator();
    if let Some(version) = crate::update::available() {
        let update = MenuItemBuilder::with_id(UPDATE_ID, format!("Update available (v{version})"))
            .build(app)?;
        items = items.item(&update);
    }

    let open = MenuItemBuilder::with_id(OPEN_ID, "Open GitSwitch").build(app)?;
    let quit = MenuItemBuilder::with_id(QUIT_ID, "Quit GitSwitch").build(app)?;
    items.item(&open).item(&quit).build()
}

fn on_menu_event(app: &AppHandle, id: &str) {
    match id {
        OPEN_ID | UPDATE_ID => show_main(app),
        QUIT_ID => app.exit(0),
        NONE_ID => {}
        profile_id => {
            // Switching runs git config + ~/.ssh/config writes (subprocess +
            // file I/O). Menu events fire on the main/event thread, so doing it
            // inline blocks the whole GTK loop while it runs -- and if a git/ssh
            // call ever stalls, the tray freezes for good (later clicks, even
            // Quit, never get processed). Hand it to a worker so the menu stays
            // live; `rebuild` and `emit` are both safe from another thread.
            let app = app.clone();
            let profile_id = profile_id.to_string();
            std::thread::spawn(move || {
                if crate::database::activate(&app, &profile_id).is_ok() {
                    let _ = app.emit("active-changed", profile_id);
                }
                rebuild(&app);
            });
        }
    }
}

/// Create the tray icon and its menu (called once at startup).
pub fn create(app: &AppHandle) -> tauri::Result<()> {
    // Never register twice: a lingering tray (hot-reload, or a still-running
    // prior instance) would otherwise trigger libayatana "already exported"
    // warnings on the StatusNotifierItem D-Bus path.
    if app.tray_by_id(TRAY_ID).is_some() {
        return Ok(());
    }

    let menu = build_menu(app)?;
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("GitSwitch")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| on_menu_event(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            // Debug builds log tray events, to tell whether Windows is even
            // emitting left-clicks (a known-flaky path when a menu is attached)
            // vs. the window failing to surface. Release builds stay quiet:
            // Move/Enter/Leave fire constantly while the pointer is over it.
            #[cfg(debug_assertions)]
            eprintln!("tray event: {event:?}");

            let surface = matches!(
                event,
                // Single left-click release: the primary "open" gesture.
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
                // Double-click is emitted as its own event on Windows and does
                // NOT come with a preceding usable Click on some versions, so
                // handle it explicitly as a fallback.
                | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            );

            if surface {
                show_main(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    let tray = builder.build(app)?;
    if !tray_visible_setting(app) {
        let _ = tray.set_visible(false);
    }
    Ok(())
}

#[tauri::command(async)]
pub fn get_tray_visible(app: AppHandle) -> bool {
    tray_visible_setting(&app)
}

#[tauri::command(async)]
pub fn set_tray_visible(app: AppHandle, visible: bool) -> Result<(), String> {
    let conn = crate::database::open(&app)?;
    crate::database::core::set_setting(&conn, TRAY_VISIBLE_KEY, if visible { "true" } else { "false" })?;
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        tray.set_visible(visible).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Rebuild the menu after accounts or the active selection change. Dispatched
/// to the main thread since some platforms require menu edits there.
pub fn rebuild(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(tray) = handle.tray_by_id(TRAY_ID) {
            if let Ok(menu) = build_menu(&handle) {
                let _ = tray.set_menu(Some(menu));
            }
            // set_menu makes libappindicator (Linux) re-register the tray item,
            // which drops the icon -> GNOME shows its "⋮" placeholder / a ghost
            // duplicate. Re-apply the icon so it survives every rebuild.
            if let Some(icon) = handle.default_window_icon().cloned() {
                let _ = tray.set_icon(Some(icon));
            }
            if !tray_visible_setting(&handle) {
                let _ = tray.set_visible(false);
            }
        }
    });
}
