use async_trait::async_trait;
use chrono::Utc;
use std::{net::IpAddr, path::PathBuf, process::Stdio};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, Command},
    sync::mpsc,
    time::{sleep, timeout, Duration},
};
use uuid::Uuid;

use crate::{
    errors::{AppError, Error, Result},
    logs::memory::LogBuffer,
    models::{
        connection::{ConnectionSnapshot, ConnectionStatus},
        logs::LogLevel,
        routing::RoutingProfile,
        server::{AuthMethod, RoutingMode, ServerProfile},
    },
    ssh::client::configure_system_ssh_environment,
    tunnel::backend::TunnelBackend,
};

struct SshuttleCommand {
    executable: PathBuf,
    prefix_args: Vec<String>,
}

pub struct SshuttleBackend {
    logs: LogBuffer,
    snapshot: ConnectionSnapshot,
    child: Option<Child>,
    log_task: Option<tokio::task::JoinHandle<()>>,
    elevated_log_file: Option<PathBuf>,
    sudo_wrapper_dir: Option<PathBuf>,
}

impl SshuttleBackend {
    pub fn new(logs: LogBuffer) -> Self {
        Self {
            logs,
            snapshot: ConnectionSnapshot::disconnected(),
            child: None,
            log_task: None,
            elevated_log_file: None,
            sudo_wrapper_dir: None,
        }
    }

    async fn require_sshuttle(&self) -> Result<SshuttleCommand> {
        let command = find_sshuttle().ok_or_else(|| {
            Error::Tunnel(
                "The bundled sshuttle runtime is unavailable. Reinstall SSHPilot. Developers can use `sh scripts/prepare-bundled-runtime.sh` or install sshuttle on the system."
                    .into(),
            )
        })?;
        let output = Command::new(&command.executable)
            .args(&command.prefix_args)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .await
            .map_err(|error| {
                Error::Tunnel(format!(
                    "The bundled sshuttle runtime could not be launched: {error}. Reinstall SSHPilot."
                ))
            })?;

        if output.status.success() {
            Ok(command)
        } else {
            Err(Error::Tunnel(
                "sshuttle is installed but did not respond successfully to `sshuttle --version`."
                    .into(),
            ))
        }
    }

    async fn command_args(
        profile: &ServerProfile,
        routing: &RoutingProfile,
    ) -> Result<Vec<String>> {
        let remote = if profile.port == 22 {
            format!("{}@{}", profile.username, profile.hostname)
        } else {
            format!("{}@{}:{}", profile.username, profile.hostname, profile.port)
        };
        let mut args = vec!["-v".into(), "-r".into(), remote];

        if matches!(profile.auth_method, AuthMethod::PrivateKey) {
            if let Some(key_path) = profile.private_key_path.as_deref() {
                let ssh_command = format!(
                    "/usr/bin/ssh -i {}",
                    shell_quote(&crate::ssh::client::expand_home(key_path).to_string_lossy())
                );
                args.extend(["--ssh-cmd".into(), ssh_command]);
            }
        }
        if profile.dns_enabled && routing.dns_enabled && routing.remote_dns {
            args.push("--dns".into());
        }

        let mut targets = route_targets(profile, routing).await?;
        if targets.is_empty() {
            return Err(Error::Routing(
                "The selected routing mode has no target rules. Add at least one target or choose Route All Traffic."
                    .into(),
            ));
        }
        args.append(&mut targets);
        for exclusion in &routing.exclusions {
            let exclusion = exclusion.trim();
            if !exclusion.is_empty() {
                args.extend(["-x".into(), exclusion.into()]);
            }
        }

        Ok(args)
    }

    fn stream_logs(&mut self, sender: mpsc::UnboundedSender<String>) {
        if let Some(child) = self.child.as_mut() {
            if let Some(stdout) = child.stdout.take() {
                let logs = self.logs.clone();
                let stdout_sender = sender.clone();
                tokio::spawn(async move {
                    let mut lines = BufReader::new(stdout).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        logs.push(LogLevel::Info, "sshuttle", &line);
                        let _ = stdout_sender.send(line);
                    }
                });
            }

            if let Some(stderr) = child.stderr.take() {
                let logs = self.logs.clone();
                let sender = sender.clone();
                tokio::spawn(async move {
                    let mut lines = BufReader::new(stderr).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        logs.push(LogLevel::Warn, "sshuttle", &line);
                        let _ = sender.send(line);
                    }
                });
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn spawn_process(
        &mut self,
        sshuttle: &SshuttleCommand,
        args: &[String],
        sender: mpsc::UnboundedSender<String>,
    ) -> Result<()> {
        use std::os::unix::fs::PermissionsExt;

        let run_id = Uuid::new_v4();
        let log_dir = std::env::temp_dir().join(format!("sshpilot-{run_id}"));
        let log_file = log_dir.join("tunnel.log");
        std::fs::create_dir_all(&log_dir).map_err(|error| {
            Error::Tunnel(format!(
                "Could not prepare tunnel working directory: {error}"
            ))
        })?;
        std::fs::write(
            log_dir.join("sudo"),
            "#!/bin/sh\nexec /usr/bin/sudo -A \"$@\"\n",
        )
        .map_err(|error| Error::Tunnel(format!("Could not create sudo wrapper: {error}")))?;
        std::fs::set_permissions(log_dir.join("sudo"), std::fs::Permissions::from_mode(0o700))
            .map_err(|error| Error::Tunnel(format!("Could not secure sudo wrapper: {error}")))?;
        self.sudo_wrapper_dir = Some(log_dir.clone());

        // Force a fresh authorization for each tunnel start; sudo will request
        // the password through the app's hidden AskPass dialog.
        let sudo_reset = std::process::Command::new("/usr/bin/sudo")
            .arg("-k")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|error| {
                Error::Credential(format!(
                    "Could not reset cached administrator authorization: {error}"
                ))
            })?;
        if !sudo_reset.success() {
            return Err(Error::Credential(
                "Could not reset cached administrator authorization before connecting.".into(),
            ));
        }

        let mut command = Command::new(&sshuttle.executable);
        command.args(&sshuttle.prefix_args).args(args);
        command.env("PYTHONNOUSERSITE", "1");
        configure_system_ssh_environment(&mut command);
        let askpass = std::env::current_exe().map_err(|error| {
            Error::Credential(format!("Could not locate ask-pass helper: {error}"))
        })?;
        command
            .env("SUDO_ASKPASS", &askpass)
            .env("SSH_ASKPASS", &askpass)
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env("SSHPILOT_ASKPASS_KIND", "sudo")
            .env("DISPLAY", "sshpilot:0");
        if let Some(current_path) = std::env::var_os("PATH") {
            let mut paths = vec![log_dir.clone()];
            paths.extend(std::env::split_paths(&current_path));
            let joined = std::env::join_paths(paths).map_err(|error| {
                Error::Tunnel(format!("Could not prepare PATH for tunnel launch: {error}"))
            })?;
            command.env("PATH", joined);
        } else {
            command.env("PATH", &log_dir);
        }
        let child = command
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| Error::Tunnel(format!("Could not launch sshuttle: {error}")))?;
        self.child = Some(child);
        self.elevated_log_file = Some(log_file.clone());
        self.stream_logs(sender.clone());

        let logs = self.logs.clone();
        self.log_task = Some(tokio::spawn(async move {
            let mut offset = 0usize;
            loop {
                if let Ok(contents) = std::fs::read_to_string(&log_file) {
                    if contents.len() > offset {
                        let chunk = &contents[offset..];
                        offset = contents.len();
                        for line in chunk.lines().filter(|line| !line.trim().is_empty()) {
                            logs.push(LogLevel::Info, "sshuttle", line);
                            let _ = sender.send(line.to_string());
                        }
                    }
                }
                sleep(Duration::from_millis(150)).await;
            }
        }));
        Ok(())
    }

    #[cfg(not(target_os = "macos"))]
    fn spawn_process(
        &mut self,
        sshuttle: &SshuttleCommand,
        args: &[String],
        sender: mpsc::UnboundedSender<String>,
    ) -> Result<()> {
        let mut command = Command::new(&sshuttle.executable);
        command.args(&sshuttle.prefix_args).args(args);
        command.env("PYTHONNOUSERSITE", "1");
        configure_system_ssh_environment(&mut command);
        let child = command
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| Error::Tunnel(error.to_string()))?;
        self.child = Some(child);
        self.stream_logs(sender);
        Ok(())
    }

    async fn wait_until_ready(
        &mut self,
        mut receiver: mpsc::UnboundedReceiver<String>,
    ) -> Result<()> {
        let mut recent_lines = Vec::new();
        let result = timeout(Duration::from_secs(45), async {
            while let Some(line) = receiver.recv().await {
                let normalized = line.to_lowercase();
                recent_lines.push(line.clone());
                if recent_lines.len() > 12 {
                    recent_lines.remove(0);
                }
                if normalized.contains("connected to server") {
                    return Ok(());
                }
                if normalized.contains("fatal:")
                    || normalized.contains("permission denied (")
                    || normalized.contains("all attempts to run firewall")
                    || normalized.contains("user canceled")
                    || normalized.contains("execution error")
                {
                    return Err(Error::Tunnel(line));
                }
            }
            Err(Error::Tunnel(
                "sshuttle stopped before the tunnel became ready.".into(),
            ))
        })
        .await;

        match result {
            Ok(result) => result,
            Err(_) => Err(Error::Tunnel(format!(
                "sshuttle did not become ready within 45 seconds. {}",
                recent_lines.join(" | ")
            ))),
        }
    }

    async fn stop_process(&mut self) -> Result<()> {
        if let Some(mut child) = self.child.take() {
            let already_exited = matches!(child.try_wait(), Ok(Some(_)));
            if !already_exited {
                // sshuttle's client exits cleanly when it receives SIGTERM,
                // which closes the firewall channel so the privileged firewall
                // subprocess tears down routes and exits on its own.
                #[cfg(unix)]
                if let Some(pid) = child.id() {
                    send_signal(pid, libc::SIGTERM);
                }
                let exited = timeout(Duration::from_secs(4), child.wait()).await.is_ok();
                if !exited {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                }
            }
        }
        self.cleanup_finished_process();
        // Make sure no orphaned sshuttle processes from an earlier run (or a
        // previous crash) keep routing traffic after this tunnel stops.
        cleanup_orphaned_sshuttle_processes().await;
        Ok(())
    }

    fn cleanup_finished_process(&mut self) {
        if let Some(task) = self.log_task.take() {
            task.abort();
        }
        if let Some(log_file) = self.elevated_log_file.take() {
            let _ = std::fs::remove_file(log_file);
        }
        if let Some(wrapper_dir) = self.sudo_wrapper_dir.take() {
            let _ = std::fs::remove_dir_all(wrapper_dir);
        }
    }

    fn record_start_error(
        &mut self,
        profile: &ServerProfile,
        error: &Error,
        original_public_ip: Option<String>,
    ) {
        self.logs
            .push(LogLevel::Error, "connection", error.to_string());
        self.snapshot = error_snapshot(profile, None, error, original_public_ip);
    }
}

#[async_trait]
impl TunnelBackend for SshuttleBackend {
    async fn connect(
        &mut self,
        profile: &ServerProfile,
        routing: &RoutingProfile,
        verification_services: &[String],
    ) -> Result<ConnectionSnapshot> {
        if self.child.is_some() {
            self.logs.push(
                LogLevel::Info,
                "connection",
                "Stopping the existing tunnel before starting a new connection",
            );
            self.stop_process().await?;
        } else {
            self.cleanup_finished_process();
            let leftovers = cleanup_orphaned_sshuttle_processes().await;
            if leftovers > 0 {
                self.logs.push(
                    LogLevel::Info,
                    "tunnel",
                    format!(
                        "Disconnected {leftovers} leftover sshuttle process(es) before connecting"
                    ),
                );
            }
        }

        self.logs
            .push(LogLevel::Info, "tunnel", "Preparing sshuttle backend");
        self.snapshot = ConnectionSnapshot {
            status: ConnectionStatus::Preparing,
            server: Some(profile.clone()),
            connected_at: None,
            original_public_ip: None,
            public_ip: None,
            server_ip: Some(profile.hostname.clone()),
            latency_ms: None,
            upload_bytes: 0,
            download_bytes: 0,
            last_error: None,
        };

        self.snapshot.status = ConnectionStatus::Connecting;
        let original_public_ip = crate::fetch_public_ip(verification_services).await.ok();
        self.snapshot.original_public_ip = original_public_ip.clone();
        let sshuttle = match self.require_sshuttle().await {
            Ok(command) => command,
            Err(error) => {
                self.record_start_error(profile, &error, original_public_ip.clone());
                return Err(error);
            }
        };
        let args = match Self::command_args(profile, routing).await {
            Ok(args) => args,
            Err(error) => {
                self.record_start_error(profile, &error, original_public_ip.clone());
                return Err(error);
            }
        };
        self.logs
            .push(LogLevel::Info, "tunnel", display_command(profile, routing));

        let (sender, receiver) = mpsc::unbounded_channel();
        if let Err(error) = self.spawn_process(&sshuttle, &args, sender) {
            self.cleanup_finished_process();
            self.snapshot = error_snapshot(profile, None, &error, original_public_ip.clone());
            return Err(error);
        }
        self.snapshot.status = ConnectionStatus::EstablishingTunnel;
        if let Err(error) = self.wait_until_ready(receiver).await {
            let _ = self.stop_process().await;
            self.snapshot = error_snapshot(profile, None, &error, original_public_ip.clone());
            return Err(error);
        }

        if let Some(child) = self.child.as_mut() {
            if let Some(status) = child
                .try_wait()
                .map_err(|error| Error::Tunnel(error.to_string()))?
            {
                self.child = None;
                self.cleanup_finished_process();
                self.snapshot = ConnectionSnapshot {
                    status: ConnectionStatus::Error,
                    server: Some(profile.clone()),
                    connected_at: None,
                    original_public_ip: original_public_ip.clone(),
                    public_ip: None,
                    server_ip: Some(profile.hostname.clone()),
                    latency_ms: None,
                    upload_bytes: 0,
                    download_bytes: 0,
                    last_error: Some(AppError {
                        code: "TUNNEL_START_FAILED".into(),
                        message: "sshuttle exited during startup.".into(),
                        details: Some(format!("Exit status: {status}")),
                    }),
                };
                return Err(Error::Tunnel(format!(
                    "sshuttle exited during startup with status {status}"
                )));
            }
        }

        self.snapshot.status = ConnectionStatus::ApplyingRoutes;
        self.snapshot = ConnectionSnapshot {
            status: ConnectionStatus::Verifying,
            server: Some(profile.clone()),
            connected_at: None,
            original_public_ip: original_public_ip.clone(),
            public_ip: None,
            server_ip: Some(profile.hostname.clone()),
            latency_ms: None,
            upload_bytes: 0,
            download_bytes: 0,
            last_error: None,
        };

        let public_ip = match verify_public_ip(
            original_public_ip.as_deref(),
            verification_services,
            &self.logs,
        )
        .await
        {
            Ok(public_ip) => public_ip,
            Err(error) => {
                self.logs.push(
                    LogLevel::Error,
                    "verification",
                    format!("Public IP verification failed: {error}"),
                );
                if self.child.is_some() {
                    self.logs.push(
                        LogLevel::Warn,
                        "tunnel",
                        "Stopping sshuttle because public IP verification failed",
                    );
                    let _ = self.stop_process().await;
                }
                self.snapshot = ConnectionSnapshot {
                    status: ConnectionStatus::Error,
                    server: Some(profile.clone()),
                    connected_at: None,
                    original_public_ip: original_public_ip.clone(),
                    public_ip: None,
                    server_ip: Some(profile.hostname.clone()),
                    latency_ms: None,
                    upload_bytes: 0,
                    download_bytes: 0,
                    last_error: Some(AppError::from(error)),
                };
                return Err(Error::Tunnel(
                    self.snapshot
                        .last_error
                        .as_ref()
                        .and_then(|error| error.details.clone())
                        .unwrap_or_else(|| "Public IP verification failed.".into()),
                ));
            }
        };

        self.snapshot = ConnectionSnapshot {
            status: ConnectionStatus::Connected,
            server: Some(profile.clone()),
            connected_at: Some(Utc::now().to_rfc3339()),
            original_public_ip,
            public_ip: Some(public_ip),
            server_ip: Some(profile.hostname.clone()),
            latency_ms: None,
            upload_bytes: 0,
            download_bytes: 0,
            last_error: None,
        };
        self.logs
            .push(LogLevel::Info, "tunnel", "sshuttle subprocess is running");
        Ok(self.snapshot.clone())
    }

    async fn disconnect(&mut self) -> Result<ConnectionSnapshot> {
        self.logs
            .push(LogLevel::Info, "tunnel", "Disconnect requested");
        self.stop_process().await?;
        self.snapshot = ConnectionSnapshot::disconnected();
        Ok(self.snapshot.clone())
    }

    async fn status(&mut self) -> Result<ConnectionSnapshot> {
        if let Some(child) = self.child.as_mut() {
            if let Some(status) = child
                .try_wait()
                .map_err(|error| Error::Tunnel(error.to_string()))?
            {
                self.logs.push(
                    LogLevel::Error,
                    "tunnel",
                    format!("sshuttle subprocess exited with {status}"),
                );
                self.child = None;
                self.cleanup_finished_process();
                self.snapshot.status = ConnectionStatus::Error;
                self.snapshot.last_error = Some(AppError {
                    code: "TUNNEL_PROCESS_EXITED".into(),
                    message: "sshuttle stopped unexpectedly.".into(),
                    details: Some(format!("Exit status: {status}")),
                });
            }
        }
        Ok(self.snapshot.clone())
    }
}

fn error_snapshot(
    profile: &ServerProfile,
    latency_ms: Option<u64>,
    error: &Error,
    original_public_ip: Option<String>,
) -> ConnectionSnapshot {
    let details = error.to_string();
    ConnectionSnapshot {
        status: ConnectionStatus::Error,
        server: Some(profile.clone()),
        connected_at: None,
        original_public_ip,
        public_ip: None,
        server_ip: Some(profile.hostname.clone()),
        latency_ms,
        upload_bytes: 0,
        download_bytes: 0,
        last_error: Some(AppError {
            code: "TUNNEL_START_FAILED".into(),
            message: "Tunnel operation failed.".into(),
            details: Some(details),
        }),
    }
}

#[cfg(unix)]
fn send_signal(pid: u32, signal: libc::c_int) {
    unsafe {
        libc::kill(pid as libc::pid_t, signal);
    }
}

#[cfg(unix)]
fn is_sshuttle_executable(token: &str) -> bool {
    let token = token.trim_matches(|character| character == '"' || character == '\'');
    token == "sshuttle" || token.ends_with("/sshuttle")
}

#[cfg(unix)]
fn is_sshuttle_command(command: &str) -> bool {
    let tokens: Vec<&str> = command.split_whitespace().collect();
    let Some(first) = tokens.first() else {
        return false;
    };
    let exe = first.trim_matches(|character| character == '"' || character == '\'');
    let exe_name = exe.rsplit('/').next().unwrap_or(exe);
    if exe_name.to_ascii_lowercase().starts_with("python") {
        if tokens
            .windows(2)
            .any(|pair| pair[0] == "-m" && pair[1] == "sshuttle")
        {
            return true;
        }
        if tokens
            .iter()
            .skip(1)
            .any(|token| token.ends_with("sshuttle/__main__.py") || is_sshuttle_executable(token))
        {
            return true;
        }
    }
    if is_sshuttle_executable(exe) {
        return true;
    }
    if matches!(exe_name, "sudo" | "doas" | "env") {
        return tokens.iter().any(|token| {
            token.ends_with("sshuttle/__main__.py")
                || (token.contains("sshuttle") && token.contains("site-packages"))
        });
    }
    false
}

#[cfg(unix)]
fn list_sshuttle_pids() -> Vec<u32> {
    let Ok(output) = std::process::Command::new("ps")
        .args(["-axo", "pid=,command="])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    let own_pid = std::process::id();
    let text = String::from_utf8_lossy(&output.stdout);
    let mut pids = Vec::new();
    for line in text.lines() {
        let line = line.trim_start();
        let Some((pid_text, command)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        let Ok(pid) = pid_text.trim().parse::<u32>() else {
            continue;
        };
        if pid != own_pid && is_sshuttle_command(command.trim_start()) {
            pids.push(pid);
        }
    }
    pids
}

#[cfg(unix)]
async fn wait_until_no_sshuttle_processes(timeout: Duration) -> bool {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if list_sshuttle_pids().is_empty() {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        sleep(Duration::from_millis(100)).await;
    }
}

/// Terminates any sshuttle client/firewall processes still running from an
/// earlier session (for example after a crash or a forced quit). The client
/// receives SIGTERM first so the privileged firewall helper can remove its
/// routes cleanly; anything still alive afterwards is force-killed.
pub async fn cleanup_orphaned_sshuttle_processes() -> usize {
    #[cfg(unix)]
    {
        let mut targets = list_sshuttle_pids();
        if targets.is_empty() {
            return 0;
        }
        let count = targets.len();
        for &pid in &targets {
            send_signal(pid, libc::SIGTERM);
        }
        if wait_until_no_sshuttle_processes(Duration::from_millis(2500)).await {
            return count;
        }
        targets = list_sshuttle_pids();
        for &pid in &targets {
            send_signal(pid, libc::SIGKILL);
        }
        let _ = wait_until_no_sshuttle_processes(Duration::from_millis(750)).await;
        count
    }
    #[cfg(not(unix))]
    {
        0
    }
}

fn find_sshuttle() -> Option<SshuttleCommand> {
    find_bundled_python()
        .map(|executable| SshuttleCommand {
            executable,
            prefix_args: vec!["-I".into(), "-m".into(), "sshuttle".into()],
        })
        .or_else(|| {
            find_system_sshuttle().map(|executable| SshuttleCommand {
                executable,
                prefix_args: Vec::new(),
            })
        })
}

fn find_bundled_python() -> Option<PathBuf> {
    let mut roots = Vec::new();
    if let Some(resource_dir) = std::env::var_os("SSHPILOT_RESOURCE_DIR") {
        roots.push(PathBuf::from(resource_dir.clone()).join("resources/runtime"));
        roots.push(PathBuf::from(resource_dir).join("runtime"));
    }
    if let Ok(executable) = std::env::current_exe() {
        if let Some(contents) = executable.parent().and_then(|macos| macos.parent()) {
            roots.push(contents.join("Resources/resources/runtime"));
            roots.push(contents.join("Resources/runtime"));
        }
        if let Some(directory) = executable.parent() {
            roots.push(directory.join("resources/runtime"));
            roots.push(directory.join("runtime"));
        }
    }
    roots.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/runtime"));

    roots
        .into_iter()
        .map(|root| root.join("python/bin/python3"))
        .find(|python| python.is_file())
}

fn find_system_sshuttle() -> Option<PathBuf> {
    let candidates = [
        PathBuf::from("/opt/homebrew/bin/sshuttle"),
        PathBuf::from("/usr/local/bin/sshuttle"),
        PathBuf::from("/usr/bin/sshuttle"),
    ];
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .or_else(|| {
            std::env::var_os("PATH").and_then(|path| {
                std::env::split_paths(&path)
                    .map(|directory| directory.join("sshuttle"))
                    .find(|candidate| candidate.is_file())
            })
        })
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

async fn route_targets(profile: &ServerProfile, routing: &RoutingProfile) -> Result<Vec<String>> {
    let mut targets = match profile.routing_mode {
        RoutingMode::All => vec!["0/0".into()],
        RoutingMode::SelectedIps => routing
            .ips
            .iter()
            .map(|value| normalize_ip_target(value))
            .collect::<Result<Vec<_>>>()?,
        RoutingMode::SelectedSubnets => routing.subnets.clone(),
        RoutingMode::SelectedDomains => resolve_domains(&routing.domains).await?,
        RoutingMode::Hybrid => {
            let mut values = routing
                .ips
                .iter()
                .map(|value| normalize_ip_target(value))
                .collect::<Result<Vec<_>>>()?;
            values.extend(routing.subnets.clone());
            values.extend(resolve_domains(&routing.domains).await?);
            values
        }
    };
    targets.retain(|target| !target.trim().is_empty());
    targets.sort();
    targets.dedup();
    Ok(targets)
}

fn normalize_ip_target(value: &str) -> Result<String> {
    let value = value.trim();
    if value.contains('/') {
        return Ok(value.into());
    }
    match value.parse::<IpAddr>() {
        Ok(IpAddr::V4(_)) => Ok(format!("{value}/32")),
        Ok(IpAddr::V6(_)) => Ok(format!("{value}/128")),
        Err(_) => Err(Error::Routing(format!("Invalid IP address: {value}"))),
    }
}

async fn resolve_domains(domains: &[String]) -> Result<Vec<String>> {
    let mut targets = Vec::new();
    for domain in domains {
        let domain = domain.trim();
        if domain.is_empty() {
            continue;
        }
        let addresses = tokio::net::lookup_host((domain, 443))
            .await
            .map_err(|error| Error::Routing(format!("Could not resolve {domain}: {error}")))?;
        targets.extend(addresses.map(|address| match address.ip() {
            IpAddr::V4(ip) => format!("{ip}/32"),
            IpAddr::V6(ip) => format!("{ip}/128"),
        }));
    }
    Ok(targets)
}

fn display_command(profile: &ServerProfile, routing: &RoutingProfile) -> String {
    let remote = format!(
        "{}@{}{}",
        profile.username,
        profile.hostname,
        if profile.port == 22 {
            String::new()
        } else {
            format!(":{}", profile.port)
        }
    );
    let dns = if profile.dns_enabled && routing.dns_enabled && routing.remote_dns {
        " --dns"
    } else {
        ""
    };
    let targets = if matches!(profile.routing_mode, RoutingMode::All) {
        "0/0".into()
    } else {
        format!("{:?} targets", profile.routing_mode)
    };
    format!("Launching: sshuttle -r {remote}{dns} {targets}")
}

async fn verify_public_ip(
    original_public_ip: Option<&str>,
    verification_services: &[String],
    logs: &LogBuffer,
) -> Result<String> {
    const MAX_ATTEMPTS: usize = 8;
    const RETRY_DELAY: Duration = Duration::from_secs(2);

    // sshuttle reports that the SSH server is connected before its firewall rules
    // are fully active. Give those rules time to settle and retry transient checks.
    sleep(Duration::from_secs(1)).await;

    let mut last_ip = None;
    let mut last_error = None;
    for attempt in 1..=MAX_ATTEMPTS {
        match crate::fetch_public_ip(verification_services).await {
            Ok(public_ip) => {
                if !original_public_ip.is_some_and(|original| public_ip == original) {
                    logs.push(
                        LogLevel::Info,
                        "verification",
                        format!("Tunnel public IP verified on check {attempt}"),
                    );
                    return Ok(public_ip);
                }
                logs.push(
                    LogLevel::Info,
                    "verification",
                    format!(
                        "Public IP has not changed yet; waiting for routes to settle ({attempt}/{MAX_ATTEMPTS})"
                    ),
                );
                last_ip = Some(public_ip);
                last_error = None;
            }
            Err(error) => {
                logs.push(
                    LogLevel::Warn,
                    "verification",
                    format!("Public IP check {attempt}/{MAX_ATTEMPTS} failed: {error}"),
                );
                last_error = Some(error.to_string());
            }
        }

        if attempt < MAX_ATTEMPTS {
            sleep(RETRY_DELAY).await;
        }
    }

    if let Some(public_ip) = last_ip {
        return Err(Error::Tunnel(format!(
            "Tunnel started, but public IP verification failed because the public IP did not change from {public_ip} after {MAX_ATTEMPTS} checks."
        )));
    }

    Err(Error::Tunnel(format!(
        "Tunnel started, but public IP verification failed after {MAX_ATTEMPTS} checks: {}",
        last_error.unwrap_or_else(|| "no verification service returned a public IP".into())
    )))
}
