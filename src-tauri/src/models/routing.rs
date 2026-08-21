use serde::{Deserialize, Serialize};

use super::server::RoutingMode;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutingProfile {
    pub id: String,
    pub name: String,
    pub mode: RoutingMode,
    pub ips: Vec<String>,
    pub subnets: Vec<String>,
    pub domains: Vec<String>,
    pub exclusions: Vec<String>,
    pub dns_enabled: bool,
    pub remote_dns: bool,
}

impl RoutingProfile {
    pub fn default_profile() -> Self {
        Self {
            id: "default-routing".into(),
            name: "Default routing".into(),
            mode: RoutingMode::All,
            ips: Vec::new(),
            subnets: Vec::new(),
            domains: Vec::new(),
            exclusions: vec!["127.0.0.0/8".into(), "::1/128".into()],
            dns_enabled: true,
            remote_dns: true,
        }
    }

}
