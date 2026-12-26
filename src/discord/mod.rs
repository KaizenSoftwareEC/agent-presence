pub mod pipe_bridge;
pub mod transport;
pub mod worker;

use std::io::{self, Read, Write};

use serde_json::json;
use thiserror::Error;
use uuid::Uuid;

use crate::discord::transport::Transport;
use crate::domain::formatter::DiscordActivity;

const MAX_FRAME_PAYLOAD_LEN: usize = 1024 * 1024; // 1 MiB safety limit.
const OP_HANDSHAKE: u32 = 0;
const OP_FRAME: u32 = 1;
const OP_CLOSE: u32 = 2;
const OP_PING: u32 = 3;
const OP_PONG: u32 = 4;
const MAX_HANDSHAKE_FRAMES: usize = 16;
const MAX_REQUEST_FRAMES: usize = 64;
const MAX_DETAIL_CHARS: usize = 200;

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
    #[error("Discord IPC connection closed by peer: {0}")]
    Closed(String),
    #[error("Discord IPC protocol error: {0}")]
    Protocol(&'static str),
    #[error("Discord IPC remote error (code={code:?}): {message}")]
    RemoteError { code: Option<i64>, message: String },
}

impl DiscordError {
    pub fn is_remote_rejection(&self) -> bool {
        matches!(self, Self::RemoteError { .. })
    }
}

fn sanitize_detail(raw: &str) -> String {
    let filtered: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_DETAIL_CHARS)
        .collect();
    filtered.trim().to_string()
}

fn remote_error_from_value(value: &serde_json::Value) -> DiscordError {
    let data = value.get("data");
    let code = data.and_then(|d| d.get("code")).and_then(|c| c.as_i64());
    let message = data
        .and_then(|d| d.get("message"))
        .and_then(|m| m.as_str())
        .map(sanitize_detail)
        .unwrap_or_else(|| "unspecified Discord IPC error".to_string());
    DiscordError::RemoteError { code, message }
}

pub struct DiscordIpcClient {
    transport: Box<dyn Transport>,
    pid: u32,
}

impl DiscordIpcClient {
    pub fn from_transport(
        transport: Box<dyn Transport>,
        client_id: &str,
    ) -> Result<Self, DiscordError> {
        Self::from_transport_with_pid(transport, client_id, std::process::id())
    }

    pub fn from_transport_with_pid(
        mut transport: Box<dyn Transport>,
        client_id: &str,
        pid: u32,
    ) -> Result<Self, DiscordError> {
        let handshake = json!({
            "v": 1,
            "client_id": client_id,
        })
        .to_string();

        write_raw_frame(&mut *transport, OP_HANDSHAKE, &handshake)?;
        transport.flush()?;

        for _ in 0..MAX_HANDSHAKE_FRAMES {
            let (opcode, payload) = read_frame(&mut *transport)?;
            match opcode {
                OP_CLOSE => return Err(DiscordError::Closed(sanitize_detail(&payload))),
                OP_PING => {
                    write_raw_frame(&mut *transport, OP_PONG, &payload)?;
                    transport.flush()?;
                }
                OP_FRAME => {
                    let value: serde_json::Value = serde_json::from_str(&payload)?;
                    let evt = value.get("evt").and_then(|v| v.as_str());
                    if evt == Some("ERROR") {
                        return Err(remote_error_from_value(&value));
                    }
                    if evt.is_none() || evt == Some("READY") {
                        return Ok(Self { transport, pid });
                    }
                }
                _ => {}
            }
        }

        Err(DiscordError::Protocol(
            "handshake response did not include READY within frame limit",
        ))
    }

    pub fn set_activity(&mut self, activity: &DiscordActivity) -> Result<(), DiscordError> {
        self.set_activity_inner(activity, true)
    }

    pub fn set_activity_without_assets(
        &mut self,
        activity: &DiscordActivity,
    ) -> Result<(), DiscordError> {
        self.set_activity_inner(activity, false)
    }

    fn set_activity_inner(
        &mut self,
        activity: &DiscordActivity,
        include_assets: bool,
    ) -> Result<(), DiscordError> {
        let mut body = json!({
            "details": activity.details,
            "state": activity.state,
        });

        if include_assets {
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
            body["assets"] = assets;
        }

        if let Some(start) = activity.start_timestamp {
            body["timestamps"] = json!({ "start": start });
        }

        self.send_set_activity(body)
    }

    pub fn clear_activity(&mut self) -> Result<(), DiscordError> {
        self.send_set_activity(serde_json::Value::Null)
    }

    fn send_set_activity(&mut self, activity: serde_json::Value) -> Result<(), DiscordError> {
        let nonce = Uuid::new_v4().to_string();
        let frame = json!({
            "cmd": "SET_ACTIVITY",
            "args": {
                "pid": self.pid,
                "activity": activity,
            },
            "nonce": nonce,
        })
        .to_string();

        write_raw_frame(&mut *self.transport, OP_FRAME, &frame)?;
        self.transport.flush()?;

        for _ in 0..MAX_REQUEST_FRAMES {
            let (opcode, payload) = read_frame(&mut *self.transport)?;
            match opcode {
                OP_CLOSE => return Err(DiscordError::Closed(sanitize_detail(&payload))),
                OP_PING => {
                    write_raw_frame(&mut *self.transport, OP_PONG, &payload)?;
                    self.transport.flush()?;
                }
                OP_FRAME => {
                    let value: serde_json::Value = serde_json::from_str(&payload)?;
                    if value.get("nonce").and_then(|v| v.as_str()) != Some(nonce.as_str()) {
                        continue;
                    }
                    if value.get("evt").and_then(|v| v.as_str()) == Some("ERROR") {
                        return Err(remote_error_from_value(&value));
                    }
                    return Ok(());
                }
                _ => {}
            }
        }

        Err(DiscordError::Protocol(
            "response with matching nonce not received within frame limit",
        ))
    }

    pub fn close(mut self) {
        let _ = write_raw_frame(&mut *self.transport, OP_CLOSE, "{}");
        let _ = self.transport.flush();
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

    type MockPlan = Box<dyn FnMut(u32, &serde_json::Value) -> Vec<u8> + Send>;

    pub(crate) struct MockTransport {
        write_buf: Vec<u8>,
        read_buf: Vec<u8>,
        read_offset: usize,
        observations: std::sync::Arc<std::sync::Mutex<Vec<(u32, serde_json::Value)>>>,
        plan: MockPlan,
        eof_when_empty: bool,
        read_delay: Option<std::time::Duration>,
    }

    impl MockTransport {
        pub(crate) fn new(
            observations: std::sync::Arc<std::sync::Mutex<Vec<(u32, serde_json::Value)>>>,
            plan: impl FnMut(u32, &serde_json::Value) -> Vec<u8> + Send + 'static,
        ) -> Self {
            Self {
                write_buf: Vec::new(),
                read_buf: Vec::new(),
                read_offset: 0,
                observations,
                plan: Box::new(plan),
                eof_when_empty: true,
                read_delay: None,
            }
        }

        pub(crate) fn with_read_delay(mut self, delay: std::time::Duration) -> Self {
            self.read_delay = Some(delay);
            self.eof_when_empty = false;
            self
        }
    }

    impl std::io::Read for MockTransport {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.read_offset < self.read_buf.len() {
                let n = (self.read_buf.len() - self.read_offset).min(buf.len());
                buf[..n].copy_from_slice(&self.read_buf[self.read_offset..self.read_offset + n]);
                self.read_offset += n;
                return Ok(n);
            }
            if let Some(delay) = self.read_delay {
                std::thread::sleep(delay);
                return Ok(0);
            }
            if self.eof_when_empty {
                Ok(0)
            } else {
                Err(std::io::Error::new(
                    std::io::ErrorKind::WouldBlock,
                    "no scripted response available",
                ))
            }
        }
    }

    impl std::io::Write for MockTransport {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.write_buf.extend_from_slice(buf);
            while self.write_buf.len() >= 8 {
                let len = u32::from_le_bytes([
                    self.write_buf[4],
                    self.write_buf[5],
                    self.write_buf[6],
                    self.write_buf[7],
                ]) as usize;
                if self.write_buf.len() < 8 + len {
                    break;
                }
                let opcode = u32::from_le_bytes([
                    self.write_buf[0],
                    self.write_buf[1],
                    self.write_buf[2],
                    self.write_buf[3],
                ]);
                let payload: Vec<u8> = self.write_buf.drain(..8 + len).skip(8).collect();
                let text = String::from_utf8_lossy(&payload).into_owned();
                let json: serde_json::Value =
                    serde_json::from_str(&text).unwrap_or(serde_json::Value::String(text));
                self.observations
                    .lock()
                    .unwrap()
                    .push((opcode, json.clone()));
                let reply = (self.plan)(opcode, &json);
                self.read_buf.extend_from_slice(&reply);
            }
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    pub(crate) fn sample_activity() -> DiscordActivity {
        DiscordActivity {
            details: "Using Claude Code · Working".into(),
            state: "in repo".into(),
            large_image: "claude".into(),
            large_text: "Claude Code".into(),
            small_image: Some("status-working".into()),
            small_text: Some("Working".into()),
            start_timestamp: Some(100),
        }
    }

    fn ready_reply() -> Vec<u8> {
        encode_frame(1, r#"{"cmd":"DISPATCH","evt":"READY","data":{}}"#)
    }

    fn activity_reply(nonce: &str) -> Vec<u8> {
        let body =
            serde_json::json!({"cmd": "SET_ACTIVITY", "nonce": nonce, "data": {}}).to_string();
        encode_frame(1, &body)
    }

    #[test]
    fn handshake_rejects_error_event_and_close_frame() {
        let err = DiscordIpcClient::from_transport(
            Box::new(MockTransport::new(Default::default(), |_, _| {
                encode_frame(
                    1,
                    r#"{"evt":"ERROR","data":{"code":4000,"message":"Invalid client"}}"#,
                )
            })),
            "123",
        )
        .err()
        .expect("handshake error event must fail");
        assert!(matches!(
            err,
            DiscordError::RemoteError {
                code: Some(4000),
                ..
            }
        ));

        let err = DiscordIpcClient::from_transport(
            Box::new(MockTransport::new(Default::default(), |_, _| {
                encode_frame(2, r#"{"code":4004,"message":"Authentication failed"}"#)
            })),
            "123",
        )
        .err()
        .expect("opcode 2 close must fail handshake");
        assert!(matches!(err, DiscordError::Closed(_)));
    }

    #[test]
    fn set_activity_returns_remote_error_instead_of_ok() {
        let transport = MockTransport::new(Default::default(), |op, req| {
            if op == 0 {
                return ready_reply();
            }
            let nonce = req["nonce"].as_str().unwrap_or("");
            encode_frame(
                1,
                &serde_json::json!({
                    "cmd": "SET_ACTIVITY", "nonce": nonce, "evt": "ERROR",
                    "data": {"code": 10001, "message": "Invalid asset"}
                })
                .to_string(),
            )
        });
        let mut client =
            DiscordIpcClient::from_transport_with_pid(Box::new(transport), "123", 4242)
                .expect("handshake ok");
        let err = client.set_activity(&sample_activity()).unwrap_err();
        assert!(matches!(
            err,
            DiscordError::RemoteError {
                code: Some(10001),
                ..
            }
        ));
    }

    #[test]
    fn set_activity_matches_nonce_handles_ping_and_sets_injected_pid() {
        let observations = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let transport = MockTransport::new(observations.clone(), |op, req| {
            if op == 0 {
                return ready_reply();
            }
            if op == 4 {
                return Vec::new();
            }
            let nonce = req["nonce"].as_str().unwrap_or("");
            let mut out = encode_frame(1, r#"{"cmd":"DISPATCH","evt":"OTHER","data":{}}"#);
            out.extend_from_slice(&encode_frame(3, r#"{"ping":7}"#));
            out.extend_from_slice(&encode_frame(
                1,
                &serde_json::json!({"cmd":"SET_ACTIVITY","nonce":"wrong-nonce","data":{}})
                    .to_string(),
            ));
            out.extend_from_slice(&activity_reply(nonce));
            out
        });
        let mut client =
            DiscordIpcClient::from_transport_with_pid(Box::new(transport), "123", 4242)
                .expect("handshake ok");
        client.set_activity(&sample_activity()).unwrap();

        let obs = observations.lock().unwrap();
        let pong = obs.iter().find(|(op, _)| *op == 4);
        assert!(pong.is_some(), "client must answer PING with PONG: {obs:?}");
        assert_eq!(pong.unwrap().1["ping"], 7);
        let set = obs
            .iter()
            .find(|(op, v)| *op == 1 && v["cmd"] == "SET_ACTIVITY")
            .unwrap();
        assert_eq!(set.1["args"]["pid"], 4242);
        assert!(set.1["args"]["activity"]["assets"]["large_image"] == "claude");
    }

    #[test]
    fn set_activity_fails_when_nonce_never_matches() {
        let transport = MockTransport::new(Default::default(), |op, req| {
            if op == 0 {
                return ready_reply();
            }
            let _ = req;
            encode_frame(
                1,
                r#"{"cmd":"SET_ACTIVITY","nonce":"never-matches","data":{}}"#,
            )
        });
        let mut client =
            DiscordIpcClient::from_transport_with_pid(Box::new(transport), "123", 4242)
                .expect("handshake ok");
        assert!(client.set_activity(&sample_activity()).is_err());
    }

    #[test]
    fn set_activity_without_assets_omits_assets_key() {
        let observations = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let transport = MockTransport::new(observations.clone(), |op, req| {
            if op == 0 {
                return ready_reply();
            }
            let nonce = req["nonce"].as_str().unwrap_or("");
            activity_reply(nonce)
        });
        let mut client =
            DiscordIpcClient::from_transport_with_pid(Box::new(transport), "123", 4242)
                .expect("handshake ok");
        client
            .set_activity_without_assets(&sample_activity())
            .unwrap();
        client.clear_activity().unwrap();

        let obs = observations.lock().unwrap();
        let set_frames: Vec<_> = obs.iter().filter(|(op, _)| *op == 1).collect();
        assert_eq!(set_frames.len(), 2);
        assert_eq!(set_frames[0].1["args"]["pid"], 4242);
        assert!(set_frames[0].1["args"]["activity"].get("assets").is_none());
        assert_eq!(set_frames[1].1["args"]["activity"], serde_json::Value::Null);
    }

    #[test]
    fn set_activity_sends_assets_and_pong_response() {
        let observations = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let transport = MockTransport::new(observations.clone(), |op, req| {
            if op == 0 {
                return ready_reply();
            }
            if op == 1 {
                let nonce = req["nonce"].as_str().unwrap_or("");
                return activity_reply(nonce);
            }
            Vec::new()
        });
        let mut client =
            DiscordIpcClient::from_transport_with_pid(Box::new(transport), "123", 4242)
                .expect("handshake ok");
        client.set_activity(&sample_activity()).unwrap();
        let obs = observations.lock().unwrap();
        assert_eq!(obs[1].1["args"]["pid"], 4242);
        assert!(obs[1].1["args"]["activity"].get("assets").is_some());
    }
}
