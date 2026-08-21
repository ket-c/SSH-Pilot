use crate::errors::{Error, Result};
use sqlx::{
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
    SqlitePool,
};
use std::str::FromStr;
use tauri::Manager;

#[derive(Clone)]
pub struct Database {
    pool: SqlitePool,
}

impl Database {
    pub async fn open(app: &tauri::AppHandle) -> Result<Self> {
        let data_dir = app
            .path()
            .app_data_dir()
            .map_err(|error| sqlx::Error::Configuration(error.to_string().into()))?;
        std::fs::create_dir_all(&data_dir).map_err(|error| sqlx::Error::Io(error))?;
        let database_path = data_dir.join("sshpilot.sqlite");
        let options = SqliteConnectOptions::from_str(&database_path.to_string_lossy())
            .map_err(Error::Database)?
            .create_if_missing(true);
        let pool = SqlitePoolOptions::new().max_connections(5).connect_with(options).await?;
        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .map_err(|error| Error::Database(sqlx::Error::Configuration(error.to_string().into())))?;
        Ok(Self { pool })
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }
}
