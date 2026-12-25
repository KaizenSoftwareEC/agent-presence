# agent-presence

[![CI](https://github.com/KaizenSoftwareEC/agent-presence/actions/workflows/ci.yml/badge.svg)](https://github.com/KaizenSoftwareEC/agent-presence/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/KaizenSoftwareEC/agent-presence)](https://github.com/KaizenSoftwareEC/agent-presence/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Built%20with-Rust-orange.svg)](https://www.rust-lang.org)

Cross-platform **Discord Rich Presence** daemon for AI coding agents — written in pure Rust for **Linux, macOS, Windows, and WSL**.

Works globally in **any** terminal, multiplexer, or editor (tmux, Zellij, Ghostty, Windows Terminal, VS Code, Herdr, etc.) by detecting running AI coding agent processes directly.

## Preview

<p align="center">
  <img src="docs/assets/preview-card.png" alt="Agent Presence Discord profile card" width="360" />
</p>

## Supported Agents (Built-in)

- Antigravity (`agy`, `antigravity`, `antigravity-cli`)
- Claude Code (`claude`)
- OpenCode (`opencode`)
- Codex CLI (`codex`)
- Pi Agent (`pi`)
- Kimi CLI (`kimi`)
- Gemini CLI (`gemini`)
- Aider (`aider`)
- Goose (`goose`)
- Amp (`amp`)
- Grok CLI (`grok`)
- Qwen Code (`qwen`)
- Cursor (`cursor`, `cursor-agent`)
- Windsurf (`windsurf`)
- Cline (`cline`)

Need another agent? Add it to `agents.toml` — no recompilation required. See [`agents.example.toml`](agents.example.toml).

## Installation

Both installers automatically start the daemon and configure autostart (shell profile on Unix/WSL, Startup shortcut on Windows). Set `AGENT_PRESENCE_NO_AUTOSTART=1` to skip autostart configuration.

### Linux / macOS / WSL

```bash
curl -fsSL https://raw.githubusercontent.com/KaizenSoftwareEC/agent-presence/main/scripts/install.sh | sh
```

Installs to `~/.local/bin` by default (override with `AGENT_PRESENCE_INSTALL_DIR`). On WSL, it also downloads `agent-presence.exe` alongside the Linux binary for the zero-config Windows pipe bridge.

### Windows (PowerShell)

```powershell
irm https://raw.githubusercontent.com/KaizenSoftwareEC/agent-presence/main/scripts/install.ps1 | iex
```

Installs to `%LOCALAPPDATA%\agent-presence\bin` by default (override with `AGENT_PRESENCE_INSTALL_DIR`).

### Build from source (Cargo)

```bash
cargo install --git https://github.com/KaizenSoftwareEC/agent-presence
```

Prebuilt binaries are also available on [GitHub Releases](https://github.com/KaizenSoftwareEC/agent-presence/releases).

## Discord Application Setup

Official releases can bundle a default public Discord Application ID (`DEFAULT_CLIENT_ID` in `src/config/mod.rs`).

If you are building from source or want a custom app name/icons:

1. Go to the [Discord Developer Portal](https://discord.com/developers/applications) and create an application (no bot token required — only the public **Application ID**).
2. Configure it:

```bash
agent-presence config set-client-id YOUR_APPLICATION_ID
```

Or set `AGENT_PRESENCE_CLIENT_ID` / `DISCORD_CLIENT_ID` in your environment.

### Optional Rich Presence Asset Keys

Upload art assets in your Discord application matching these keys:

- Agent icons: `agy`, `claude`, `opencode`, `codex`, `pi`, `kimi`, `gemini`, `aider`, `goose`, `amp`, `grok`, `qwen`, `cursor-agent`, `windsurf`, `cline`
- Status badges: `status-working`, `status-idle`

## WSL Support (Zero `npiperelay` / `socat`)

When running inside WSL and no local Unix socket (`discord-ipc-0`) is found, `agent-presence` automatically spawns the companion `agent-presence.exe pipe-bridge` via WSL interop to relay Discord IPC frames directly to Windows Named Pipes (`\\.\pipe\discord-ipc-{0..9}`).

Keep `agent-presence.exe` next to the Linux binary (handled automatically by `scripts/install.sh` on WSL) or in `PATH`.

## Usage

```bash
# Preview detected agents and Discord presence text
agent-presence detect
agent-presence detect --json

# Run daemon in the background (detached)
agent-presence start

# Or run in the foreground
agent-presence run

# Check status / stop / toggle privacy mode
agent-presence status
agent-presence toggle-privacy
agent-presence stop

# Manage configuration
agent-presence config path
agent-presence config show
```

## Privacy

- Toggle live masking anytime: `agent-presence toggle-privacy` (changes take effect on the next poll without restarting).
- Hide specific repositories via `hidden_projects = ["secret-repo"]` in `config.toml`.
- Active Git branch is displayed automatically (e.g. `in agent-presence (main)`) and hidden when privacy mode is enabled; disable it with `show_branch = false`.
- See [`config.example.toml`](config.example.toml) for all options.

## Contributing

Contributions are welcome — especially new AI coding agent rules and icon assets. See [`CONTRIBUTING.md`](CONTRIBUTING.md).

## License

MIT © [KaizenSoftwareEC](https://github.com/KaizenSoftwareEC)
