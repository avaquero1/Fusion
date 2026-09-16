// Fusion — multi-model brainstorm chat (panel → judge → synthesizer).
// Thin Tauri shell: all logic lives in the fusion-* crates.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod events;
mod state;

use tauri::Manager;

/// A release build has no console (`windows_subsystem = "windows"`), so a
/// startup failure written to stderr would look like double-clicking the icon
/// and nothing happening at all. Every fatal path ends here instead, in a
/// native dialog that names the cause.
fn fatal(message: &str) -> ! {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            MessageBoxW, MB_ICONERROR, MB_OK, MB_SETFOREGROUND,
        };
        let text: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
        let title: Vec<u16> = "Fusion couldn't start"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: both buffers are NUL-terminated and outlive the call.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
            );
        }
    }
    #[cfg(not(windows))]
    eprintln!("Fusion couldn't start: {}", message);
    std::process::exit(1);
}

/// The most likely reason a fresh Windows machine fails to launch is a missing
/// WebView2 runtime; say so, with the download link, instead of showing a raw
/// error string.
fn explain_startup_error(error: &str) -> String {
    if error.to_lowercase().contains("webview2") {
        format!(
            "{error}\n\nFusion needs the Microsoft Edge WebView2 runtime, which does not appear \
             to be installed on this PC.\n\nDownload it from:\n\
             https://developer.microsoft.com/microsoft-edge/webview2/\n\n\
             Install it, then start Fusion again."
        )
    } else {
        error.to_string()
    }
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // A second launch focuses the running window rather than starting
            // another process against the same database.
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .setup(|app| {
            let dir = app.path().app_data_dir().unwrap_or_else(|e| {
                fatal(&format!(
                    "Windows did not provide an application data folder.\n\n{e}"
                ))
            });
            let state = state::AppState::build(app.handle().clone(), &dir).unwrap_or_else(|e| {
                fatal(&format!(
                    "Fusion could not open its local database in:\n{}\n\n{e}\n\n\
                     Check that the folder is writable and not in use by another copy of Fusion.",
                    dir.display()
                ))
            });
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_conversations,
            commands::search_conversations,
            commands::create_conversation,
            commands::rename_conversation,
            commands::delete_conversation,
            commands::list_folders,
            commands::create_folder,
            commands::rename_folder,
            commands::delete_folder,
            commands::set_conversation_folder,
            commands::get_messages,
            commands::get_run,
            commands::get_config,
            commands::set_config,
            commands::list_workers,
            commands::set_secret,
            commands::clear_secret,
            commands::clear_all_secrets,
            commands::secret_status,
            commands::list_models,
            commands::readiness,
            commands::get_ui_state,
            commands::set_ui_state,
            commands::open_external,
            commands::test_worker,
            commands::send_message,
            commands::cancel_reply,
            commands::live_snapshot
        ])
        .run(tauri::generate_context!())
        .unwrap_or_else(|e| fatal(&explain_startup_error(&e.to_string())));
}
