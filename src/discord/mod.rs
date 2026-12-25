pub mod pipe_bridge;
pub mod transport;

use std::io::{self, Read, Write};

use serde_json::json;
use thiserror::Error;
use uuid::Uuid;

use crate::discord::transport::Transport;
use crate::domain::formatter::DiscordActivity;

const MAX_FRAME_PAYLOAD_LEN: usize = 1024 * 1024; // 1 MiB safety limit.

#[derive(Debug, Error)]
pub enum DiscordError {
    #[error("Discord desktop client is not running or IPC socket/pipe is unavailable")]
    NotRunning,
    #[cfg(unix)]
    #[error(
        "WSL detected, but agent-presence.exe pipe bridge was not found next to the binary or in PATH"
    )]
    WslBridgeMissing,
    #[cfg(not(windows))]
    #[error("pipe-bridge subcommand is only supported on Windows (invoked via WSL interop)")]
    BridgeUnsupported,
    #[error("Discord IPC payload exceeded maximum allowed size ({0} bytes)")]
    FrameTooLarge(usize),
    #[error("Discord IPC response was not valid UTF-8: {0}")]
    InvalidUtf8(#[from] std::string::FromUtf8Error),
    #[error("Discord IPC JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Discord IPC I/O error: {0}")]
    Io(#[from] io::Error),
}

pub struct DiscordIpcClient {
    transport: Box<dyn Transport>,
}

impl DiscordIpcClient {
    pub fn connect(client_id: &str) -> Result<Self, DiscordError> {
        let mut transport = transport::connect()?;

        let handshake = json!({
            "v": 1,
            "client_id": client_id,
        })
        .to_string();

        write_raw_frame(&mut *transport, 0, &handshake)?;
        transport.flush()?;
        let _ = read_frame(&mut *transport)?;

        Ok(Self { transport })
    }

    pub fn set_activity(&mut self, activity: &DiscordActivity) -> Result<(), DiscordError> {
        let mut assets = json!({
            "large_image": activity.large_image,
            "large_text": activity.large_text,
        });

        if let Some(ref small_image) = activity.small_image {
            assets["small_image"] = json!(small_image);
        }
        if let Some(ref small_text) = activity.small_text {
            assets["small_text"] = json!(small_text);
        }

        let mut body = json!({
            "details": activity.details,
            "state": activity.state,
            "assets": assets,
        });

        if let Some(start) = activity.start_timestamp {
            body["timestamps"] = json!({ "start": start });
        }

        let frame = json!({
            "cmd": "SET_ACTIVITY",
            "args": {
                "pid": std::process::id(),
                "activity": body,
            },
            "nonce": Uuid::new_v4().to_string(),
        })
        .to_string();

        write_raw_frame(&mut *self.transport, 1, &frame)?;
        self.transport.flush()?;
        let (_, resp) = read_frame(&mut *self.transport)?;
        log_if_discord_error("SET_ACTIVITY", &resp);
        Ok(())
    }

    pub fn clear_activity(&mut self) -> Result<(), DiscordError> {
        let frame = json!({
            "cmd": "SET_ACTIVITY",
            "args": {
                "pid": std::process::id(),
                "activity": serde_json::Value::Null,
            },
            "nonce": Uuid::new_v4().to_string(),
        })
        .to_string();

        write_raw_frame(&mut *self.transport, 1, &frame)?;
        self.transport.flush()?;
        let (_, resp) = read_frame(&mut *self.transport)?;
        log_if_discord_error("CLEAR_ACTIVITY", &resp);
        Ok(())
    }

    pub fn close(mut self) {
        let _ = write_raw_frame(&mut *self.transport, 2, "{}");
        let _ = self.transport.flush();
    }
}

fn log_if_discord_error(command: &str, response: &str) {
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(response) {
        if value.get("evt").and_then(|v| v.as_str()) == Some("ERROR") {
            tracing::warn!(command, response, "Discord IPC returned an error event");
        }
    }
}

pub fn encode_frame(opcode: u32, payload: &str) -> Vec<u8> {
    let bytes = payload.as_bytes();
    let mut out = Vec::with_capacity(8 + bytes.len());
    out.extend_from_slice(&opcode.to_le_bytes());
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
    out
}

pub fn write_raw_frame(
    writer: &mut (impl Write + ?Sized),
    opcode: u32,
    payload: &str,
) -> Result<(), DiscordError> {
    let bytes = encode_frame(opcode, payload);
    writer.write_all(&bytes)?;
    Ok(())
}

pub fn read_frame(reader: &mut (impl Read + ?Sized)) -> Result<(u32, String), DiscordError> {
    let mut header = [0u8; 8];
    reader.read_exact(&mut header)?;

    let opcode = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let length = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;

    if length > MAX_FRAME_PAYLOAD_LEN {
        return Err(DiscordError::FrameTooLarge(length));
    }

    let mut payload_buf = vec![0u8; length];
    reader.read_exact(&mut payload_buf)?;
    let payload = String::from_utf8(payload_buf)?;
    Ok((opcode, payload))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn encodes_and_reads_ipc_frame() {
        let payload = r#"{"v":1,"client_id":"123"}"#;
        let raw = encode_frame(0, payload);
        assert_eq!(raw.len(), 8 + payload.len());
        assert_eq!(&raw[0..4], &0u32.to_le_bytes());
        assert_eq!(&raw[4..8], &(payload.len() as u32).to_le_bytes());

        let mut cursor = Cursor::new(raw);
        let (opcode, decoded) = read_frame(&mut cursor).unwrap();
        assert_eq!(opcode, 0);
        assert_eq!(decoded, payload);
    }

    #[test]
    fn rejects_oversized_frame() {
        let mut raw = Vec::new();
        raw.extend_from_slice(&1u32.to_le_bytes());
        raw.extend_from_slice(&((MAX_FRAME_PAYLOAD_LEN as u32) + 1).to_le_bytes());

        let mut cursor = Cursor::new(raw);
        let err = read_frame(&mut cursor).unwrap_err();
        assert!(matches!(err, DiscordError::FrameTooLarge(_)));
    }
}
