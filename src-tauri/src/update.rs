//! Background update checks, run from Rust so they keep working while the
//! window (and its webview) doesn't exist. A found update is surfaced as a tray
//! menu entry; the window's own updater UI does the download/install.

use std::sync::Mutex;
use std::time::Duration;
use tauri::AppHandle;
use tauri_plugin_updater::UpdaterExt;

// The app mostly lives in the tray, so a check on launch alone goes stale.
const RECHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
// Don't compete with login for network/CPU.
const FIRST_CHECK_DELAY: Duration = Duration::from_secs(60);

/// Newest version seen by a background check, if any.
static AVAILABLE: Mutex<Option<String>> = Mutex::new(None);
/// Version already downloaded + installed this session, waiting for a restart.
/// Lives here (not in the webview) so it survives the window being closed.
static READY: Mutex<Option<String>> = Mutex::new(None);

pub fn available() -> Option<String> {
    AVAILABLE.lock().ok().and_then(|v| v.clone())
}

pub fn start(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(FIRST_CHECK_DELAY);
        loop {
            if READY.lock().map(|r| r.is_none()).unwrap_or(true) {
                check_once(&app);
            }
            std::thread::sleep(RECHECK_INTERVAL);
        }
    });
}

fn check_once(app: &AppHandle) {
    let Ok(updater) = app.updater() else { return };
    let found = match tauri::async_runtime::block_on(updater.check()) {
        Ok(update) => update.map(|u| u.version),
        Err(e) => {
            eprintln!("background update check failed: {e}");
            return;
        }
    };
    let changed = match AVAILABLE.lock() {
        Ok(mut slot) if *slot != found => {
            *slot = found;
            true
        }
        _ => false,
    };
    if changed {
        crate::tray::rebuild(app);
    }
}

#[tauri::command]
pub fn get_update_ready() -> Option<String> {
    READY.lock().ok().and_then(|v| v.clone())
}

#[tauri::command]
pub fn set_update_ready(app: AppHandle, version: String) {
    if let Ok(mut ready) = READY.lock() {
        *ready = Some(version);
    }
    if let Ok(mut available) = AVAILABLE.lock() {
        *available = None;
    }
    crate::tray::rebuild(&app);
}
