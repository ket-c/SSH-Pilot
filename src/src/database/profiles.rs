use crate::{
    errors::Result,
    models::server::{AuthMethod, RoutingMode, ServerProfile, ServerProfileStatus},
};
use chrono::Utc;
use sqlx::Row;

use super::sqlite::Database;

pub async fn list_profiles(database: &Database) -> Result<Vec<ServerProfile>> {
    let rows = sqlx::query("SELECT * FROM server_profiles ORDER BY updated_at DESC")
        .fetch_all(database.pool())
        .await?;

    Ok(rows
        .into_iter()
        .map(|row| ServerProfile {
            id: row.get("id"),
            name: row.get("name"),
            hostname: row.get("hostname"),
            port: row.get::<i64, _>("port") as u16,
            username: row.get("username"),
            auth_method: serde_json::from_value(method_value(row.get::<String, _>("auth_method")))
                .unwrap_or(AuthMethod::SshAgent),
            private_key_path: row.get("private_key_path"),
            routing_mode: serde_json::from_value(method_value(
                row.get::<String, _>("routing_mode"),
            ))
            .unwrap_or(RoutingMode::All),
            dns_enabled: row.get::<i64, _>("dns_enabled") == 1,
            auto_reconnect: row.get::<i64, _>("auto_reconnect") == 1,
            tags: serde_json::from_str(&row.get::<String, _>("tags")).unwrap_or_default(),
            last_connected_at: row.get("last_connected_at"),
            status: serde_json::from_value(method_value(row.get::<String, _>("status")))
                .unwrap_or(ServerProfileStatus::Available),
        })
        .collect())
}

pub async fn upsert_profile(database: &Database, profile: &ServerProfile) -> Result<()> {
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        r#"
        INSERT INTO server_profiles (
            id, name, hostname, port, username, auth_method, private_key_path, routing_mode,
            dns_enabled, auto_reconnect, tags, last_connected_at, status, created_at, updated_at
        )
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(id) DO UPDATE SET
            name=excluded.name,
            hostname=excluded.hostname,
            port=excluded.port,
            username=excluded.username,
            auth_method=excluded.auth_method,
            private_key_path=excluded.private_key_path,
            routing_mode=excluded.routing_mode,
            dns_enabled=excluded.dns_enabled,
            auto_reconnect=excluded.auto_reconnect,
            tags=excluded.tags,
            last_connected_at=excluded.last_connected_at,
            status=excluded.status,
            updated_at=excluded.updated_at
        "#,
    )
    .bind(&profile.id)
    .bind(&profile.name)
    .bind(&profile.hostname)
    .bind(i64::from(profile.port))
    .bind(&profile.username)
    .bind(enum_string(&profile.auth_method))
    .bind(&profile.private_key_path)
    .bind(enum_string(&profile.routing_mode))
    .bind(profile.dns_enabled as i64)
    .bind(profile.auto_reconnect as i64)
    .bind(serde_json::to_string(&profile.tags).unwrap_or_else(|_| "[]".into()))
    .bind(&profile.last_connected_at)
    .bind(enum_string(&profile.status))
    .bind(&now)
    .bind(&now)
    .execute(database.pool())
    .await?;
    Ok(())
}

pub async fn delete_profile(database: &Database, id: &str) -> Result<()> {
    sqlx::query("DELETE FROM server_profiles WHERE id = ?")
        .bind(id)
        .execute(database.pool())
        .await?;
    Ok(())
}

fn enum_string<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(ToOwned::to_owned))
        .unwrap_or_else(|| "unknown".into())
}

fn method_value(value: String) -> serde_json::Value {
    serde_json::Value::String(value)
}
