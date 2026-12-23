use crate::{
    models::server::{AuthMethod, ServerProfile},
    ssh::client::expand_home,
};
use base64::{engine::general_purpose::STANDARD_NO_PAD, Engine as _};
use ssh2::{CheckResult, HashType, KnownHostFileKind, KnownHostKeyFormat, Session, Sftp};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::{
    fs,
    io::{Read, Write},
    net::{TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    time::Duration,
};

/// Shared handles for reporting progress of, and cancelling, a file transfer.
#[derive(Default)]
pub struct TransferProgress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub cancel: AtomicBool,
}

impl TransferProgress {
    pub fn new(total: u64) -> Arc<Self> {
        Arc::new(Self {
            done: AtomicU64::new(0),
            total: AtomicU64::new(total),
            cancel: AtomicBool::new(false),
        })
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub size: u64,
    pub modified: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct PendingHostKey {
    pub key: Vec<u8>,
    pub fingerprint: String,
    pub algorithm: String,
}

#[derive(Debug)]
pub enum FileError {
    TrustRequired(PendingHostKey),
    ChangedHost(String),
    Permission(String),
    Authentication(String),
    SftpUnavailable(String),
    Cancelled,
    Other(String),
}

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TrustRequired(key) => write!(
                f,
                "Host key trust required: {} ({})",
                key.fingerprint, key.algorithm
            ),
            Self::Cancelled => f.write_str("Transfer cancelled."),
            Self::ChangedHost(message)
            | Self::Permission(message)
            | Self::Authentication(message)
            | Self::SftpUnavailable(message)
            | Self::Other(message) => f.write_str(message),
        }
    }
}

pub fn list_local(path: &Path) -> Result<Vec<Entry>, FileError> {
    let mut entries = Vec::new();
    let items = fs::read_dir(path).map_err(|error| classify_io(error, path))?;
    for item in items {
        let item = item.map_err(|error| classify_io(error, path))?;
        let item_path = item.path();
        let metadata =
            fs::symlink_metadata(&item_path).map_err(|error| classify_io(error, &item_path))?;
        let name = item.file_name().to_string_lossy().into_owned();
        entries.push(Entry {
            path: item_path,
            name,
            is_dir: metadata.is_dir(),
            is_symlink: metadata.file_type().is_symlink(),
            size: metadata.len(),
            modified: metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|time| time.as_secs()),
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(entries)
}

pub fn list_remote(
    profile: &ServerProfile,
    data_dir: &Path,
    path: Option<&Path>,
    accepted: Option<&PendingHostKey>,
) -> Result<(String, Vec<Entry>), FileError> {
    let (session, sftp) = connect(profile, data_dir, accepted)?;
    let home = sftp
        .realpath(Path::new("."))
        .map_err(|error| classify_ssh(error, "Could not read the remote home directory"))?;
    let path = path.unwrap_or(&home);
    let mut entries = sftp
        .readdir(path)
        .map_err(|error| classify_ssh(error, "Could not read this remote folder"))?
        .into_iter()
        .filter_map(|(path, stat)| {
            let name = path.file_name()?.to_string_lossy().into_owned();
            let mode = stat.perm.unwrap_or(0);
            let is_symlink = mode & 0o170000 == 0o120000;
            Some(Entry {
                path,
                name,
                is_dir: stat.is_dir() && !is_symlink,
                is_symlink,
                size: stat.size.unwrap_or(0),
                modified: stat.mtime,
            })
        })
        .collect::<Vec<_>>();
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    drop(session);
    Ok((home.to_string_lossy().into_owned(), entries))
}

pub fn make_remote_dir(
    profile: &ServerProfile,
    data_dir: &Path,
    path: &Path,
) -> Result<(), FileError> {
    let (_session, sftp) = connect(profile, data_dir, None)?;
    sftp.mkdir(path, 0o755)
        .map_err(|error| classify_ssh(error, "Could not create remote folder"))
}

pub fn rename_remote(
    profile: &ServerProfile,
    data_dir: &Path,
    from: &Path,
    to: &Path,
) -> Result<(), FileError> {
    let (_session, sftp) = connect(profile, data_dir, None)?;
    if sftp.lstat(to).is_ok() {
        return Err(FileError::Other(format!(
            "Destination already exists: {}. Rename or move to another folder first.",
            to.display()
        )));
    }
    sftp.rename(from, to, None)
        .map_err(|error| classify_ssh(error, "Could not rename remote item"))
}

pub fn delete_remote(
    profile: &ServerProfile,
    data_dir: &Path,
    path: &Path,
) -> Result<(), FileError> {
    let (_session, sftp) = connect(profile, data_dir, None)?;
    remove_remote_tree(&sftp, path)
}

pub fn create_local_dir(path: &Path) -> Result<(), FileError> {
    fs::create_dir(path).map_err(|error| classify_io(error, path))
}

pub fn rename_local(from: &Path, to: &Path) -> Result<(), FileError> {
    if fs::symlink_metadata(to).is_ok() {
        return Err(FileError::Other(format!(
            "Destination already exists: {}. Rename or move to another folder first.",
            to.display()
        )));
    }
    fs::rename(from, to).map_err(|error| classify_io(error, from))
}

pub fn delete_local(path: &Path) -> Result<(), FileError> {
    trash::delete(path)
        .map_err(|error| FileError::Other(format!("Could not move item to Trash: {error}")))
}

pub fn upload_path(
    profile: &ServerProfile,
    data_dir: &Path,
    source: &Path,
    remote_dir: &Path,
    progress: Option<&TransferProgress>,
) -> Result<PathBuf, FileError> {
    let (_session, sftp) = connect(profile, data_dir, None)?;
    let source_meta = fs::symlink_metadata(source).map_err(|error| classify_io(error, source))?;
    if source_meta.file_type().is_symlink() {
        return Err(FileError::Other(
            "Symbolic links are not followed during upload.".into(),
        ));
    }
    let name = safe_name(
        source
            .file_name()
            .ok_or_else(|| FileError::Other("Choose a file or folder to upload.".into()))?,
    )?;
    let destination = remote_dir.join(name);
    if sftp.lstat(&destination).is_ok() {
        return Err(FileError::Other(format!(
            "Destination already exists: {}. Choose another folder or rename the item first.",
            destination.display()
        )));
    }
    if let Some(progress) = progress {
        if !source_meta.is_dir() {
            progress.total.store(source_meta.len(), Ordering::Relaxed);
        }
    }
    let stage = remote_dir.join(format!(".sshpilot-{}.partial", uuid::Uuid::new_v4()));
    let result = upload_tree(&sftp, source, &stage, progress);
    if let Err(error) = result {
        let _ = remove_remote_tree(&sftp, &stage);
        if progress.is_some_and(TransferProgress::is_cancelled) {
            return Err(FileError::Cancelled);
        }
        return Err(error);
    }
    sftp.rename(&stage, &destination, None).map_err(|error| {
        let _ = remove_remote_tree(&sftp, &stage);
        classify_ssh(error, "Could not publish uploaded item")
    })?;
    Ok(destination)
}

pub fn download_path(
    profile: &ServerProfile,
    data_dir: &Path,
    remote_source: &Path,
    local_dir: &Path,
    progress: Option<&TransferProgress>,
) -> Result<PathBuf, FileError> {
    let (_session, sftp) = connect(profile, data_dir, None)?;
    let local_dir = local_dir
        .canonicalize()
        .map_err(|error| classify_io(error, local_dir))?;
    let name = safe_name(
        remote_source
            .file_name()
            .ok_or_else(|| FileError::Other("Choose a file or folder to download.".into()))?,
    )?;
    let destination = local_dir.join(name);
    if fs::symlink_metadata(&destination).is_ok() {
        return Err(FileError::Other(format!(
            "Destination already exists: {}. Choose another folder or rename the item first.",
            destination.display()
        )));
    }
    let stage = local_dir.join(format!(".sshpilot-{}.partial", uuid::Uuid::new_v4()));
    let initial_stat = sftp
        .lstat(remote_source)
        .map_err(|error| classify_ssh(error, "Could not inspect remote item"))?;
    if let Some(progress) = progress {
        if initial_stat.is_file() {
            progress
                .total
                .store(initial_stat.size.unwrap_or(0), Ordering::Relaxed);
        }
    }
    let result = download_tree(&sftp, remote_source, &stage, initial_stat, progress);
    if let Err(error) = result {
        let _ = remove_local_tree(&stage);
        if progress.is_some_and(TransferProgress::is_cancelled) {
            return Err(FileError::Cancelled);
        }
        return Err(error);
    }
    fs::rename(&stage, &destination).map_err(|error| {
        let _ = remove_local_tree(&stage);
        classify_io(error, &destination)
    })?;
    Ok(destination)
}

fn upload_tree(
    sftp: &Sftp,
    local: &Path,
    remote: &Path,
    progress: Option<&TransferProgress>,
) -> Result<(), FileError> {
    let metadata = fs::symlink_metadata(local).map_err(|error| classify_io(error, local))?;
    if metadata.file_type().is_symlink() {
        return Err(FileError::Other(
            "Symbolic links are not followed during upload.".into(),
        ));
    }
    if metadata.is_dir() {
        sftp.mkdir(remote, 0o755)
            .map_err(|error| classify_ssh(error, "Could not create remote folder"))?;
        for item in fs::read_dir(local).map_err(|error| classify_io(error, local))? {
            let item = item.map_err(|error| classify_io(error, local))?;
            let file_name = item.file_name();
            let name = safe_name(&file_name)?;
            upload_tree(sftp, &item.path(), &remote.join(name), progress)?;
        }
    } else {
        let mut input = fs::File::open(local).map_err(|error| classify_io(error, local))?;
        let mut output = sftp
            .create(remote)
            .map_err(|error| classify_ssh(error, "Could not create remote file"))?;
        copy_buffered(&mut input, &mut output, progress)
            .map_err(|error| classify_io(error, local))?;
        output
            .flush()
            .map_err(|error| FileError::Other(format!("Could not finish remote file: {error}")))?;
    }
    Ok(())
}

fn download_tree(
    sftp: &Sftp,
    remote: &Path,
    local: &Path,
    stat: ssh2::FileStat,
    progress: Option<&TransferProgress>,
) -> Result<(), FileError> {
    let mode = stat.perm.unwrap_or(0);
    if mode & 0o170000 == 0o120000 {
        return Err(FileError::Other(
            "Symbolic links are not followed during download.".into(),
        ));
    }
    if mode & 0o170000 == 0o040000 {
        fs::create_dir(local).map_err(|error| classify_io(error, local))?;
        for (child, child_stat) in sftp
            .readdir(remote)
            .map_err(|error| classify_ssh(error, "Could not read remote folder"))?
        {
            let name = safe_name(child.file_name().ok_or_else(|| {
                FileError::Other("Remote server returned an invalid filename.".into())
            })?)?;
            download_tree(sftp, &child, &local.join(name), child_stat, progress)?;
        }
    } else {
        let mut input = sftp
            .open(remote)
            .map_err(|error| classify_ssh(error, "Could not read remote file"))?;
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(local)
            .map_err(|error| classify_io(error, local))?;
        copy_buffered(&mut input, &mut output, progress)
            .map_err(|error| classify_io(error, local))?;
        output.flush().map_err(|error| classify_io(error, local))?;
    }
    Ok(())
}

// libssh2's SFTP handles are synchronous. Keep the working set fixed while avoiding
// the very small default copy buffer used by std::io::copy on some platforms.
const TRANSFER_BUFFER_SIZE: usize = 64 * 1024;

fn copy_buffered(
    reader: &mut impl Read,
    writer: &mut impl Write,
    progress: Option<&TransferProgress>,
) -> std::io::Result<u64> {
    let mut buffer = [0u8; TRANSFER_BUFFER_SIZE];
    let mut total = 0;
    loop {
        if progress.is_some_and(TransferProgress::is_cancelled) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "Transfer cancelled.",
            ));
        }
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            return Ok(total);
        }
        let mut written = 0;
        while written < count {
            let amount = writer.write(&buffer[written..count])?;
            if amount == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::WriteZero,
                    "failed to write transfer buffer",
                ));
            }
            written += amount;
        }
        if let Some(progress) = progress {
            progress.done.fetch_add(count as u64, Ordering::Relaxed);
        }
        total += count as u64;
    }
}

fn remove_local_tree(path: &Path) -> Result<(), FileError> {
    let metadata = fs::symlink_metadata(path).map_err(|error| classify_io(error, path))?;
    if metadata.file_type().is_symlink() || metadata.is_file() {
        fs::remove_file(path).map_err(|error| classify_io(error, path))
    } else {
        for item in fs::read_dir(path).map_err(|error| classify_io(error, path))? {
            remove_local_tree(&item.map_err(|error| classify_io(error, path))?.path())?;
        }
        fs::remove_dir(path).map_err(|error| classify_io(error, path))
    }
}

fn safe_name(name: &std::ffi::OsStr) -> Result<&std::ffi::OsStr, FileError> {
    let path = Path::new(name);
    if path.components().count() != 1 || path.file_name() != Some(name) || name.is_empty() {
        return Err(FileError::Other(
            "A file has an unsafe name and was blocked.".into(),
        ));
    }
    Ok(name)
}

pub fn remote_home(
    profile: &ServerProfile,
    data_dir: &Path,
    accepted: Option<&PendingHostKey>,
) -> Result<String, FileError> {
    let (_session, sftp) = connect(profile, data_dir, accepted)?;
    sftp.realpath(Path::new("."))
        .map(|path| path.to_string_lossy().into_owned())
        .map_err(|error| classify_ssh(error, "Could not read the remote home directory"))
}

fn connect(
    profile: &ServerProfile,
    data_dir: &Path,
    accepted: Option<&PendingHostKey>,
) -> Result<(Session, Sftp), FileError> {
    let addr = format!("{}:{}", profile.hostname, profile.port);
    let address = addr
        .to_socket_addrs()
        .map_err(|error| FileError::Other(format!("Could not resolve SSH host: {error}")))?
        .next()
        .ok_or_else(|| FileError::Other("SSH host did not resolve to an address".into()))?;
    let tcp = TcpStream::connect_timeout(&address, Duration::from_secs(12))
        .map_err(|error| FileError::Other(format!("Could not connect to SSH server: {error}")))?;
    tcp.set_read_timeout(Some(Duration::from_secs(30))).ok();
    tcp.set_write_timeout(Some(Duration::from_secs(30))).ok();
    let mut session = Session::new().map_err(|error| FileError::Other(error.to_string()))?;
    session.set_tcp_stream(tcp);
    session.set_timeout(30_000);
    session
        .handshake()
        .map_err(|error| FileError::Other(format!("SSH handshake failed: {error}")))?;
    let (key, key_type) = session
        .host_key()
        .ok_or_else(|| FileError::Other("SSH server did not provide a host key".into()))?;
    let fingerprint = session
        .host_key_hash(HashType::Sha256)
        .map(|hash| format!("SHA256:{}", STANDARD_NO_PAD.encode(hash)))
        .unwrap_or_else(|| "Fingerprint unavailable".into());
    let known_path = data_dir.join("sftp_known_hosts");
    fs::create_dir_all(data_dir).map_err(|error| FileError::Other(error.to_string()))?;
    if !known_path.exists() {
        fs::write(&known_path, "").map_err(|error| FileError::Other(error.to_string()))?;
    }
    let mut known = session
        .known_hosts()
        .map_err(|error| FileError::Other(error.to_string()))?;
    let home_known = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|home| home.join(".ssh/known_hosts"));
    if let Some(path) = home_known.filter(|path| path.exists()) {
        known.read_file(&path, KnownHostFileKind::OpenSSH).ok();
    }
    known
        .read_file(&known_path, KnownHostFileKind::OpenSSH)
        .map_err(|error| FileError::Other(format!("Could not read SSH known hosts: {error}")))?;
    let result = known.check_port(&profile.hostname, profile.port, key);
    match result {
        CheckResult::Match => {}
        CheckResult::Mismatch => {
            return Err(FileError::ChangedHost(format!(
                "The SSH host key for {}:{} has changed. Connection blocked to protect your files.",
                profile.hostname, profile.port
            )))
        }
        CheckResult::NotFound if accepted.is_some_and(|trusted| trusted.key == key) => {
            known
                .add(
                    &profile.hostname,
                    key,
                    "SSH Pilot SFTP",
                    KnownHostKeyFormat::from(key_type),
                )
                .map_err(|error| FileError::Other(error.to_string()))?;
            known
                .write_file(&known_path, KnownHostFileKind::OpenSSH)
                .map_err(|error| {
                    FileError::Other(format!("Could not save trusted host key: {error}"))
                })?;
        }
        CheckResult::NotFound => {
            return Err(FileError::TrustRequired(PendingHostKey {
                key: key.to_vec(),
                fingerprint,
                algorithm: format!("{key_type:?}"),
            }))
        }
        CheckResult::Failure => {
            return Err(FileError::Other("SSH host key verification failed.".into()))
        }
    }
    let auth_result: Result<(), String> = match profile.auth_method {
        AuthMethod::SshAgent => agent_auth(&session, &profile.username),
        AuthMethod::PrivateKey => {
            let Some(path) = profile.private_key_path.as_deref() else {
                return Err(FileError::Authentication(
                    "This profile has no private key selected.".into(),
                ));
            };
            session
                .userauth_pubkey_file(&profile.username, None, &expand_home(path), None)
                .map_err(|error| error.to_string())
        }
    };
    if let Err(error) = auth_result {
        return Err(FileError::Authentication(format!(
            "SSH authentication failed: {error}"
        )));
    }
    if !session.authenticated() {
        return Err(FileError::Authentication(
            "SSH authentication was rejected by the server.".into(),
        ));
    }
    let sftp = session.sftp().map_err(|error| {
        FileError::SftpUnavailable(format!(
            "The SSH server did not start its SFTP subsystem: {error}"
        ))
    })?;
    Ok((session, sftp))
}

fn agent_auth(session: &Session, username: &str) -> Result<(), String> {
    let mut agent = session.agent().map_err(|error| error.to_string())?;
    let socket = std::env::var_os("SSH_AUTH_SOCK")
        .map(PathBuf::from)
        .or_else(|| {
            #[cfg(target_os = "macos")]
            {
                std::process::Command::new("/bin/launchctl")
                    .args(["getenv", "SSH_AUTH_SOCK"])
                    .output()
                    .ok()
                    .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
                    .filter(|value| !value.is_empty())
                    .map(PathBuf::from)
            }
            #[cfg(not(target_os = "macos"))]
            {
                None
            }
        });
    if let Some(socket) = socket {
        agent
            .set_identity_path(&socket)
            .map_err(|error| error.to_string())?;
    }
    agent
        .connect()
        .and_then(|_| agent.list_identities())
        .map_err(|error| error.to_string())?;
    let identities = agent.identities().map_err(|error| error.to_string())?;
    if identities.is_empty() {
        return Err(
            "The SSH agent has no loaded keys. Add the key with `ssh-add`, or edit this SSH profile and choose Authentication → Private Key."
                .into(),
        );
    }
    let mut last_error = "No SSH agent identities are available.".to_owned();
    for identity in &identities {
        match agent.userauth(username, identity) {
            Ok(()) => return Ok(()),
            Err(error) => last_error = error.to_string(),
        }
    }
    Err(last_error)
}

fn remove_remote_tree(sftp: &Sftp, path: &Path) -> Result<(), FileError> {
    let stat = sftp
        .lstat(path)
        .map_err(|error| classify_ssh(error, "Could not inspect remote item"))?;
    let mode = stat.perm.unwrap_or(0);
    if mode & 0o170000 == 0o040000 {
        for (child, _) in sftp
            .readdir(path)
            .map_err(|error| classify_ssh(error, "Could not read remote folder"))?
        {
            if child
                .file_name()
                .is_some_and(|name| name != "." && name != "..")
            {
                remove_remote_tree(sftp, &child)?;
            }
        }
        sftp.rmdir(path)
            .map_err(|error| classify_ssh(error, "Could not delete remote folder"))
    } else {
        sftp.unlink(path)
            .map_err(|error| classify_ssh(error, "Could not delete remote file"))
    }
}

fn classify_io(error: std::io::Error, path: &Path) -> FileError {
    if error.kind() == std::io::ErrorKind::PermissionDenied {
        FileError::Permission(format!("Permission denied: {}", path.display()))
    } else {
        FileError::Other(format!("{}: {error}", path.display()))
    }
}

fn classify_ssh(error: ssh2::Error, context: &str) -> FileError {
    let message = format!("{context}: {error}");
    if error.code() == ssh2::ErrorCode::SFTP(3) {
        FileError::Permission(message)
    } else {
        FileError::Other(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_names_cannot_escape_destination() {
        assert!(safe_name(std::ffi::OsStr::new("..")).is_err());
        assert!(safe_name(std::ffi::OsStr::new("../outside")).is_err());
        assert!(safe_name(std::ffi::OsStr::new("nested/name")).is_err());
        assert_eq!(
            safe_name(std::ffi::OsStr::new("report.txt")).unwrap(),
            std::ffi::OsStr::new("report.txt")
        );
    }

    #[test]
    fn local_browser_lists_files_and_marks_symlinks_without_following_them() {
        let root = std::env::temp_dir().join(format!("sshpilot-files-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("note.txt"), b"hello").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("note.txt", root.join("note-link")).unwrap();
        let entries = list_local(&root).unwrap();
        assert!(entries
            .iter()
            .any(|entry| entry.name == "note.txt" && entry.size == 5));
        #[cfg(unix)]
        assert!(entries
            .iter()
            .any(|entry| entry.name == "note-link" && entry.is_symlink && !entry.is_dir));
        fs::remove_dir_all(root).unwrap();
    }
}
