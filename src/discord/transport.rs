use std::io::{Read, Write};

use crate::discord::DiscordError;

pub trait Transport: Read + Write + Send {}
impl<T: Read + Write + Send> Transport for T {}

fn is_ipc_disabled() -> bool {
    std::env::var("AGENT_PRESENCE_IPC_DISABLED")
        .map(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

#[cfg(windows)]
pub fn connect() -> Result<Box<dyn Transport>, DiscordError> {
    use std::fs::OpenOptions;

    if is_ipc_disabled() {
        return Err(DiscordError::NotRunning);
    }

    for idx in 0..10 {
        let path = format!(r"\\.\pipe\discord-ipc-{idx}");
        if let Ok(pipe) = OpenOptions::new().read(true).write(true).open(path) {
            return Ok(Box::new(pipe));
        }
    }

    Err(DiscordError::NotRunning)
}

#[cfg(unix)]
pub fn connect() -> Result<Box<dyn Transport>, DiscordError> {
    if is_ipc_disabled() {
        return Err(DiscordError::NotRunning);
    }

    if let Some(stream) = connect_unix_socket() {
        return Ok(Box::new(stream));
    }

    if is_wsl() {
        return connect_wsl_pipe_bridge();
    }

    Err(DiscordError::NotRunning)
}

#[cfg(unix)]
fn connect_unix_socket() -> Option<std::os::unix::net::UnixStream> {
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;

    let mut dirs: Vec<PathBuf> = Vec::new();
    for key in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                let base = PathBuf::from(trimmed);
                if key == "XDG_RUNTIME_DIR" {
                    dirs.push(base.join("app").join("com.discordapp.Discord"));
                    dirs.push(base.join("snap.discord"));
                }
                dirs.push(base);
            }
        }
    }
    dirs.push(PathBuf::from("/tmp"));

    for dir in dirs {
        for idx in 0..10 {
            let candidate = dir.join(format!("discord-ipc-{idx}"));
            if candidate.exists() {
                if let Ok(stream) = UnixStream::connect(&candidate) {
                    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                    let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(5)));
                    return Some(stream);
                }
            }
        }
    }

    None
}

#[cfg(unix)]
pub fn is_wsl() -> bool {
    if std::env::var("WSL_DISTRO_NAME")
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false)
    {
        return true;
    }

    std::fs::read_to_string("/proc/version")
        .map(|content| content.to_ascii_lowercase().contains("microsoft"))
        .unwrap_or(false)
}

#[cfg(unix)]
struct ChildBridgeTransport {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    stdout: std::process::ChildStdout,
}

#[cfg(unix)]
impl Read for ChildBridgeTransport {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.stdout.read(buf)
    }
}

#[cfg(unix)]
impl Write for ChildBridgeTransport {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.stdin.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stdin.flush()
    }
}

#[cfg(unix)]
impl Drop for ChildBridgeTransport {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(unix)]
fn connect_wsl_pipe_bridge() -> Result<Box<dyn Transport>, DiscordError> {
    use std::path::PathBuf;
    use std::process::{Command, Stdio};

    let exe_candidate = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|dir| dir.join("agent-presence.exe")))
        .filter(|p| p.exists())
        .or_else(|| Some(PathBuf::from("agent-presence.exe")))
        .ok_or(DiscordError::WslBridgeMissing)?;

    let mut child = Command::new(&exe_candidate)
        .arg("pipe-bridge")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| DiscordError::WslBridgeMissing)?;

    let stdin = child.stdin.take().ok_or(DiscordError::WslBridgeMissing)?;
    let stdout = child.stdout.take().ok_or(DiscordError::WslBridgeMissing)?;

    Ok(Box::new(ChildBridgeTransport {
        child,
        stdin,
        stdout,
    }))
}
