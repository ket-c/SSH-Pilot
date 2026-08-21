mod commands;
mod database;
mod errors;
mod logs;
mod models;
mod platform;
mod routing;
mod ssh;
mod tunnel;

use commands::{
    connection::{connect_server, disconnect_server, get_connection_status, test_ssh_connection},
    diagnostics::{get_ip_country, get_public_ip, test_dns, test_endpoint},
    logs::{clear_logs, export_logs, get_logs},
    profiles::{create_server_profile, delete_server_profile, list_server_profiles, update_server_profile},
    routing::{apply_routing_settings, get_routing_status},
    settings::{get_settings, save_setting},
};
use database::sqlite::Database;
use logs::memory::LogBuffer;
use routing::manager::RoutingManager;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
    Emitter, Manager,
};
use tokio::sync::Mutex;
use tunnel::manager::TunnelManager;

pub struct AppState {
    pub database: Database,
    pub tunnel_manager: Arc<Mutex<TunnelManager>>,
    pub routing_manager: Arc<Mutex<RoutingManager>>,
    pub logs: LogBuffer,
    pub minimize_to_tray: Arc<AtomicBool>,
}

pub fn run_askpass_if_requested() -> bool {
    if std::env::var("SSHPILOT_ASKPASS_KIND")
        .ok()
        .is_none_or(|kind| kind != "sudo")
    {
        return false;
    }

    let prompt = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "[local sudo] Password: ".into());
    match prompt_for_password(&prompt) {
        Ok(password) => println!("{password}"),
        Err(_) => std::process::exit(1),
    }
    true
}

fn prompt_for_password(prompt: &str) -> Result<String, std::io::Error> {
    use std::process::Command;

    let script = format!(
        "try\nset response to text returned of (display dialog \"{}\" default answer \"\" with hidden answer buttons {{\"OK\", \"Cancel\"}} default button \"OK\" with title \"SSHPilot\")\nreturn response\non error number -128\nerror number -128\nend try",
        prompt.replace('\\', "\\\\").replace('"', "\\\"")
    );
    let output = Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .output()?;

    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        Err(std::io::Error::other("Password prompt was canceled or failed"))
    }
}

pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_log::Builder::new().build())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_shell::init())
        .setup(|app| {
            let app_handle = app.handle().clone();
            tauri::async_runtime::block_on(async move {
                let database = Database::open(&app_handle).await?;
                let settings = database::settings::list_settings(&database).await?;
                let minimize_to_tray = Arc::new(AtomicBool::new(
                    settings.get("minimizeToTray").is_some_and(|value| value == "true"),
                ));
                let logs = LogBuffer::seed();
                logs.attach_app(app_handle.clone());
                app_handle.manage(AppState {
                    database,
                    tunnel_manager: Arc::new(Mutex::new(TunnelManager::new(logs.clone()))),
                    routing_manager: Arc::new(Mutex::new(RoutingManager::new(logs.clone()))),
                    logs,
                    minimize_to_tray,
                });
                let manager = app_handle.state::<AppState>().tunnel_manager.clone();
                let monitor_app = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    loop {
                        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                        match manager.lock().await.maintain().await {
                            Ok(snapshot) => {
                                let _ = monitor_app.emit("tunnel://status", &snapshot);
                            }
                            Err(error) => {
                                let app_error = errors::AppError::from(error);
                                let _ = monitor_app.emit("tunnel://error", &app_error);
                            }
                        }
                    }
                });
                Ok::<(), Box<dyn std::error::Error>>(())
            })?;

            let show = MenuItem::with_id(app, "show", "Show SSHPilot", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;
            let mut tray = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("SSHPilot")
                .show_menu_on_left_click(true)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.set_focus();
                        }
                    }
                    "quit" => app.exit(0),
                    _ => {}
                });
            if let Some(icon) = app.default_window_icon().cloned() {
                tray = tray.icon(icon);
            }
            tray.build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<AppState>();
                if state.minimize_to_tray.load(Ordering::Relaxed) {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            connect_server,
            disconnect_server,
            test_ssh_connection,
            get_connection_status,
            list_server_profiles,
            create_server_profile,
            update_server_profile,
            delete_server_profile,
            commands::profiles::pick_ssh_key,
            get_public_ip,
            get_ip_country,
            test_dns,
            test_endpoint,
            get_routing_status,
            apply_routing_settings,
            get_logs,
            clear_logs,
            export_logs,
            get_settings,
            save_setting
        ])
        .build(tauri::generate_context!())
        .expect("failed to build SSHPilot");

    app.run(|app_handle, event| {
        if let tauri::RunEvent::ExitRequested { .. } = event {
            let state = app_handle.state::<AppState>();
            let _ = tauri::async_runtime::block_on(async {
                state.tunnel_manager.lock().await.disconnect().await
            });
        }
    });
}
