use crate::{
    errors::Result,
    models::{routing::RoutingProfile, server::RoutingMode},
};
use chrono::Utc;
use sqlx::Row;

use super::sqlite::Database;

pub async fn get_routing_profile(database: &Database) -> Result<Option<RoutingProfile>> {
    let row = sqlx::query("SELECT * FROM routing_profiles ORDER BY updated_at DESC LIMIT 1")
        .fetch_optional(database.pool())
        .await?;
    Ok(row.map(|row| RoutingProfile {
        id: row.get("id"),
        name: row.get("name"),
        mode: serde_json::from_value(serde_json::Value::String(row.get("mode")))
            .unwrap_or(RoutingMode::All),
        ips: parse_list(row.get("ips")),
        subnets: parse_list(row.get("subnets")),
        domains: parse_list(row.get("domains")),
        exclusions: parse_list(row.get("exclusions")),
        dns_enabled: row.get::<i64, _>("dns_enabled") == 1,
        remote_dns: row.get::<i64, _>("remote_dns") == 1,
    }))
}

pub async fn upsert_routing_profile(database: &Database, profile: &RoutingProfile) -> Result<()> {
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        r#"
        INSERT INTO routing_profiles (
            id, name, mode, ips, subnets, domains, exclusions, dns_enabled,
            remote_dns, created_at, updated_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(id) DO UPDATE SET
            name=excluded.name,
            mode=excluded.mode,
            ips=excluded.ips,
            subnets=excluded.subnets,
            domains=excluded.domains,
            exclusions=excluded.exclusions,
            dns_enabled=excluded.dns_enabled,
            remote_dns=excluded.remote_dns,
            updated_at=excluded.updated_at
        "#,
    )
    .bind(&profile.id)
    .bind(&profile.name)
    .bind(enum_string(&profile.mode))
    .bind(serde_json::to_string(&profile.ips).unwrap_or_else(|_| "[]".into()))
    .bind(serde_json::to_string(&profile.subnets).unwrap_or_else(|_| "[]".into()))
    .bind(serde_json::to_string(&profile.domains).unwrap_or_else(|_| "[]".into()))
    .bind(serde_json::to_string(&profile.exclusions).unwrap_or_else(|_| "[]".into()))
    .bind(profile.dns_enabled as i64)
    .bind(profile.remote_dns as i64)
    .bind(&now)
    .bind(&now)
    .execute(database.pool())
    .await?;
    Ok(())
}

fn parse_list(value: String) -> Vec<String> {
    serde_json::from_str(&value).unwrap_or_default()
}

fn enum_string<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(ToOwned::to_owned))
        .unwrap_or_else(|| "all".into())
}
