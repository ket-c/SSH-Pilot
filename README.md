# SSHPilot

SSHPilot is a native Rust desktop app for routing selected local traffic through an SSH server. The UI is built with egui/eframe; it starts directly as a desktop binary and does not need Tauri, a WebView, Vue, Node.js, or a JavaScript runtime.

## Development

```sh
cargo run
```

Build an optimized binary with:

```sh
cargo build --release
```

On macOS, package an `.app` bundle and DMG with:

```sh
sh scripts/prepare-bundled-runtime.sh
sh scripts/package-macos.sh
sh scripts/create-macos-dmg.sh
```

The bundled Python runtime is verified against the upstream checksum and contains the pinned sshuttle release. The same Rust binary can be built for Windows and Linux with their respective Rust targets and native system libraries installed; packaging for those systems remains platform specific.

## Features

- Dashboard and SSH tunnel profile management
- SSH agent and private-key authentication, profile testing, connection and reconnect handling
- All traffic, IP, subnet, domain, and hybrid routing configuration
- Public IP, endpoint, and DNS diagnostics
- Structured activity logs with JSON export
- Launch-at-login and public-IP verification settings
- SQLite persistence and native file pickers

## Data compatibility

The native app keeps the identifier `com.sshpilot.app` and opens the existing SQLite database without conversion:

- macOS: `~/Library/Application Support/com.sshpilot.app/sshpilot.sqlite`
- Windows: `%APPDATA%\com.sshpilot.app\sshpilot.sqlite`
- Linux: `$XDG_DATA_HOME/com.sshpilot.app/sshpilot.sqlite` (or `~/.local/share/com.sshpilot.app/sshpilot.sqlite`)

## Implementation notes

The database repositories, models, SSH client, sshuttle process backend, routing backend, and platform launch-at-login integrations are Rust code reused by the native UI. Async SSH and network operations run on Tokio workers. Native dialogs use `rfd`.

The app uses a native dark theme with monospace typography, sidebar navigation, a resizable window sized to 60% of the monitor, profile table/forms, routing controls, diagnostics, and logs. Tray behavior and a signed installer still require platform-specific implementation/verification.
