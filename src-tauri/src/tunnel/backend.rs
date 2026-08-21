use async_trait::async_trait;

use crate::{
    errors::Result,
    models::{connection::ConnectionSnapshot, routing::RoutingProfile, server::ServerProfile},
};

#[async_trait]
pub trait TunnelBackend: Send + Sync {
    async fn connect(
        &mut self,
        profile: &ServerProfile,
        routing: &RoutingProfile,
        verification_services: &[String],
        app: Option<tauri::AppHandle>,
    ) -> Result<ConnectionSnapshot>;
    async fn disconnect(&mut self) -> Result<ConnectionSnapshot>;
    async fn status(&mut self) -> Result<ConnectionSnapshot>;
}
