use crate::models::logs::{LogEntry, LogLevel};
use chrono::Utc;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

#[derive(Clone)]
pub struct LogBuffer {
    entries: Arc<Mutex<Vec<LogEntry>>>,
}

impl LogBuffer {
    pub fn seed() -> Self {
        let buffer = Self {
            entries: Arc::new(Mutex::new(Vec::new())),
        };
        buffer.push(LogLevel::Info, "app", "SSHPilot backend initialized");
        buffer.push(
            LogLevel::Info,
            "routing",
            "Routing backend selected for current platform",
        );
        buffer
    }

    pub fn push(
        &self,
        level: LogLevel,
        target: impl Into<String>,
        message: impl Into<String>,
    ) -> LogEntry {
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
        entry
    }

    pub fn list(&self) -> Vec<LogEntry> {
        self.entries
            .lock()
            .map(|entries| entries.clone())
            .unwrap_or_default()
    }

    pub fn clear(&self) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.clear();
        }
    }
}
