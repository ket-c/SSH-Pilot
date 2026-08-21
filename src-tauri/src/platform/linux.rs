pub const ROUTING_BACKEND_NAME: &str = "linux-nftables-iproute";

pub fn set_auto_launch(enabled: bool) -> std::io::Result<()> {
    let home = std::env::var_os("HOME")
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "HOME is not set"))?;
    let directory = std::path::PathBuf::from(home).join(".config/autostart");
    let file = directory.join("sshpilot.desktop");
    if !enabled {
        if file.exists() {
            std::fs::remove_file(file)?;
        }
        return Ok(());
    }
    std::fs::create_dir_all(&directory)?;
    let executable = std::env::current_exe()?;
    std::fs::write(
        file,
        format!(
            "[Desktop Entry]\nType=Application\nName=SSHPilot\nExec=\"{}\"\nX-GNOME-Autostart-enabled=true\n",
            executable.to_string_lossy().replace('"', "\\\"")
        ),
    )
}
