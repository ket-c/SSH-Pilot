# SSHPilot

SSHPilot is a Tauri 2 desktop application for routing local development traffic through an SSH server, using the Stitch TunnelVault UI export as the visual source of truth.

## Stack

- Tauri 2 desktop shell
- Vue 3, TypeScript, Vite
- Pinia stores and Vue Router
- Tailwind CSS with Stitch design tokens
- Rust backend with modular commands, SSH, tunnel, routing, credentials, database, logging, and platform layers
- SQLite for local profiles/settings/history
- System OpenSSH authentication via SSH agent, macOS Keychain, or a selected private key

## Project Structure

```text
src/
  assets/              Global CSS and design-system styles
  components/
    layout/            Sidebar and top bar shell
    tunnel/            Tunnel, profile, routing, logs, and status components
    ui/                Generic panel/status primitives
  layouts/             Routed app layout
  router/              Vue Router setup
  services/            Tauri command/event bridge
  stores/              Pinia stores for connection, servers, routing, settings, logs
  types/               Shared TypeScript models
  utils/               Formatting helpers
  views/               Dashboard, Servers, ServerForm, Routing, Dev Tools, Logs, Settings, Onboarding

src-tauri/
  migrations/          SQLite migrations
  src/
    commands/          Tauri command handlers
    credentials/       Secure credential abstraction
    database/          SQLite access and repositories
    errors/            Typed backend errors
    logs/              Structured log buffer
    models/            Serializable Rust response models
    platform/          macOS, Linux, Windows networking boundaries
    routing/           RoutingBackend trait and manager
    ssh/               OpenSSH integration boundaries
    tunnel/            TunnelBackend trait, manager, sshuttle MVP backend
```

## Development

```bash
npm install
npm run build
cd src-tauri
cargo check
```

For interactive development:

```bash
npm run tauri:dev
```

## Packaging

The macOS package includes its own pinned Python runtime and sshuttle installation. Prepare the runtime and build the installer with:

```bash
npm run tauri:build
```

`tauri:build` runs `scripts/prepare-bundled-runtime.sh`, verifies the downloaded Python archive against the release checksum, installs the pinned sshuttle version into it, and bundles the resulting runtime as a Tauri resource. It then creates a DMG without Finder automation so packaging also works in headless build environments. The remote SSH server still needs Python 3.9 or newer, as required by sshuttle.

## Stitch Import Guidance

The Stitch export lives outside the repo at `/Users/k-w-a-k-u/Downloads/stitch_ssh_pilot`. Each screen has `code.html` and `screen.png`. The implementation should continue to use those files as reference material, then refactor each screen into Vue SFCs instead of copying full HTML pages into a single component.

Current recreated screens:

- Dashboard
- SSH Tunnels
- New SSH Tunnel
- Routing Configuration
- Developer Tools
- Logs
- Settings
- Onboarding

## Backend Status

The backend currently provides the production-oriented module structure and command surface. The tunnel manager uses an MVP placeholder `SshuttleBackend` that tracks state through the same trait that a real process-managed sshuttle backend will implement next. Routing and privileged networking are similarly isolated behind `RoutingBackend` so platform-specific implementations can be added without changing the Vue frontend.
# SSH-Pilot
