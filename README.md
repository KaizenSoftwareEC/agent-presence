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

- Antigravity CLI (`agy`, `antigravity-cli`)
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
- Cursor CLI (`cursor-agent`)
- Cline standalone CLI (`cline`)

Need another agent? Add it to `agents.toml` — no recompilation required. See [`agents.example.toml`](agents.example.toml).

### How detection works and what it does not claim

- **CLI vs desktop IDE:** IDE main binaries (`Cursor`/`Cursor.exe`, `Windsurf`, `Antigravity` IDE process) are **not** treated as standalone agent CLIs, avoiding a false "agent working" state whenever an editor is merely open. Cline listed above matches its standalone `cline` CLI (Cline running as a VS Code extension inside `extensionHost` is not a separate process). Windsurf is no longer matched by default because its main process is the IDE; you can add custom rules in `agents.toml` if you have a specific wrapper binary.
- **Process-name and wrapper matching:** exact binary stem match (`process_names`, `.exe`/`.cmd`/`.bat`/`.ps1` normalized), or wrapper runtimes (`node`, `bun`, `deno`, `python`/`python3`/`python3.x`, `sh`/`bash`/`zsh`, `cmd`, `powershell`/`pwsh`) using the interpreter's script entrypoint. Wrapper matching skips flag values (so `--model codex` does not false-match), ignores later arguments passed to the script, ignores inline `-e`/`-c` code strings, and matches script filename stems, explicit `package_dirs` fragments (e.g. `@anthropic-ai/claude-code/` so npm `cli.js` works), and immediate package directories. `exclude_cmdline_tokens` rejects early arguments of lookalike binaries (e.g. `goose` database migrations).
- **Instance deduplication and session identity:** a wrapper process and its child agent binary of the same rule collapse into **one** detected instance (an ancestor matched by the same rule id wins), while independent instances count separately. `last_active` is tracked per `(pid, start_time)` so PID reuse does not inherit an old activity grace window. `activity_score` is derived from whole-subtree CPU (covering `agent -> sh -> cargo -> rustc` chains).
- **`Working` / `Idle` status is heuristic:** only process/CPU-derived `Working` and `Idle` exist today. Low CPU while a model streams tokens or waits for approval can look `Idle`, and background build/server children can look `Working`. Real lifecycle states (`Thinking`, `Executing tools`, `Waiting for approval`, `Completed`, `Failed`) require agent hooks/events, planned for later adapter integration — process presence is not mislabeled as those states.
- **Stable primary and timer:** `agents` and candidate tie-breaks are deterministic (`pid`-sorted, lowest PID on full tie). Primary selection is sticky while the current primary is `Working` so CPU noise does not flip icons/projects. Multi-agent name text is deterministic (primary first, then next rule `id` alphabetically). The elapsed timer (`show_elapsed`) starts at the primary process's `start_time` and stays stable until the primary `(pid, start_time)` changes.
- **CLI `detect` and `--json`:** `agent-presence detect` samples CPU twice (250 ms apart) so one-shot runs can report `Working` instead of always `Idle` (sysinfo needs two samples). `detect --json` includes `start_time`, `activity_score` and `last_active_age_secs` alongside the previous fields.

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

`client_id` must be 17–20 decimal digits. It can also be set via `AGENT_PRESENCE_CLIENT_ID` or `DISCORD_CLIENT_ID` in your environment.

### Asset behavior

For icons to render on your Discord card, `large_image`/`small_image` keys must exist in the Discord application matching your `client_id` (use a custom Discord application with your own icons if you add custom `asset_key` values in `agents.toml`). Note that Discord IPC may still accept `SET_ACTIVITY` for an unknown asset key without returning an error (the icon simply does not render; verified against live Discord IPC). If Discord *does* reject a presence update with an IPC `ERROR` response, the daemon retries once without icons for the rest of that connection and reports real errors in `agent-presence status` and in the log file.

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
agent-presence status --json
agent-presence toggle-privacy
agent-presence stop

# Manage configuration
agent-presence config path
agent-presence config show
```

### Daemon lifecycle, diagnostics and logs

- **Single instance:** the daemon holds an OS-level lock (`daemon.lock` in its state directory) and verifies PID + process start time + executable name. A second `run` fails with `already running`, and `stop` never kills an unrelated process that reused an old PID.
- **Graceful stop:** on Linux/macOS `stop` sends `SIGTERM` so the daemon clears Discord presence and closes IPC cleanly (escalating to `SIGKILL` only after 3s). On Windows `stop` verifies identity and terminates the process.
- **State directory:** Linux `$XDG_STATE_HOME/agent-presence` (or `~/.local/state/agent-presence`); Windows `%LOCALAPPDATA%\agent-presence`; macOS `~/Library/Application Support/agent-presence` (not `Caches`). Override with `AGENT_PRESENCE_STATE_DIR`.
- **Persistent logs:** `run` writes daily-rotated plain-text (non-ANSI) logs keeping 7 files via `tracing-appender` to `<state_dir>/logs` on Linux/Windows and `~/Library/Logs/agent-presence` on macOS. Override with `AGENT_PRESENCE_LOGS_DIR`. Set `RUST_LOG` (default `info`) for log filtering.
- **`status.json` and `status`:** the daemon writes an atomic `<state_dir>/status.json` snapshot (schema version 1) with connection state, last confirmed sync time, agent count, redacted project labels (never `cwd`) and config reload errors. `status`/`status --json` merge it and set `unresponsive: true` if the snapshot is stale.
- **Test/offline switch:** `AGENT_PRESENCE_IPC_DISABLED=1` prevents connecting to Discord IPC (useful for integration tests and reporter-only experiments).

## Privacy

- Toggle live masking anytime: `agent-presence toggle-privacy` (changes take effect on the next poll without restarting, preserves TOML comments via atomic edit, and uses 0600 permissions on Unix).
- Hide specific repositories via `hidden_projects = ["secret-repo"]` in `config.toml` (case-insensitive match on displayed project name).
- Active Git branch is displayed automatically (e.g. `in agent-presence (main)`) and hidden when privacy mode is enabled; disable it with `show_branch = false`.
- **Fail-closed configuration:**
  - Unknown keys (for example a typo like `privacy_mod = true`) are rejected with a validation error naming the key instead of being silently ignored.
  - If hot reload encounters invalid TOML or unknown keys, the daemon **keeps its previous valid configuration** in memory.
  - If the config file is already invalid on cold start, the daemon starts with a safe private fallback (`privacy_mode = true`, `show_branch = false`) and reports `config_loaded_ok: false` / `config_error` in `status` and `status.json`.
  - `config.toml` writes are atomic (temp file + rename). Note that configs with unknown keys now fail validation — run `agent-presence config show` or check `agent-presence status` to see the offending key.
- See [`config.example.toml`](config.example.toml) for all options.

## Contributing

Contributions are welcome — especially new AI coding agent rules and icon assets. See [`CONTRIBUTING.md`](CONTRIBUTING.md).

## License

MIT © [KaizenSoftwareEC](https://github.com/KaizenSoftwareEC)
