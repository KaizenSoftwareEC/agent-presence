use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tracing::{debug, info, warn};

use crate::discord::{transport, DiscordError, DiscordIpcClient};
use crate::domain::formatter::DiscordActivity;

const MIN_UPDATE_INTERVAL_SECS: u64 = 5;
const HEARTBEAT_INTERVAL_SECS: u64 = 30;
const INITIAL_BACKOFF_SECS: u64 = 2;
const MAX_BACKOFF_SECS: u64 = 60;
const DEFAULT_SHUTDOWN_JOIN_TIMEOUT_MS: u64 = 1500;

#[derive(Debug, Clone)]
pub struct WorkerTunables {
    pub min_update_interval: Duration,
    pub heartbeat_interval: Duration,
    pub initial_backoff: Duration,
    pub max_backoff: Duration,
    pub shutdown_join_timeout: Duration,
}

impl Default for WorkerTunables {
    fn default() -> Self {
        Self {
            min_update_interval: Duration::from_secs(MIN_UPDATE_INTERVAL_SECS),
            heartbeat_interval: Duration::from_secs(HEARTBEAT_INTERVAL_SECS),
            initial_backoff: Duration::from_secs(INITIAL_BACKOFF_SECS),
            max_backoff: Duration::from_secs(MAX_BACKOFF_SECS),
            shutdown_join_timeout: Duration::from_millis(DEFAULT_SHUTDOWN_JOIN_TIMEOUT_MS),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkerStatus {
    pub connected: bool,
    pub last_error: Option<String>,
    pub last_sync_at: Option<u64>,
    pub assets_unavailable: bool,
}

enum IpcCommand {
    Sync(Option<DiscordActivity>),
    Shutdown,
}

type Connector = Box<dyn FnMut(&str) -> Result<DiscordIpcClient, DiscordError> + Send>;

pub struct DiscordWorker {
    cmd_tx: mpsc::Sender<IpcCommand>,
    status_rx: mpsc::Receiver<WorkerStatus>,
    last_status: WorkerStatus,
    join: Option<thread::JoinHandle<()>>,
    shutdown_join_timeout: Duration,
}

impl DiscordWorker {
    pub fn spawn(client_id: String) -> Self {
        Self::spawn_inner(
            client_id,
            WorkerTunables::default(),
            Box::new(|id| {
                let t = transport::connect()?;
                DiscordIpcClient::from_transport(t, id)
            }),
        )
    }

    #[cfg(test)]
    fn spawn_with_connector_and_tunables(
        client_id: String,
        tunables: WorkerTunables,
        connector: Connector,
    ) -> Self {
        Self::spawn_inner(client_id, tunables, connector)
    }

    fn spawn_inner(client_id: String, tunables: WorkerTunables, connector: Connector) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<IpcCommand>();
        let (status_tx, status_rx) = mpsc::channel::<WorkerStatus>();
        let shutdown_join_timeout = tunables.shutdown_join_timeout;
        let join = thread::spawn(move || {
            run_worker_loop(client_id, tunables, connector, cmd_rx, status_tx);
        });
        Self {
            cmd_tx,
            status_rx,
            last_status: WorkerStatus::default(),
            join: Some(join),
            shutdown_join_timeout,
        }
    }

    pub fn sync(&self, desired: Option<DiscordActivity>) {
        if self.cmd_tx.send(IpcCommand::Sync(desired)).is_err() {
            debug!("Discord worker is no longer running; dropped sync request");
        }
    }

    pub fn poll_status(&mut self) -> WorkerStatus {
        while let Ok(next) = self.status_rx.try_recv() {
            self.last_status = next;
        }
        self.last_status.clone()
    }

    pub fn shutdown(self) {
        drop(self);
    }
}

impl Drop for DiscordWorker {
    fn drop(&mut self) {
        let Some(join) = self.join.take() else {
            return;
        };
        let _ = self.cmd_tx.send(IpcCommand::Shutdown);
        let deadline = Instant::now() + self.shutdown_join_timeout;
        while Instant::now() < deadline {
            if join.is_finished() {
                let _ = join.join();
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        debug!("Discord worker did not exit within join timeout; detaching until process exit");
        drop(join);
    }
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn run_worker_loop(
    client_id: String,
    tunables: WorkerTunables,
    mut connector: Connector,
    cmd_rx: mpsc::Receiver<IpcCommand>,
    status_tx: mpsc::Sender<WorkerStatus>,
) {
    let mut client: Option<DiscordIpcClient> = None;
    let mut desired: Option<DiscordActivity> = None;
    let mut last_acked: Option<Option<DiscordActivity>> = None;
    let mut last_send_at: Option<Instant> = None;
    let mut last_heartbeat_at: Option<Instant> = None;
    let mut backoff = tunables.initial_backoff;
    let mut next_connect_at = Instant::now();
    let mut retry_not_before = Instant::now();
    let mut assets_unavailable = false;
    let mut last_logged_connect_error: Option<String> = None;
    let mut just_connected = false;
    let mut status = WorkerStatus::default();
    let mut last_sent_status: Option<WorkerStatus> = None;

    'worker: loop {
        loop {
            match cmd_rx.try_recv() {
                Ok(IpcCommand::Sync(act)) => desired = act,
                Ok(IpcCommand::Shutdown) | Err(mpsc::TryRecvError::Disconnected) => break 'worker,
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }

        let now = Instant::now();
        if client.is_none() && now >= next_connect_at {
            match connector(&client_id) {
                Ok(connected) => {
                    client = Some(connected);
                    backoff = tunables.initial_backoff;
                    last_acked = None;
                    last_send_at = None;
                    last_heartbeat_at = None;
                    retry_not_before = Instant::now();
                    assets_unavailable = false;
                    just_connected = true;
                    last_logged_connect_error = None;
                    status.connected = true;
                    status.last_error = None;
                    status.last_sync_at = None;
                    status.assets_unavailable = false;
                    info!("connected to Discord IPC");
                }
                Err(err) => {
                    let msg = err.to_string();
                    status.connected = false;
                    status.last_error = Some(msg.clone());
                    if last_logged_connect_error.as_deref() != Some(msg.as_str()) {
                        if err.is_remote_rejection() {
                            warn!(error = %msg, "Discord IPC handshake rejected; check client_id");
                        } else {
                            debug!(error = %msg, "Discord IPC unavailable");
                        }
                        last_logged_connect_error = Some(msg);
                    }
                    next_connect_at = Instant::now() + backoff;
                    backoff = backoff.saturating_mul(2).min(tunables.max_backoff);
                }
            }
        }

        if let Some(ipc) = client.as_mut() {
            let now = Instant::now();
            let payload_differs = last_acked.as_ref() != Some(&desired);
            let interval_ok = just_connected
                || last_send_at.is_none_or(|t| {
                    now.saturating_duration_since(t) >= tunables.min_update_interval
                });
            let retry_ok = now >= retry_not_before;
            let heartbeat_due = desired.is_some()
                && last_heartbeat_at.is_none_or(|t| {
                    now.saturating_duration_since(t) >= tunables.heartbeat_interval
                });
            just_connected = false;

            if (payload_differs && interval_ok && retry_ok) || (heartbeat_due && retry_ok) {
                let result = match desired {
                    Some(ref act) if assets_unavailable => ipc.set_activity_without_assets(act),
                    Some(ref act) => match ipc.set_activity(act) {
                        Ok(()) => Ok(()),
                        Err(err) if err.is_remote_rejection() => {
                            let retry = ipc.set_activity_without_assets(act);
                            if retry.is_ok() {
                                warn!("Discord rejected presence assets; retrying without icons for this connection");
                                assets_unavailable = true;
                            }
                            retry
                        }
                        Err(err) => Err(err),
                    },
                    None => ipc.clear_activity(),
                };

                match result {
                    Ok(()) => {
                        debug!("confirmed Discord presence sync");
                        last_acked = Some(desired.clone());
                        last_send_at = Some(Instant::now());
                        last_heartbeat_at = Some(Instant::now());
                        backoff = tunables.initial_backoff;
                        retry_not_before = Instant::now();
                        status.connected = true;
                        status.last_error = None;
                        status.last_sync_at = Some(now_unix_secs());
                        status.assets_unavailable = assets_unavailable;
                    }
                    Err(err) if err.is_remote_rejection() => {
                        warn!(error = %err, "Discord rejected presence update");
                        retry_not_before = Instant::now() + backoff;
                        backoff = backoff.saturating_mul(2).min(tunables.max_backoff);
                        status.last_error = Some(err.to_string());
                    }
                    Err(err) => {
                        warn!(error = %err, "lost Discord IPC connection; scheduling reconnect");
                        client = None;
                        last_acked = None;
                        last_send_at = None;
                        last_heartbeat_at = None;
                        next_connect_at = Instant::now() + backoff;
                        backoff = backoff.saturating_mul(2).min(tunables.max_backoff);
                        status.connected = false;
                        status.last_error = Some(err.to_string());
                        status.assets_unavailable = false;
                    }
                }
            }
        }

        if last_sent_status.as_ref() != Some(&status) {
            let _ = status_tx.send(status.clone());
            last_sent_status = Some(status.clone());
        }

        let now = Instant::now();
        let mut wait = Duration::from_secs(1);
        if client.is_none() {
            wait = wait.min(next_connect_at.saturating_duration_since(now));
        } else {
            if last_acked.as_ref() != Some(&desired) {
                let interval_wait = last_send_at
                    .map(|t| (t + tunables.min_update_interval).saturating_duration_since(now))
                    .unwrap_or(Duration::ZERO);
                let sync_wait = interval_wait.max(retry_not_before.saturating_duration_since(now));
                wait = wait.min(sync_wait.max(Duration::from_millis(5)));
            }
            if desired.is_some() {
                let hb_wait = last_heartbeat_at
                    .map(|t| (t + tunables.heartbeat_interval).saturating_duration_since(now))
                    .unwrap_or(Duration::ZERO);
                if !hb_wait.is_zero() {
                    wait = wait.min(hb_wait);
                }
            }
        }

        match cmd_rx.recv_timeout(wait) {
            Ok(IpcCommand::Sync(act)) => desired = act,
            Ok(IpcCommand::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => break 'worker,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }

    if let Some(mut ipc) = client.take() {
        // Best-effort clear on shutdown: the transport may already be broken, and dropping it still closes the pipe/socket.
        let _ = ipc.clear_activity();
        ipc.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discord::encode_frame;
    use crate::discord::tests::{sample_activity, MockTransport};
    use serde_json::{json, Value};
    use std::sync::{Arc, Mutex};

    fn ready() -> Vec<u8> {
        encode_frame(1, r#"{"cmd":"DISPATCH","evt":"READY","data":{}}"#)
    }

    fn reply_ok(req: &Value) -> Vec<u8> {
        let nonce = req["nonce"].as_str().unwrap_or("");
        encode_frame(
            1,
            &json!({"cmd":"SET_ACTIVITY","nonce":nonce,"data":{}}).to_string(),
        )
    }

    fn reply_err(req: &Value) -> Vec<u8> {
        let nonce = req["nonce"].as_str().unwrap_or("");
        encode_frame(
            1,
            &json!({"cmd":"SET_ACTIVITY","nonce":nonce,"evt":"ERROR","data":{"code":10001,"message":"bad asset"}})
                .to_string(),
        )
    }

    fn test_tunables() -> WorkerTunables {
        WorkerTunables {
            min_update_interval: Duration::from_millis(20),
            heartbeat_interval: Duration::from_secs(30),
            initial_backoff: Duration::from_millis(20),
            max_backoff: Duration::from_millis(100),
            shutdown_join_timeout: Duration::from_millis(200),
        }
    }

    fn set_activity_payloads(obs: &[(u32, Value)]) -> Vec<Value> {
        obs.iter()
            .filter(|(op, _)| *op == 1)
            .map(|(_, v)| v["args"]["activity"].clone())
            .collect()
    }

    fn wait_for(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if pred() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        pred()
    }

    #[test]
    fn worker_retries_without_assets_once_and_reuses_no_assets_mode() {
        let obs = Arc::new(Mutex::new(Vec::new()));
        let connector_obs = obs.clone();
        let mut worker = DiscordWorker::spawn_with_connector_and_tunables(
            "123".into(),
            test_tunables(),
            Box::new(move |_| {
                let t = MockTransport::new(connector_obs.clone(), |op, req| {
                    if op == 0 {
                        return ready();
                    }
                    if req["args"]["activity"]["assets"].is_null() {
                        reply_ok(req)
                    } else {
                        reply_err(req)
                    }
                });
                DiscordIpcClient::from_transport(Box::new(t), "123")
            }),
        );

        worker.sync(Some(sample_activity()));
        assert!(wait_for(Duration::from_secs(2), || {
            set_activity_payloads(&obs.lock().unwrap()).len() >= 2
        }));

        let mut second = sample_activity();
        second.state = "in repo-2".into();
        assert!(wait_for(Duration::from_secs(2), || {
            let st = worker.poll_status();
            st.assets_unavailable && st.last_sync_at.is_some() && st.last_error.is_none()
        }));

        worker.sync(Some(second));
        assert!(wait_for(Duration::from_secs(2), || {
            set_activity_payloads(&obs.lock().unwrap()).len() >= 3
        }));

        worker.shutdown();
        let activities = set_activity_payloads(&obs.lock().unwrap());
        assert_eq!(
            activities.len(),
            4,
            "expected with-assets, no-assets, next update no-assets, clear: {activities:?}"
        );
        assert!(activities[0].get("assets").is_some());
        assert!(activities[1].get("assets").is_none());
        assert!(activities[2].get("assets").is_none());
        assert_eq!(activities[3], Value::Null);
    }

    #[test]
    fn worker_reconnects_after_transport_failure_and_resyncs() {
        let obs = Arc::new(Mutex::new(Vec::new()));
        let connector_obs = obs.clone();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let connector_calls = calls.clone();

        let worker = DiscordWorker::spawn_with_connector_and_tunables(
            "123".into(),
            test_tunables(),
            Box::new(move |_| {
                let n = connector_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if n == 0 {
                    return Err(DiscordError::NotRunning);
                }
                let fail_next = n == 1;
                let t = MockTransport::new(connector_obs.clone(), move |op, req| {
                    if op == 0 {
                        return ready();
                    }
                    if fail_next {
                        Vec::new()
                    } else {
                        reply_ok(req)
                    }
                });
                DiscordIpcClient::from_transport(Box::new(t), "123")
            }),
        );

        worker.sync(Some(sample_activity()));
        assert!(
            wait_for(Duration::from_secs(2), || {
                let o = obs.lock().unwrap();
                set_activity_payloads(&o).len() >= 2
                    && calls.load(std::sync::atomic::Ordering::SeqCst) >= 3
            }),
            "worker did not reconnect and resend activity; calls={:?}, obs_len={}",
            calls.load(std::sync::atomic::Ordering::SeqCst),
            obs.lock().unwrap().len()
        );
        worker.shutdown();
    }

    #[test]
    fn worker_backs_off_on_persistent_remote_error_without_reconnecting_socket() {
        let obs = Arc::new(Mutex::new(Vec::new()));
        let connector_obs = obs.clone();
        let mut tunables = test_tunables();
        tunables.initial_backoff = Duration::from_millis(150);
        tunables.min_update_interval = Duration::from_millis(10);

        let worker = DiscordWorker::spawn_with_connector_and_tunables(
            "123".into(),
            tunables,
            Box::new(move |_| {
                let t = MockTransport::new(connector_obs.clone(), |op, req| {
                    if op == 0 {
                        return ready();
                    }
                    reply_err(req)
                });
                DiscordIpcClient::from_transport(Box::new(t), "123")
            }),
        );

        worker.sync(Some(sample_activity()));
        std::thread::sleep(Duration::from_millis(120));
        let count_before = set_activity_payloads(&obs.lock().unwrap()).len();
        assert!(
            count_before >= 1,
            "worker should have attempted at least one SET_ACTIVITY"
        );
        assert!(
            count_before <= 2,
            "persistent remote error must back off, got {count_before} attempts in 120ms"
        );
        worker.shutdown();
    }

    #[test]
    fn shutdown_is_bounded_even_if_transport_never_replies() {
        let obs = Arc::new(Mutex::new(Vec::new()));
        let connector_obs = obs.clone();

        let worker = DiscordWorker::spawn_with_connector_and_tunables(
            "123".into(),
            test_tunables(),
            Box::new(move |_| {
                let t = MockTransport::new(connector_obs.clone(), |op, _| {
                    if op == 0 {
                        return ready();
                    }
                    Vec::new()
                })
                .with_read_delay(Duration::from_millis(1200));
                DiscordIpcClient::from_transport(Box::new(t), "123")
            }),
        );

        worker.sync(Some(sample_activity()));
        assert!(wait_for(Duration::from_secs(1), || {
            !set_activity_payloads(&obs.lock().unwrap()).is_empty()
        }));
        let start = Instant::now();
        worker.shutdown();
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_millis(800),
            "shutdown blocked for {elapsed:?} on an unresponsive transport"
        );
    }
}
