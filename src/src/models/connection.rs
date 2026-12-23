use serde::{Deserialize, Serialize};

use super::server::ServerProfile;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionStatus {
    Disconnected,
    Preparing,
    Authenticating,
    Connecting,
    EstablishingTunnel,
    ApplyingRoutes,
    Verifying,
    Connected,
    Reconnecting,
    Disconnecting,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionSnapshot {
    pub status: ConnectionStatus,
    pub server: Option<ServerProfile>,
    pub connected_at: Option<String>,
    pub original_public_ip: Option<String>,
    pub public_ip: Option<String>,
    pub server_ip: Option<String>,
    pub latency_ms: Option<u64>,
    pub upload_bytes: u64,
    pub download_bytes: u64,
    pub last_error: Option<crate::errors::AppError>,
}

impl ConnectionSnapshot {
    pub fn disconnected() -> Self {
        Self {
            status: ConnectionStatus::Disconnected,
            server: None,
            connected_at: None,
            original_public_ip: None,
            public_ip: None,
            server_ip: None,
            latency_ms: None,
            upload_bytes: 0,
            download_bytes: 0,
            last_error: None,
        }
    }
}
