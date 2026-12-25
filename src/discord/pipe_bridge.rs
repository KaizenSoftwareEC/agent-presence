use crate::discord::DiscordError;

/// Runs a framed Discord IPC relay between stdin/stdout and Windows named pipe
/// `\\.\pipe\discord-ipc-{0..9}`. Invoked automatically by the WSL Linux binary
/// via WSL interop so users never need `npiperelay` or `socat`.
#[cfg(windows)]
pub fn run_pipe_bridge() -> Result<(), DiscordError> {
    use std::fs::OpenOptions;
    use std::io::{self, Read, Write};

    use crate::discord::{read_frame, write_raw_frame};

    let mut pipe = (0..10)
        .find_map(|idx| {
            let path = format!(r"\\.\pipe\discord-ipc-{idx}");
            OpenOptions::new().read(true).write(true).open(path).ok()
        })
        .ok_or(DiscordError::NotRunning)?;

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut stdin_lock = stdin.lock();
    let mut stdout_lock = stdout.lock();

    loop {
        match read_frame(&mut stdin_lock) {
            Ok((opcode, payload)) => {
                write_raw_frame(&mut pipe, opcode, &payload)?;
                pipe.flush()?;

                // Close frame (opcode 2) may not receive a reply from Discord.
                if opcode == 2 {
                    break;
                }

                let (resp_opcode, resp_payload) = read_frame(&mut pipe)?;
                write_raw_frame(&mut stdout_lock, resp_opcode, &resp_payload)?;
                stdout_lock.flush()?;
            }
            Err(DiscordError::Io(ref err))
                if err.kind() == io::ErrorKind::UnexpectedEof
                    || err.kind() == io::ErrorKind::BrokenPipe =>
            {
                break;
            }
            Err(err) => return Err(err),
        }
    }

    Ok(())
}

#[cfg(not(windows))]
pub fn run_pipe_bridge() -> Result<(), DiscordError> {
    Err(DiscordError::BridgeUnsupported)
}
