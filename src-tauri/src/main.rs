#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cli;
mod database;
mod git;
mod guard;
mod host;
mod models;
mod paths;
mod provider;
mod ssh;
mod tray;
mod update;
mod utils;
mod window;

fn main() {
    let is_cli_invocation = cli::is_cli_invocation();
    let is_hidden_startup = cli::is_hidden_startup();
    let mut builder = tauri::Builder::default().plugin(tauri_plugin_cli::init());

    if !is_cli_invocation {
        builder = builder
            .plugin(tauri_plugin_process::init())
            .plugin(tauri_plugin_dialog::init());
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            window::show_main(app);
        }));
    }

    builder
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--hidden"]),
        ))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(move |app| {
            cli::dispatch(app);

            // Only the GUI reaches here (CLI subcommands exit inside dispatch).
            std::thread::spawn(|| {
                ssh::fs::purge_stale_staged(std::time::Duration::from_secs(60 * 60))
            });
            let guard_handle = app.handle().clone();
            std::thread::spawn(move || guard::refresh(&guard_handle));

            let handle = app.handle().clone();
            app.handle().run_on_main_thread(move || {
                if let Err(e) = tray::create(&handle) {
                    eprintln!("tray init failed: {e}");
                }

                if !is_hidden_startup {
                    window::show_main(&handle);
                }
            })?;
            update::start(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            host::get_host_info,
            git::git_config,
            guard::get_commit_guard,
            guard::set_commit_guard,
            ssh::keys::generate_ssh_key,
            ssh::keys::commit_key,
            ssh::open_ssh_folder,
            provider::sync_provider,
            database::providers::list_providers,
            database::providers::add_provider,
            database::profiles::add_profile,
            database::profiles::list_profiles,
            database::profiles::delete_profile,
            database::profiles::delete_all_profiles,
            database::profiles::refresh_profile,
            database::profiles::get_profile_defaults,
            database::profiles::reset_profile_defaults,
            database::profiles::update_profile_details,
            database::active::get_active_state,
            database::active::reconcile_active,
            database::active::activate_profile,
            database::active::activate_partial,
            tray::get_tray_visible,
            tray::set_tray_visible,
            update::get_update_ready,
            update::set_update_ready,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_app, event| {
            // Closing the window destroys it (freeing the webview); the app
            // keeps running in the tray. Only an explicit exit (Quit, updater
            // relaunch) carries an exit code and is allowed through.
            if let tauri::RunEvent::ExitRequested { code: None, api, .. } = event {
                api.prevent_exit();
            }
        });
}
