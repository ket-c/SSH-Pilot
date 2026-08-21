use tokio::time::{Duration, Instant};

use crate::{
    errors::Result,
    logs::memory::LogBuffer,
    models::{
        connection::{ConnectionSnapshot, ConnectionStatus},
        logs::LogLevel,
        routing::RoutingProfile,
        server::ServerProfile,
    },
    tunnel::{backend::TunnelBackend, sshuttle::SshuttleBackend},
};

struct ReconnectContext {
    profile: ServerProfile,
    routing: RoutingProfile,
    verification_services: Vec<String>,
}

pub struct TunnelManager {
    backend: Box<dyn TunnelBackend>,
    logs: LogBuffer,
    reconnect: Option<ReconnectContext>,
    reconnect_attempts: u32,
    next_reconnect_at: Option<Instant>,
}

impl TunnelManager {
    pub fn new(logs: LogBuffer) -> Self {
        Self {
            backend: Box::new(SshuttleBackend::new(logs.clone())),
            logs,
            reconnect: None,
            reconnect_attempts: 0,
            next_reconnect_at: None,
        }
    }

    pub async fn connect(
        &mut self,
        profile: &ServerProfile,
        routing: &RoutingProfile,
        verification_services: &[String],
        app: Option<tauri::AppHandle>,
    ) -> Result<ConnectionSnapshot> {
        let snapshot = self
            .backend
            .connect(profile, routing, verification_services, app)
            .await?;
        self.reconnect = profile.auto_reconnect.then(|| ReconnectContext {
            profile: profile.clone(),
            routing: routing.clone(),
            verification_services: verification_services.to_vec(),
        });
        self.reconnect_attempts = 0;
        self.next_reconnect_at = None;
        Ok(snapshot)
    }

    pub async fn disconnect(&mut self) -> Result<ConnectionSnapshot> {
        self.reconnect = None;
        self.reconnect_attempts = 0;
        self.next_reconnect_at = None;
        self.backend.disconnect().await
    }

    pub async fn status(&mut self) -> Result<ConnectionSnapshot> {
        self.backend.status().await
    }

    pub async fn maintain(&mut self) -> Result<ConnectionSnapshot> {
        let snapshot = self.backend.status().await?;
        if !matches!(snapshot.status, ConnectionStatus::Error) || self.reconnect.is_none() {
            return Ok(snapshot);
        }
        if self
            .next_reconnect_at
            .is_some_and(|next_attempt| Instant::now() < next_attempt)
        {
            return Ok(snapshot);
        }

        let reconnect = self.reconnect.take().expect("reconnect context checked");
        self.reconnect_attempts = self.reconnect_attempts.saturating_add(1);
        self.logs.push(
            LogLevel::Warn,
            "reconnect",
            format!(
                "Attempting automatic reconnect {} for {}",
                self.reconnect_attempts, reconnect.profile.name
            ),
        );
        match self
            .backend
            .connect(
                &reconnect.profile,
                &reconnect.routing,
                &reconnect.verification_services,
                None,
            )
            .await
        {
            Ok(snapshot) => {
                self.logs.push(LogLevel::Info, "reconnect", "Automatic reconnect succeeded");
                self.reconnect = Some(reconnect);
                self.reconnect_attempts = 0;
                self.next_reconnect_at = None;
                Ok(snapshot)
            }
            Err(error) => {
                let backoff = 5u64.saturating_mul(2u64.saturating_pow(self.reconnect_attempts.min(4)));
                self.next_reconnect_at = Some(Instant::now() + Duration::from_secs(backoff.min(60)));
                self.reconnect = Some(reconnect);
                Err(error)
            }
        }
    }
}
