use crate::{
    errors::{Error, Result},
    models::{
        diagnostics::DiagnosticResult,
        server::{AuthMethod, ServerProfile},
    },
};
use std::{path::PathBuf, process::Stdio};
use tokio::{
    process::Command,
    time::{timeout, Duration, Instant},
};

pub struct OpenSshClient;

impl OpenSshClient {
    pub async fn test(profile: &ServerProfile) -> Result<DiagnosticResult> {
        let started = Instant::now();
        let mut command = Command::new(system_ssh_executable());
        command
            .arg("-o")
            .arg("BatchMode=yes")
            .arg("-o")
            .arg("ConnectTimeout=8")
            .arg("-p")
            .arg(profile.port.to_string())
            .arg(format!("{}@{}", profile.username, profile.hostname))
            .arg("true")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        configure_system_ssh_environment(&mut command);

        if matches!(profile.auth_method, AuthMethod::PrivateKey) {
            if let Some(key_path) = &profile.private_key_path {
                command.arg("-i").arg(expand_home(key_path));
            }
        }
        let output = timeout(Duration::from_secs(12), command.output())
            .await
            .map_err(|_| Error::Ssh("SSH connection test timed out".into()))?
            .map_err(|error| Error::Ssh(error.to_string()))?;

        Ok(DiagnosticResult {
            ok: output.status.success(),
            target: format!("{}@{}", profile.username, profile.hostname),
            message: if output.status.success() {
                "SSH connection test succeeded.".into()
            } else {
                let mut message = String::from_utf8_lossy(&output.stderr).trim().to_string();
                let lowercase_username = profile.username.to_lowercase();
                if message.to_lowercase().contains("permission denied")
                    && lowercase_username != profile.username
                {
                    message.push_str(&format!(
                        " SSH usernames are case-sensitive; try `{lowercase_username}`."
                    ));
                }
                message
            },
            latency_ms: Some(started.elapsed().as_millis() as u64),
        })
    }
}

pub fn configure_system_ssh_environment(command: &mut Command) {
    #[cfg(target_os = "macos")]
    if std::env::var_os("SSH_AUTH_SOCK").is_none() {
        if let Ok(output) = std::process::Command::new("/bin/launchctl")
            .args(["getenv", "SSH_AUTH_SOCK"])
            .output()
        {
            let socket = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !socket.is_empty() {
                command.env("SSH_AUTH_SOCK", socket);
            }
        }
    }
}

fn system_ssh_executable() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "/usr/bin/ssh"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "ssh"
    }
}

pub fn expand_home(path: &str) -> PathBuf {
    if path == "~" {
        return std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(path));
    }

    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }

    PathBuf::from(path)
}
