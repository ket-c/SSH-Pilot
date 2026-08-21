use crate::{
    database::profiles::{delete_profile, list_profiles, upsert_profile},
    errors::Error,
    models::server::ServerProfile,
    AppState,
};
use tauri::State;

#[tauri::command]
pub async fn list_server_profiles(state: State<'_, AppState>) -> Result<Vec<ServerProfile>, Error> {
    list_profiles(&state.database).await
}

#[tauri::command]
pub async fn create_server_profile(profile: ServerProfile, state: State<'_, AppState>) -> Result<ServerProfile, Error> {
    validate_profile(&profile)?;
    upsert_profile(&state.database, &profile).await?;
    Ok(profile)
}

#[tauri::command]
pub async fn update_server_profile(profile: ServerProfile, state: State<'_, AppState>) -> Result<ServerProfile, Error> {
    validate_profile(&profile)?;
    upsert_profile(&state.database, &profile).await?;
    Ok(profile)
}

#[tauri::command]
pub async fn delete_server_profile(server_id: String, state: State<'_, AppState>) -> Result<(), Error> {
    delete_profile(&state.database, &server_id).await
}

#[tauri::command]
pub async fn pick_ssh_key() -> Result<Option<String>, Error> {
    Ok(rfd::AsyncFileDialog::new()
        .set_title("Select SSH private key")
        .pick_file()
        .await
        .map(|file| file.path().to_string_lossy().to_string()))
}

fn validate_profile(profile: &ServerProfile) -> Result<(), Error> {
    if profile.name.trim().is_empty() {
        return Err(Error::Validation("Tunnel name is required.".into()));
    }
    if profile.hostname.trim().is_empty() {
        return Err(Error::Validation("SSH host address is required.".into()));
    }
    if profile.username.trim().is_empty() {
        return Err(Error::Validation("SSH username is required.".into()));
    }
    if profile.port == 0 {
        return Err(Error::Validation("SSH port must be between 1 and 65535.".into()));
    }
    if matches!(profile.auth_method, crate::models::server::AuthMethod::PrivateKey) {
        let path = profile
            .private_key_path
            .as_deref()
            .filter(|path| !path.trim().is_empty())
            .ok_or_else(|| Error::Validation("Select a private key file.".into()))?;
        if !crate::ssh::client::expand_home(path).is_file() {
            return Err(Error::Validation(format!("Private key file does not exist: {path}")));
        }
    }
    Ok(())
}
