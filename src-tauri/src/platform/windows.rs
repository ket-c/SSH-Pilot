pub const ROUTING_BACKEND_NAME: &str = "windows-wfp-service";

pub fn set_auto_launch(enabled: bool) -> std::io::Result<()> {
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    let mut command = std::process::Command::new("reg");
    if enabled {
        let executable = std::env::current_exe()?;
        command.args([
            "add",
            key,
            "/v",
            "SSHPilot",
            "/t",
            "REG_SZ",
            "/d",
            &executable.to_string_lossy(),
            "/f",
        ]);
    } else {
        command.args(["delete", key, "/v", "SSHPilot", "/f"]);
    }
    let output = command.output()?;
    if enabled && !output.status.success() {
        return Err(std::io::Error::other(
            String::from_utf8_lossy(&output.stderr).to_string(),
        ));
    }
    Ok(())
}
