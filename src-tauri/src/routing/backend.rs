use async_trait::async_trait;

use crate::{errors::Result, models::routing::RoutingProfile};

#[async_trait]
pub trait RoutingBackend: Send + Sync {
    async fn apply(&mut self, profile: &RoutingProfile) -> Result<RoutingProfile>;
    async fn status(&self) -> Result<RoutingProfile>;
}
