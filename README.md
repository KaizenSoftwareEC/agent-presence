# agent-presence

Cross-platform **Discord Rich Presence** daemon for AI coding agents — written in pure Rust for **Linux, macOS, Windows, and WSL**, with optional **Herdr** enrichment.

Works in **any** terminal (Herdr, tmux, Zellij, Ghostty, Windows Terminal, VS Code) by detecting running AI agents directly, and automatically enriches status (`working`, `idle`, `blocked`, focused workspace) when [Herdr](https://github.com/herdrdev/herdr) is active.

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
- Cursor Agent (`cursor-agent`)
- Cline (`cline`)

Need another agent? Add it to `agents.toml` — no recompilation required. See [`agents.example.toml`](agents.example.toml).

## Installation

### Option 1: Herdr Plugin (Recommended for Herdr users)

```bash
herdr plugin install KaizenSoftwareEC/agent-presence
```

Herdr runs the installer script automatically, registers the `[[startup]]` hook, and exposes plugin actions (`start`, `stop`, `status`, `toggle-privacy`).

### Option 2: Standalone (Any Terminal)

Build from source:

```bash
cargo install --git https://github.com/KaizenSoftwareEC/agent-presence
```

Or download a prebuilt binary from [GitHub Releases](https://github.com/KaizenSoftwareEC/agent-presence/releases).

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

- Agent icons: `agy`, `claude`, `opencode`, `codex`, `pi`, `kimi`, `gemini`, `aider`, `goose`, `amp`, `grok`, `qwen`, `cursor-agent`, `cline`
- Status badges: `status-working`, `status-idle`, `status-blocked`, `status-done`, `herdr`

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
- See [`config.example.toml`](config.example.toml) for all options.

## License

MIT © [KaizenSoftwareEC](https://github.com/KaizenSoftwareEC)
