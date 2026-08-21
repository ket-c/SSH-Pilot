pub fn set_auto_launch(enabled: bool) -> std::io::Result<()> {
    let home = std::env::var_os("HOME")
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "HOME is not set"))?;
    let directory = std::path::PathBuf::from(home).join("Library/LaunchAgents");
    let file = directory.join("com.sshpilot.app.plist");
    if !enabled {
        if file.exists() {
            std::fs::remove_file(file)?;
        }
        return Ok(());
    }

    std::fs::create_dir_all(&directory)?;
    let executable = std::env::current_exe()?;
    let executable = xml_escape(&executable.to_string_lossy());
    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\"><dict>\n\
         <key>Label</key><string>com.sshpilot.app</string>\n\
         <key>ProgramArguments</key><array><string>{executable}</string></array>\n\
         <key>RunAtLoad</key><true/>\n\
         </dict></plist>\n"
    );
    std::fs::write(file, plist)
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
