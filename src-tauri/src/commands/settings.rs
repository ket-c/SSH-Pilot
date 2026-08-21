use std::collections::HashMap;

use crate::{
    database::settings::{list_settings, set_setting},
    errors::Error,
    AppState,
};
use tauri::State;

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> Result<HashMap<String, String>, Error> {
    list_settings(&state.database).await
}

#[tauri::command]
pub async fn save_setting(key: String, value: String, state: State<'_, AppState>) -> Result<(), Error> {
    const ALLOWED_SETTINGS: &[&str] = &[
        "autoLaunch",
        "minimizeToTray",
        "ipCheckServices",
    ];
    if !ALLOWED_SETTINGS.contains(&key.as_str()) {
        return Err(Error::Validation(format!("Unknown setting: {key}")));
    }
    if key == "autoLaunch" {
        let enabled = value == "true";
        crate::platform::set_auto_launch(enabled)
            .map_err(|error| Error::Diagnostic(format!("Could not update launch-at-login: {error}")))?;
    }
    if key == "minimizeToTray" {
        state
            .minimize_to_tray
            .store(value == "true", std::sync::atomic::Ordering::Relaxed);
    }
    set_setting(&state.database, &key, &value).await
}
