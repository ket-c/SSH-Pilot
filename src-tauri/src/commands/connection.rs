use crate::{
    database::{
        profiles::list_profiles,
        routing::get_routing_profile,
        settings::list_settings,
    },
    errors::Error,
    models::{connection::ConnectionSnapshot, diagnostics::DiagnosticResult, logs::LogLevel},
    ssh::client::OpenSshClient,
    AppState,
};
use tauri::{Emitter, State};

#[tauri::command]
pub async fn connect_server(server_id: String, state: State<'_, AppState>, app: tauri::AppHandle) -> Result<ConnectionSnapshot, Error> {
    state.logs.push(LogLevel::Info, "connection", format!("Connect requested for {server_id}"));
    let profile = list_profiles(&state.database)
        .await?
        .into_iter()
        .find(|profile| profile.id == server_id)
        .ok_or_else(|| Error::NotFound(format!("Server profile '{server_id}' does not exist.")))?;

    let routing = get_routing_profile(&state.database)
        .await?
        .unwrap_or_else(crate::models::routing::RoutingProfile::default_profile);
    let settings = list_settings(&state.database).await?;
    let verification_services = settings
        .get("ipCheckServices")
        .and_then(|value| serde_json::from_str::<Vec<String>>(value).ok())
        .filter(|services| !services.is_empty())
        .unwrap_or_else(|| vec!["https://api.ipify.org".into()]);

    match state
        .tunnel_manager
        .lock()
        .await
        .connect(&profile, &routing, &verification_services, Some(app.clone()))
        .await
    {
        Ok(snapshot) => {
            let _ = app.emit("tunnel://status", &snapshot);
            Ok(snapshot)
        }
        Err(error) => {
            let app_error = crate::errors::AppError::from(error);
            state.logs.push(
                LogLevel::Error,
                "connection",
                format!(
                    "{} {}",
                    app_error.message,
                    app_error.details.clone().unwrap_or_default()
                ),
            );
            let _ = app.emit("tunnel://error", &app_error);
            Err(Error::Tunnel(
                app_error
                    .details
                    .unwrap_or_else(|| app_error.message),
            ))
        }
    }
}

#[tauri::command]
pub async fn disconnect_server(state: State<'_, AppState>, app: tauri::AppHandle) -> Result<ConnectionSnapshot, Error> {
    state.logs.push(LogLevel::Info, "connection", "Disconnect requested");
    let snapshot = state.tunnel_manager.lock().await.disconnect().await?;
    let _ = app.emit("tunnel://status", &snapshot);
    Ok(snapshot)
}

#[tauri::command]
pub async fn test_ssh_connection(server_id: String, state: State<'_, AppState>) -> Result<DiagnosticResult, Error> {
    let profile = list_profiles(&state.database)
        .await?
        .into_iter()
        .find(|profile| profile.id == server_id)
        .ok_or_else(|| Error::NotFound(format!("Server profile '{server_id}' does not exist.")))?;
    let result = OpenSshClient::test(&profile).await?;
    state.logs.push(
        if result.ok { LogLevel::Info } else { LogLevel::Error },
        "ssh-test",
        result.message.clone(),
    );
    Ok(result)
}

#[tauri::command]
pub async fn get_connection_status(state: State<'_, AppState>) -> Result<ConnectionSnapshot, Error> {
    state.tunnel_manager.lock().await.status().await
}
