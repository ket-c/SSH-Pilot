use crate::{
    database::routing::{get_routing_profile, upsert_routing_profile},
    errors::Error,
    models::{logs::LogLevel, routing::RoutingProfile, server::RoutingMode},
    AppState,
};
use std::net::IpAddr;
use tauri::{Emitter, State};

#[tauri::command]
pub async fn get_routing_status(state: State<'_, AppState>) -> Result<RoutingProfile, Error> {
    if let Some(profile) = get_routing_profile(&state.database).await? {
        Ok(profile)
    } else {
        let profile = RoutingProfile::default_profile();
        upsert_routing_profile(&state.database, &profile).await?;
        Ok(profile)
    }
}

#[tauri::command]
pub async fn apply_routing_settings(
    profile: RoutingProfile,
    state: State<'_, AppState>,
    app: tauri::AppHandle,
) -> Result<RoutingProfile, Error> {
    validate_routing_profile(&profile)?;
    let applied = state.routing_manager.lock().await.apply(&profile).await?;
    upsert_routing_profile(&state.database, &applied).await?;
    state
        .logs
        .push(LogLevel::Info, "routing", "Routing settings saved");
    let _ = app.emit("routing://applied", &applied);
    Ok(applied)
}

fn validate_routing_profile(profile: &RoutingProfile) -> Result<(), Error> {
    for value in &profile.ips {
        validate_network(value, "IP address")?;
    }
    for value in &profile.subnets {
        validate_network(value, "subnet")?;
    }
    for value in &profile.exclusions {
        validate_network(value, "exclusion")?;
    }
    for domain in &profile.domains {
        validate_domain(domain)?;
    }

    let has_targets = match profile.mode {
        RoutingMode::All => true,
        RoutingMode::SelectedIps => !profile.ips.is_empty(),
        RoutingMode::SelectedSubnets => !profile.subnets.is_empty(),
        RoutingMode::SelectedDomains => !profile.domains.is_empty(),
        RoutingMode::Hybrid => {
            !profile.ips.is_empty() || !profile.subnets.is_empty() || !profile.domains.is_empty()
        }
    };
    if !has_targets {
        return Err(Error::Validation(
            "Add at least one target for the selected routing mode.".into(),
        ));
    }
    Ok(())
}

fn validate_network(value: &str, label: &str) -> Result<(), Error> {
    let value = value.trim();
    let (address, prefix) = match value.split_once('/') {
        Some((address, prefix)) => (address, Some(prefix)),
        None => (value, None),
    };
    let address = address
        .parse::<IpAddr>()
        .map_err(|_| Error::Validation(format!("Invalid {label}: {value}")))?;
    if let Some(prefix) = prefix {
        let prefix = prefix
            .parse::<u8>()
            .map_err(|_| Error::Validation(format!("Invalid {label}: {value}")))?;
        let maximum = if address.is_ipv4() { 32 } else { 128 };
        if prefix > maximum {
            return Err(Error::Validation(format!("Invalid {label}: {value}")));
        }
    }
    Ok(())
}

fn validate_domain(domain: &str) -> Result<(), Error> {
    let domain = domain.trim().trim_end_matches('.');
    let valid = !domain.is_empty()
        && domain.len() <= 253
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        });
    if valid {
        Ok(())
    } else {
        Err(Error::Validation(format!("Invalid domain: {domain}")))
    }
}
