//! The main window is created on demand and destroyed on close.
//!
//! GitSwitch mostly lives in the tray, and the tray works entirely from Rust.
//! Keeping a hidden webview around cost ~235 MB (WebKitWebProcess +
//! WebKitNetworkProcess) and ran the whole React app at every login for
//! nothing. So `tauri.conf.json` marks the window `"create": false`, it is
//! built from that config the first time it's needed, and closing it really
//! closes it — the process keeps running for the tray.

use tauri::{AppHandle, Manager, WebviewWindow, WebviewWindowBuilder};

pub const MAIN: &str = "main";

fn get_or_create(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    if let Some(window) = app.get_webview_window(MAIN) {
        return Ok(window);
    }
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == MAIN)
        .cloned()
        .ok_or_else(|| tauri::Error::WindowNotFound)?;
    WebviewWindowBuilder::from_config(app, &config)?.build()
}

/// Surface the main window, creating it if it doesn't exist yet.
pub fn show_main(app: &AppHandle) {
    let window = match get_or_create(app) {
        Ok(window) => window,
        Err(e) => {
            eprintln!("could not open main window: {e}");
            return;
        }
    };
    // Order matters on Windows: a window hidden via `hide()` keeps its
    // taskbar-skip / minimized state, so `show()` alone can restore it
    // off-screen or unfocused -> looks like "nothing happened". Clear
    // skip-taskbar, un-minimize, then force focus to surface it.
    let _ = window.set_skip_taskbar(false);
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
}
