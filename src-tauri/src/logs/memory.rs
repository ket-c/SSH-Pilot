use crate::models::logs::{LogEntry, LogLevel};
use chrono::Utc;
use std::sync::{Arc, Mutex};
use tauri::Emitter;
use uuid::Uuid;

#[derive(Clone)]
pub struct LogBuffer {
    entries: Arc<Mutex<Vec<LogEntry>>>,
    app: Arc<Mutex<Option<tauri::AppHandle>>>,
}

impl LogBuffer {
    pub fn seed() -> Self {
        let buffer = Self {
            entries: Arc::new(Mutex::new(Vec::new())),
            app: Arc::new(Mutex::new(None)),
        };
        buffer.push(LogLevel::Info, "app", "SSHPilot backend initialized");
        buffer.push(LogLevel::Info, "routing", "Routing backend selected for current platform");
        buffer
    }

    pub fn attach_app(&self, app: tauri::AppHandle) {
        if let Ok(mut handle) = self.app.lock() {
            *handle = Some(app);
        }
    }

    pub fn push(&self, level: LogLevel, target: impl Into<String>, message: impl Into<String>) -> LogEntry {
        let entry = LogEntry {
            id: Uuid::new_v4().to_string(),
            level,
            target: target.into(),
            message: message.into(),
            timestamp: Utc::now().to_rfc3339(),
        };
        if let Ok(mut entries) = self.entries.lock() {
            entries.insert(0, entry.clone());
            entries.truncate(500);
        }
        if let Ok(handle) = self.app.lock() {
            if let Some(app) = handle.as_ref() {
                let _ = app.emit("logs://entry", &entry);
            }
        }
        entry
    }

    pub fn list(&self) -> Vec<LogEntry> {
        self.entries.lock().map(|entries| entries.clone()).unwrap_or_default()
    }

    pub fn clear(&self) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.clear();
        }
    }
}
