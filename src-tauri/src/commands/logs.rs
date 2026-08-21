use crate::{errors::Error, models::logs::LogEntry, AppState};
use tauri::State;

#[tauri::command]
pub async fn get_logs(state: State<'_, AppState>) -> Result<Vec<LogEntry>, Error> {
    Ok(state.logs.list())
}

#[tauri::command]
pub async fn clear_logs(state: State<'_, AppState>) -> Result<(), Error> {
    state.logs.clear();
    Ok(())
}

#[tauri::command]
pub async fn export_logs(state: State<'_, AppState>) -> Result<String, Error> {
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_title("Export SSHPilot logs")
        .set_file_name("sshpilot-logs.json")
        .add_filter("JSON", &["json"])
        .save_file()
        .await
    else {
        return Ok(String::new());
    };
    let contents = serde_json::to_string_pretty(&state.logs.list())
        .map_err(|error| Error::Diagnostic(error.to_string()))?;
    std::fs::write(file.path(), contents).map_err(|error| Error::Diagnostic(error.to_string()))?;
    Ok(file.path().to_string_lossy().to_string())
}
