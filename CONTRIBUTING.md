# Contributing to agent-presence

Contributions are welcome! Here is the fastest way to add a new AI coding agent or submit a fix.

## Adding a New AI Coding Agent

1. Open `src/domain/catalog.rs` and add an `AgentRule` entry to `AgentCatalog::builtin()`:

```rust
AgentRule {
    id: "my-agent".into(),
    display_name: "My Agent".into(),
    asset_key: "my-agent".into(),
    process_names: vec!["my-agent".into()],
    cmdline_tokens: vec!["my-agent".into()],
    package_dirs: Vec::new(),
    exclude_cmdline_tokens: Vec::new(),
},
```

2. Keep process names and tokens **exact** to avoid false positives on short names (for example, `pi` must never match `pip`, `ping`, or `pipewire`).
3. Add a unit test in `src/domain/catalog.rs` covering the new process name (and Windows `.exe` stem if applicable).
4. Match standalone CLI/agent processes, not desktop IDE main binaries (e.g. `cursor-agent` CLI, not `Cursor.exe`). For scripts whose filename is generic (`cli.js`), use `package_dirs` (slash-normalized directory fragments) or distinctive `cmdline_tokens` for the package directory. Use `exclude_cmdline_tokens` to rule out non-agent tools sharing a short binary name. Confirm Electron helper subprocesses remain ignored by `is_electron_helper` in `src/detector/process.rs`.
5. Optionally mention the new agent and its `asset_key` in `README.md`.

## Local Checks

Before opening a pull request, run the exact checks enforced by CI:

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

If you change `Cargo.toml`, commit the updated `Cargo.lock` in the same PR.

## Pull Requests

- Keep changes focused and small.
- Use [Conventional Commits](https://www.conventionalcommits.org/) (e.g., `feat: add support for ...`, `fix: ...`, `docs: ...`).
- Never commit secrets or personal Discord tokens.
