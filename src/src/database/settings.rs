use crate::errors::Result;

use super::sqlite::Database;

pub async fn set_setting(database: &Database, key: &str, value: &str) -> Result<()> {
    sqlx::query("INSERT INTO app_settings (key, value, updated_at) VALUES (?, ?, datetime('now')) ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at")
        .bind(key)
        .bind(value)
        .execute(database.pool())
        .await?;
    Ok(())
}

pub async fn list_settings(
    database: &Database,
) -> Result<std::collections::HashMap<String, String>> {
    use sqlx::Row;

    let rows = sqlx::query("SELECT key, value FROM app_settings")
        .fetch_all(database.pool())
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.get("key"), row.get("value")))
        .collect())
}
