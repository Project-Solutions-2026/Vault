// Vault: a desktop crypto wallet. Keys are made on this computer and never leave it.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod updates;
mod wallet;

use tauri::Manager;

/// Milliseconds since 1970, for timestamps in the wallet file.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[tauri::command]
fn app_version(app: tauri::AppHandle) -> String {
    app.package_info().version.to_string()
}

/// Opens a web page in the default browser. Only https links, and only from buttons in Vault.
#[tauri::command]
fn open_link(url: String) -> Result<(), String> {
    let ok = url.starts_with("https://")
        && url.len() < 2000
        && !url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\'' || c == '`');
    if !ok {
        return Err("Only web links can be opened.".into());
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", &url])
            .spawn()
            .map_err(|_| "Couldn't open your browser.".to_string())?;
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::process::Command::new("xdg-open")
            .arg(&url)
            .spawn()
            .map_err(|_| "Couldn't open your browser.".to_string())?;
    }
    Ok(())
}

fn main() {
    // Debug builds only: checks that can be run from the command line.
    #[cfg(debug_assertions)]
    {
        let args: Vec<String> = std::env::args().collect();
        match args.get(1).map(String::as_str) {
            Some("--wallet-chain-test") => return wallet::chain_sign_test(),
            Some("--wallet-sign-test") => return wallet::sign_test(),
            Some("--wallet-test") => return wallet::self_test(),
            Some("--wallet-scan-test") if args.len() > 3 => return wallet::scan_test(&args[2], &args[3]),
            _ => {}
        }
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            app_version,
            open_link,
            wallet::vault_status,
            wallet::vault_new_phrase,
            wallet::vault_create,
            wallet::vault_restore,
            wallet::vault_unlock,
            wallet::vault_lock,
            wallet::vault_change_password,
            wallet::vault_delete,
            wallet::vault_reveal,
            wallet::vault_export,
            wallet::vault_overview,
            wallet::vault_refresh,
            wallet::vault_coin,
            wallet::vault_receive,
            wallet::vault_save_file,
            wallet::vault_check_address,
            wallet::vault_scan_qr,
            wallet::vault_quote,
            wallet::vault_send,
            wallet::vault_settings,
            wallet::vault_set_server,
            wallet::vault_set_test,
            updates::updates_overview,
            updates::updates_check,
            updates::updates_install,
        ])
        .run(tauri::generate_context!())
        .expect("Vault failed to start");
}
