use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppError {
    pub code: String,
    pub message: String,
    pub details: Option<String>,
}

#[derive(Debug, Error)]
pub enum Error {
    #[error("database operation failed: {0}")]
    Database(#[from] sqlx::Error),
    #[error("credential store failed: {0}")]
    Credential(String),
    #[error("ssh process failed: {0}")]
    Ssh(String),
    #[error("tunnel operation failed: {0}")]
    Tunnel(String),
    #[error("routing operation failed: {0}")]
    Routing(String),
    #[error("diagnostic failed: {0}")]
    Diagnostic(String),
    #[error("validation failed: {0}")]
    Validation(String),
    #[error("not found: {0}")]
    NotFound(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl From<Error> for AppError {
    fn from(error: Error) -> Self {
        match error {
            Error::Database(details) => Self {
                code: "DATABASE_FAILED".into(),
                message: "Database operation failed.".into(),
                details: Some(details.to_string()),
            },
            Error::Credential(details) => Self {
                code: "CREDENTIAL_STORE_FAILED".into(),
                message: "Credential storage operation failed.".into(),
                details: Some(details),
            },
            Error::Ssh(details) => Self {
                code: "SSH_CONNECTION_FAILED".into(),
                message: "SSH connection failed.".into(),
                details: Some(details),
            },
            Error::Tunnel(details) => Self {
                code: "TUNNEL_START_FAILED".into(),
                message: "Tunnel operation failed.".into(),
                details: Some(details),
            },
            Error::Routing(details) => Self {
                code: "ROUTING_PERMISSION_FAILED".into(),
                message: "Routing operation failed.".into(),
                details: Some(details),
            },
            Error::Diagnostic(details) => Self {
                code: "PUBLIC_IP_VERIFICATION_FAILED".into(),
                message: "Diagnostic operation failed.".into(),
                details: Some(details),
            },
            Error::Validation(details) => Self {
                code: "VALIDATION_FAILED".into(),
                message: "Check the entered information.".into(),
                details: Some(details),
            },
            Error::NotFound(details) => Self {
                code: "NOT_FOUND".into(),
                message: "The requested item was not found.".into(),
                details: Some(details),
            },
        }
    }
}

impl serde::Serialize for Error {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        AppError::from(match self {
            Error::Database(inner) => Error::Diagnostic(inner.to_string()),
            Error::Credential(inner) => Error::Credential(inner.clone()),
            Error::Ssh(inner) => Error::Ssh(inner.clone()),
            Error::Tunnel(inner) => Error::Tunnel(inner.clone()),
            Error::Routing(inner) => Error::Routing(inner.clone()),
            Error::Diagnostic(inner) => Error::Diagnostic(inner.clone()),
            Error::Validation(inner) => Error::Validation(inner.clone()),
            Error::NotFound(inner) => Error::NotFound(inner.clone()),
        })
        .serialize(serializer)
    }
}
