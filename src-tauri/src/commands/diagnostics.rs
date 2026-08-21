use crate::{
    database::settings::list_settings,
    errors::Error,
    models::{diagnostics::DiagnosticResult, logs::LogLevel},
    AppState,
};
use tauri::State;
use std::net::IpAddr;
use tokio::time::Instant;

#[tauri::command]
pub async fn get_public_ip(state: State<'_, AppState>) -> Result<String, Error> {
    let settings = list_settings(&state.database).await?;
    let services = settings
        .get("ipCheckServices")
        .and_then(|value| serde_json::from_str::<Vec<String>>(value).ok())
        .filter(|services| !services.is_empty())
        .unwrap_or_else(|| vec!["https://api.ipify.org".into()]);
    let ip = fetch_public_ip(&services).await?;
    state.logs.push(LogLevel::Info, "diagnostic", format!("Public IP check returned {ip}"));
    Ok(ip)
}

#[tauri::command]
pub async fn get_ip_country(ip: String, state: State<'_, AppState>) -> Result<Option<String>, Error> {
    let ip = ip.trim();
    if ip.is_empty() || ip.parse::<IpAddr>().is_err() {
        return Ok(None);
    }

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .map_err(|error| Error::Diagnostic(error.to_string()))?;
    let url = format!("https://ipapi.co/{ip}/country/");
    let response = client.get(url).send().await;
    let country = match response {
        Ok(response) if response.status().is_success() => response.text().await.ok(),
        _ => None,
    }
    .map(|text| text.trim().to_uppercase())
    .filter(|code| code.len() == 2 && code.chars().all(|ch| ch.is_ascii_alphabetic()));

    if let Some(code) = &country {
        state.logs.push(LogLevel::Info, "diagnostic", format!("Country lookup for {ip} returned {code}"));
    }

    Ok(country)
}

#[tauri::command]
pub async fn test_dns(domain: String, state: State<'_, AppState>) -> Result<DiagnosticResult, Error> {
    if domain.trim().is_empty() {
        return Err(Error::Validation("Enter a domain to test.".into()));
    }
    let started = Instant::now();
    let target = domain.clone();
    let result = tokio::net::lookup_host((domain.as_str(), 443)).await;
    let diagnostic = DiagnosticResult {
        ok: result.is_ok(),
        target,
        message: result.map(|_| "DNS lookup succeeded.".into()).unwrap_or_else(|error| error.to_string()),
        latency_ms: Some(started.elapsed().as_millis() as u64),
    };
    state.logs.push(
        if diagnostic.ok { LogLevel::Info } else { LogLevel::Error },
        "dns-test",
        diagnostic.message.clone(),
    );
    Ok(diagnostic)
}

#[tauri::command]
pub async fn test_endpoint(endpoint: String, state: State<'_, AppState>) -> Result<DiagnosticResult, Error> {
    if endpoint.trim().is_empty() {
        return Err(Error::Validation("Enter an endpoint URL to test.".into()));
    }
    let started = Instant::now();
    let result = reqwest::get(&endpoint).await;
    let diagnostic = DiagnosticResult {
        ok: result.as_ref().map(|response| response.status().is_success()).unwrap_or(false),
        target: endpoint,
        message: result
            .map(|response| format!("Endpoint returned HTTP {}.", response.status()))
            .unwrap_or_else(|error| error.to_string()),
        latency_ms: Some(started.elapsed().as_millis() as u64),
    };
    state.logs.push(
        if diagnostic.ok { LogLevel::Info } else { LogLevel::Warn },
        "endpoint-test",
        diagnostic.message.clone(),
    );
    Ok(diagnostic)
}

pub async fn fetch_public_ip(services: &[String]) -> Result<String, Error> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .map_err(|error| Error::Diagnostic(error.to_string()))?;
    let mut failures = Vec::new();
    for service in services {
        let service = service.trim();
        if service.is_empty() {
            continue;
        }
        match client.get(service).send().await {
            Ok(response) if response.status().is_success() => match response.text().await {
                Ok(text) => {
                    let value = text.trim();
                    if value.parse::<std::net::IpAddr>().is_ok() {
                        return Ok(value.into());
                    }
                    failures.push(format!("{service}: invalid IP response"));
                }
                Err(error) => failures.push(format!("{service}: {error}")),
            },
            Ok(response) => failures.push(format!("{service}: HTTP {}", response.status())),
            Err(error) => failures.push(format!("{service}: {error}")),
        }
    }
    Err(Error::Diagnostic(format!(
        "All public IP services failed. {}",
        failures.join(" | ")
    )))
}
