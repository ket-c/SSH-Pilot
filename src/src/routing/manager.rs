use async_trait::async_trait;

use crate::{
    errors::Result,
    logs::memory::LogBuffer,
    models::{logs::LogLevel, routing::RoutingProfile},
    routing::backend::RoutingBackend,
};

struct CurrentPlatformRoutingBackend {
    logs: LogBuffer,
    profile: RoutingProfile,
}

#[async_trait]
impl RoutingBackend for CurrentPlatformRoutingBackend {
    async fn apply(&mut self, profile: &RoutingProfile) -> Result<RoutingProfile> {
        self.logs
            .push(LogLevel::Info, "routing", "Routing settings applied");
        self.profile = profile.clone();
        Ok(self.profile.clone())
    }

    async fn status(&self) -> Result<RoutingProfile> {
        Ok(self.profile.clone())
    }
}

pub struct RoutingManager {
    backend: Box<dyn RoutingBackend>,
}

impl RoutingManager {
    pub fn new(logs: LogBuffer) -> Self {
        Self {
            backend: Box::new(CurrentPlatformRoutingBackend {
                logs,
                profile: RoutingProfile::default_profile(),
            }),
        }
    }

    pub async fn apply(&mut self, profile: &RoutingProfile) -> Result<RoutingProfile> {
        self.backend.apply(profile).await
    }

    pub async fn status(&self) -> Result<RoutingProfile> {
        self.backend.status().await
    }
}
