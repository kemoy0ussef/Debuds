use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use debuds_core::ipc::{
    ClientMessage, ClientRequest, MAX_IPC_LINE_BYTES, ServerMessage, UiRole, decode_message,
    encode_message,
};
use debuds_core::manager::CoreController;
use debuds_core::model::{AppStateSnapshot, ConnectionStatus};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, watch};

use crate::autostart;
use crate::launcher;

const BLUR_TOGGLE_DEBOUNCE: Duration = Duration::from_millis(180);
const POPUP_SPAWN_GUARD: Duration = Duration::from_millis(500);
#[cfg(any(target_os = "windows", test))]
const MENU_SPAWN_GUARD: Duration = Duration::from_millis(250);

struct ConnectedClient {
    role: UiRole,
    tx: mpsc::UnboundedSender<ServerMessage>,
}

pub struct IpcHub {
    clients: Mutex<HashMap<u64, ConnectedClient>>,
    next_client_id: AtomicU64,
    last_popup_closed_at: Mutex<Option<Instant>>,
    popup_spawn_in_flight_at: Mutex<Option<Instant>>,
    #[cfg(any(target_os = "windows", test))]
    menu_spawn_in_flight_at: Mutex<Option<Instant>>,
}

impl IpcHub {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            clients: Mutex::new(HashMap::new()),
            next_client_id: AtomicU64::new(1),
            last_popup_closed_at: Mutex::new(None),
            popup_spawn_in_flight_at: Mutex::new(None),
            #[cfg(any(target_os = "windows", test))]
            menu_spawn_in_flight_at: Mutex::new(None),
        })
    }

    pub fn register_client(&self, tx: mpsc::UnboundedSender<ServerMessage>) -> u64 {
        let id = self.next_client_id.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut guard) = self.clients.lock() {
            guard.insert(
                id,
                ConnectedClient {
                    role: UiRole::Observer,
                    tx,
                },
            );
        }
        id
    }

    pub fn set_client_role(&self, client_id: u64, role: UiRole) {
        if let Ok(mut guard) = self.clients.lock()
            && let Some(client) = guard.get_mut(&client_id)
        {
            client.role = role;
        }
        if role == UiRole::Popup
            && let Ok(mut in_flight) = self.popup_spawn_in_flight_at.lock()
        {
            *in_flight = None;
        }
    }

    pub fn unregister_client(&self, client_id: u64) {
        let removed_role = self
            .clients
            .lock()
            .ok()
            .and_then(|mut guard| guard.remove(&client_id))
            .map(|c| c.role);
        if removed_role == Some(UiRole::Popup)
            && let Ok(mut stamp) = self.last_popup_closed_at.lock()
        {
            *stamp = Some(Instant::now());
        }
    }

    pub fn broadcast_state(&self, state: &AppStateSnapshot) {
        let disconnected = state.device.status == ConnectionStatus::Disconnected;
        if let Ok(guard) = self.clients.lock() {
            for client in guard.values() {
                let _ = client.tx.send(ServerMessage::State(state.clone()));
                if disconnected && client.role == UiRole::Popup {
                    let _ = client.tx.send(ServerMessage::DismissPopup);
                }
            }
        }
    }

    pub fn focus_existing_main(&self) -> bool {
        let mut focused = false;
        if let Ok(guard) = self.clients.lock() {
            for client in guard.values() {
                if client.role == UiRole::Main
                    && client.tx.send(ServerMessage::FocusMainWindow).is_ok()
                {
                    focused = true;
                }
            }
        }
        focused
    }

    pub fn focus_or_spawn_main(&self) {
        self.focus_or_spawn_main_with(launcher::spawn_ui_main);
    }

    fn focus_or_spawn_main_with<F: FnOnce()>(&self, spawn: F) -> bool {
        if self.focus_existing_main() {
            true
        } else {
            spawn();
            false
        }
    }

    pub fn dismiss_popups(&self) -> bool {
        let mut dismissed = false;
        if let Ok(guard) = self.clients.lock() {
            for client in guard.values() {
                if client.role == UiRole::Popup
                    && client.tx.send(ServerMessage::DismissPopup).is_ok()
                {
                    dismissed = true;
                }
            }
        }
        dismissed
    }

    pub fn toggle_popup(&self, anchor: Option<(i32, i32, i32, i32)>) {
        self.toggle_popup_with(|| launcher::spawn_ui_popup(anchor));
    }

    fn toggle_popup_with<F: FnOnce()>(&self, spawn: F) -> bool {
        if self.dismiss_popups() {
            return false;
        }
        if let Ok(mut stamp) = self.last_popup_closed_at.lock()
            && let Some(closed_at) = *stamp
        {
            if closed_at.elapsed() <= BLUR_TOGGLE_DEBOUNCE {
                return false;
            }
            *stamp = None;
        }
        if let Ok(mut in_flight) = self.popup_spawn_in_flight_at.lock() {
            if let Some(started_at) = *in_flight
                && started_at.elapsed() < POPUP_SPAWN_GUARD
            {
                return false;
            }
            *in_flight = Some(Instant::now());
        }
        spawn();
        true
    }

    #[cfg(target_os = "windows")]
    pub fn open_tray_menu(&self, anchor: Option<(i32, i32, i32, i32)>) {
        self.open_tray_menu_with(|| launcher::spawn_ui_menu(anchor));
    }

    #[cfg(any(target_os = "windows", test))]
    fn open_tray_menu_with<F: FnOnce()>(&self, spawn: F) -> bool {
        let _ = self.dismiss_popups();
        if let Ok(mut in_flight) = self.menu_spawn_in_flight_at.lock() {
            if let Some(started_at) = *in_flight
                && started_at.elapsed() < MENU_SPAWN_GUARD
            {
                return false;
            }
            *in_flight = Some(Instant::now());
        }
        spawn();
        true
    }

    pub fn broadcast_shutdown(&self) {
        if let Ok(guard) = self.clients.lock() {
            for client in guard.values() {
                let _ = client.tx.send(ServerMessage::Shutdown);
            }
        }
    }
}

enum ReadLineStatus {
    Line(String),
    TooLarge,
    Eof,
}

async fn read_bounded_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    buf: &mut Vec<u8>,
) -> std::io::Result<ReadLineStatus> {
    buf.clear();
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            return if buf.is_empty() {
                Ok(ReadLineStatus::Eof)
            } else {
                match String::from_utf8(std::mem::take(buf)) {
                    Ok(s) => Ok(ReadLineStatus::Line(s)),
                    Err(_) => Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "invalid UTF-8 in IPC frame",
                    )),
                }
            };
        }

        if let Some(newline_pos) = available.iter().position(|&b| b == b'\n') {
            let chunk_len = newline_pos + 1;
            if buf.len().saturating_add(chunk_len) > MAX_IPC_LINE_BYTES {
                reader.consume(chunk_len);
                buf.clear();
                return Ok(ReadLineStatus::TooLarge);
            }
            buf.extend_from_slice(&available[..chunk_len]);
            reader.consume(chunk_len);
            return match String::from_utf8(std::mem::take(buf)) {
                Ok(s) => Ok(ReadLineStatus::Line(s)),
                Err(_) => Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "invalid UTF-8 in IPC frame",
                )),
            };
        }

        let len = available.len();
        if buf.len().saturating_add(len) > MAX_IPC_LINE_BYTES {
            reader.consume(len);
            buf.clear();
            // Drain remainder of oversized line until newline or EOF.
            loop {
                let rest = reader.fill_buf().await?;
                if rest.is_empty() {
                    return Ok(ReadLineStatus::TooLarge);
                }
                if let Some(pos) = rest.iter().position(|&b| b == b'\n') {
                    reader.consume(pos + 1);
                    return Ok(ReadLineStatus::TooLarge);
                }
                let n = rest.len();
                reader.consume(n);
            }
        }

        buf.extend_from_slice(available);
        reader.consume(len);
    }
}

async fn handle_client_stream<S>(
    stream: S,
    hub: Arc<IpcHub>,
    controller: CoreController,
    quit_tx: mpsc::UnboundedSender<()>,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (read_half, mut write_half) = tokio::io::split(stream);
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<ServerMessage>();
    let client_id = hub.register_client(out_tx.clone());

    let writer_task = tokio::spawn(async move {
        while let Some(msg) = out_rx.recv().await {
            let Ok(encoded) = encode_message(&msg) else {
                continue;
            };
            if write_half.write_all(encoded.as_bytes()).await.is_err() {
                break;
            }
            if write_half.flush().await.is_err() {
                break;
            }
        }
    });

    let mut reader = BufReader::new(read_half);
    let mut line_buf = Vec::with_capacity(512);

    loop {
        let line = match read_bounded_line(&mut reader, &mut line_buf).await {
            Ok(ReadLineStatus::Line(s)) => s,
            Ok(ReadLineStatus::TooLarge) => {
                let _ = out_tx.send(ServerMessage::CommandResult {
                    id: 0,
                    ok: false,
                    error: Some("IPC message exceeds maximum line size".to_string()),
                });
                break;
            }
            Ok(ReadLineStatus::Eof) | Err(_) => break,
        };

        if line.trim().is_empty() {
            continue;
        }

        let msg: ClientMessage = match decode_message(&line) {
            Ok(m) => m,
            Err(err) => {
                let _ = out_tx.send(ServerMessage::CommandResult {
                    id: 0,
                    ok: false,
                    error: Some(err.to_string()),
                });
                continue;
            }
        };

        match msg.request {
            ClientRequest::Subscribe { role } => {
                hub.set_client_role(client_id, role);
                let _ = out_tx.send(ServerMessage::State(controller.current_state()));
                let _ = out_tx.send(ServerMessage::CommandResult {
                    id: msg.id,
                    ok: true,
                    error: None,
                });
            }
            ClientRequest::SetLowLatency { enabled } => {
                let ctrl = controller.clone();
                let reply_tx = out_tx.clone();
                let req_id = msg.id;
                tokio::spawn(async move {
                    let res = ctrl.set_low_latency(enabled).await;
                    let _ = reply_tx.send(match res {
                        Ok(_) => ServerMessage::CommandResult {
                            id: req_id,
                            ok: true,
                            error: None,
                        },
                        Err(err) => ServerMessage::CommandResult {
                            id: req_id,
                            ok: false,
                            error: Some(err),
                        },
                    });
                });
            }
            ClientRequest::SetAutoLowLatency { enabled } => {
                let ctrl = controller.clone();
                let reply_tx = out_tx.clone();
                let req_id = msg.id;
                tokio::spawn(async move {
                    let res =
                        tokio::task::spawn_blocking(move || ctrl.set_auto_low_latency(enabled))
                            .await
                            .unwrap_or_else(|_| Err("Unable to save preference".to_string()));
                    let _ = reply_tx.send(match res {
                        Ok(_) => ServerMessage::CommandResult {
                            id: req_id,
                            ok: true,
                            error: None,
                        },
                        Err(err) => ServerMessage::CommandResult {
                            id: req_id,
                            ok: false,
                            error: Some(err),
                        },
                    });
                });
            }
            ClientRequest::SetLaunchAtLogin { enabled } => {
                let ctrl = controller.clone();
                let reply_tx = out_tx.clone();
                let req_id = msg.id;
                tokio::spawn(async move {
                    let res = tokio::task::spawn_blocking(move || {
                        if let Err(err) = autostart::sync_autostart(enabled) {
                            debuds_core::logging::log_error(
                                "autostart",
                                &format!("sync_autostart({enabled}) failed: {err}"),
                            );
                            return Err(err);
                        }
                        ctrl.set_launch_at_login(enabled)
                    })
                    .await
                    .unwrap_or_else(|_| Err("Unable to update autostart setting".to_string()));
                    let _ = reply_tx.send(match res {
                        Ok(_) => ServerMessage::CommandResult {
                            id: req_id,
                            ok: true,
                            error: None,
                        },
                        Err(err) => ServerMessage::CommandResult {
                            id: req_id,
                            ok: false,
                            error: Some(err),
                        },
                    });
                });
            }
            ClientRequest::SetTheme { mode } => {
                let ctrl = controller.clone();
                let reply_tx = out_tx.clone();
                let req_id = msg.id;
                tokio::spawn(async move {
                    let res = tokio::task::spawn_blocking(move || ctrl.set_theme(mode))
                        .await
                        .unwrap_or_else(|_| Err("Unable to save preference".to_string()));
                    let _ = reply_tx.send(match res {
                        Ok(_) => ServerMessage::CommandResult {
                            id: req_id,
                            ok: true,
                            error: None,
                        },
                        Err(err) => ServerMessage::CommandResult {
                            id: req_id,
                            ok: false,
                            error: Some(err),
                        },
                    });
                });
            }
            ClientRequest::RetryConnection => {
                let res = controller.retry_connection();
                let _ = out_tx.send(match res {
                    Ok(()) => ServerMessage::CommandResult {
                        id: msg.id,
                        ok: true,
                        error: None,
                    },
                    Err(err) => ServerMessage::CommandResult {
                        id: msg.id,
                        ok: false,
                        error: Some(err),
                    },
                });
            }
            ClientRequest::FocusOrOpenMain => {
                if hub.focus_existing_main() {
                    let _ = out_tx.send(ServerMessage::CommandResult {
                        id: msg.id,
                        ok: true,
                        error: None,
                    });
                } else {
                    let _ = out_tx.send(ServerMessage::CommandResult {
                        id: msg.id,
                        ok: false,
                        error: Some("no_main_window".to_string()),
                    });
                }
            }
            ClientRequest::OpenMainWindow => {
                hub.focus_or_spawn_main();
                hub.dismiss_popups();
                let _ = out_tx.send(ServerMessage::CommandResult {
                    id: msg.id,
                    ok: true,
                    error: None,
                });
            }
            ClientRequest::QuitDaemon => {
                let _ = out_tx.send(ServerMessage::CommandResult {
                    id: msg.id,
                    ok: true,
                    error: None,
                });
                let _ = quit_tx.send(());
            }
        }
    }

    hub.unregister_client(client_id);
    drop(out_tx);
    let _ = writer_task.await;
}

#[cfg(target_os = "windows")]
pub async fn serve_ipc(
    hub: Arc<IpcHub>,
    controller: CoreController,
    quit_tx: mpsc::UnboundedSender<()>,
    shutdown_rx: watch::Receiver<bool>,
) -> std::io::Result<()> {
    serve_windows_pipe_at(
        debuds_core::ipc::windows_pipe_name(),
        hub,
        controller,
        quit_tx,
        shutdown_rx,
    )
    .await
}

#[cfg(target_os = "windows")]
pub async fn serve_windows_pipe_at(
    pipe_name: &str,
    hub: Arc<IpcHub>,
    controller: CoreController,
    quit_tx: mpsc::UnboundedSender<()>,
    mut shutdown_rx: watch::Receiver<bool>,
) -> std::io::Result<()> {
    use tokio::net::windows::named_pipe::ServerOptions;

    let mut server = ServerOptions::new()
        .first_pipe_instance(true)
        .reject_remote_clients(true)
        .create(pipe_name)?;

    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            res = server.connect() => {
                match res {
                    Ok(()) => {
                        let connected = server;
                        // Create the next pipe instance immediately so concurrent UI clients
                        // (e.g. Main + Popup) can connect without waiting.
                        server = ServerOptions::new()
                            .reject_remote_clients(true)
                            .create(pipe_name)?;
                        let hub_clone = hub.clone();
                        let ctrl_clone = controller.clone();
                        let quit_clone = quit_tx.clone();
                        tokio::spawn(async move {
                            handle_client_stream(connected, hub_clone, ctrl_clone, quit_clone).await;
                        });
                    }
                    Err(_) => {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                }
            }
        }
    }

    Ok(())
}

#[cfg(target_os = "linux")]
pub async fn serve_ipc(
    hub: Arc<IpcHub>,
    controller: CoreController,
    quit_tx: mpsc::UnboundedSender<()>,
    shutdown_rx: watch::Receiver<bool>,
) -> std::io::Result<()> {
    let path = debuds_core::ipc::unix_socket_path();
    serve_unix_socket_at(&path, hub, controller, quit_tx, shutdown_rx).await
}

#[cfg(target_os = "linux")]
pub async fn serve_unix_socket_at(
    path: &std::path::Path,
    hub: Arc<IpcHub>,
    controller: CoreController,
    quit_tx: mpsc::UnboundedSender<()>,
    mut shutdown_rx: watch::Receiver<bool>,
) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    use tokio::net::UnixListener;

    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));

    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            res = listener.accept() => {
                if let Ok((stream, _addr)) = res {
                    let hub_clone = hub.clone();
                    let ctrl_clone = controller.clone();
                    let quit_clone = quit_tx.clone();
                    tokio::spawn(async move {
                        handle_client_stream(stream, hub_clone, ctrl_clone, quit_clone).await;
                    });
                }
            }
        }
    }

    let _ = std::fs::remove_file(path);
    Ok(())
}

/// Briefly connects to an already-running daemon and sends `FocusOrOpenMain`.
/// Returns `true` if an existing Main window was focused, `false` otherwise.
pub async fn send_focus_or_open_main_to_existing() -> bool {
    #[cfg(target_os = "windows")]
    {
        use tokio::net::windows::named_pipe::ClientOptions;
        let Ok(stream) = ClientOptions::new().open(debuds_core::ipc::windows_pipe_name()) else {
            return false;
        };
        send_focus_request_over_stream(stream).await
    }

    #[cfg(target_os = "linux")]
    {
        use tokio::net::UnixStream;
        let Ok(stream) = UnixStream::connect(debuds_core::ipc::unix_socket_path()).await else {
            return false;
        };
        send_focus_request_over_stream(stream).await
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        false
    }
}

async fn send_focus_request_over_stream<S>(mut stream: S) -> bool
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let req = ClientMessage {
        id: 1,
        request: ClientRequest::FocusOrOpenMain,
    };
    let Ok(encoded) = encode_message(&req) else {
        return false;
    };
    if stream.write_all(encoded.as_bytes()).await.is_err() {
        return false;
    }
    let _ = stream.flush().await;

    let mut reader = BufReader::new(stream);
    let mut line_buf = Vec::new();
    match tokio::time::timeout(
        Duration::from_millis(500),
        read_bounded_line(&mut reader, &mut line_buf),
    )
    .await
    {
        Ok(Ok(ReadLineStatus::Line(line))) => matches!(
            decode_message::<ServerMessage>(&line),
            Ok(ServerMessage::CommandResult { ok: true, .. })
        ),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "windows")]
    mod windows_ipc_tests {
        use super::*;
        use std::sync::atomic::AtomicBool;

        use debuds_core::model::{DisconnectedReason, ThemeMode};
        use debuds_core::transport::{
            BluetoothAddress, BluetoothTransport, RfcommStream, StreamEvent, TransportProbe,
            TransportSignal,
        };

        struct DummyStream;

        impl RfcommStream for DummyStream {
            async fn write_all(&self, _data: &[u8]) -> Result<(), ()> {
                Ok(())
            }
            async fn close(&self) {}
        }

        struct IdleTransport;

        impl BluetoothTransport for IdleTransport {
            type Stream = DummyStream;

            fn subscribe_signals(&self) -> mpsc::UnboundedReceiver<TransportSignal> {
                mpsc::unbounded_channel().1
            }

            async fn probe(&self) -> TransportProbe {
                TransportProbe::Unavailable(DisconnectedReason::Waiting)
            }

            async fn open(
                &self,
                _addr: BluetoothAddress,
                _cancel: &Arc<AtomicBool>,
            ) -> Result<(Self::Stream, mpsc::UnboundedReceiver<StreamEvent>), DisconnectedReason>
            {
                Err(DisconnectedReason::Waiting)
            }

            fn shutdown_sync(&self) {}
        }

        #[tokio::test]
        async fn windows_named_pipe_ipc_end_to_end() {
            use tokio::net::windows::named_pipe::ClientOptions;

            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let pipe_name = format!(r"\\.\pipe\debuds-test-{}-{nanos}", std::process::id());
            let data_dir = std::env::temp_dir()
                .join(format!("debuds_ipc_test_{}_{nanos}", std::process::id()));
            let _ = std::fs::remove_dir_all(&data_dir);

            let transport = Arc::new(IdleTransport);
            let (controller, actor_fut) = CoreController::start(transport, data_dir.clone(), false);
            let actor_handle = tokio::spawn(actor_fut);

            let hub = IpcHub::new();
            let (quit_tx, _quit_rx) = mpsc::unbounded_channel();
            let (shutdown_tx, shutdown_rx) = watch::channel(false);

            let mut state_rx = controller.subscribe_state();
            let hub_for_state = hub.clone();
            let state_forwarder = tokio::spawn(async move {
                while state_rx.changed().await.is_ok() {
                    let snap = state_rx.borrow().clone();
                    hub_for_state.broadcast_state(&snap);
                }
            });

            let server_pipe = pipe_name.clone();
            let server_hub = hub.clone();
            let server_ctrl = controller.clone();
            let server_handle = tokio::spawn(async move {
                let _ = serve_windows_pipe_at(
                    &server_pipe,
                    server_hub,
                    server_ctrl,
                    quit_tx,
                    shutdown_rx,
                )
                .await;
            });

            // Wait briefly for first pipe instance to be ready
            tokio::time::sleep(Duration::from_millis(40)).await;

            async fn read_msg<R: AsyncBufRead + Unpin>(reader: &mut R) -> ServerMessage {
                let mut buf = Vec::new();
                match tokio::time::timeout(
                    Duration::from_secs(2),
                    read_bounded_line(reader, &mut buf),
                )
                .await
                .expect("timeout reading server msg")
                .expect("io ok")
                {
                    ReadLineStatus::Line(line) => decode_message(&line).expect("valid server msg"),
                    _ => panic!("expected IPC line"),
                }
            }

            // 1. Connect Observer client and check FocusOrOpenMain returns ok=false ("no_main_window")
            let client_obs = ClientOptions::new().open(&pipe_name).expect("open obs");
            let (obs_r, mut obs_w) = tokio::io::split(client_obs);
            let mut obs_reader = BufReader::new(obs_r);

            let focus_req = encode_message(&ClientMessage {
                id: 1,
                request: ClientRequest::FocusOrOpenMain,
            })
            .expect("encode");
            obs_w.write_all(focus_req.as_bytes()).await.expect("write");
            let resp = read_msg(&mut obs_reader).await;
            assert_eq!(
                resp,
                ServerMessage::CommandResult {
                    id: 1,
                    ok: false,
                    error: Some("no_main_window".to_string()),
                }
            );

            // 2. Connect Main client, subscribe, verify initial State + CommandResult
            let client_main = ClientOptions::new().open(&pipe_name).expect("open main");
            let (main_r, mut main_w) = tokio::io::split(client_main);
            let mut main_reader = BufReader::new(main_r);

            let sub_main = encode_message(&ClientMessage {
                id: 2,
                request: ClientRequest::Subscribe { role: UiRole::Main },
            })
            .expect("encode");
            main_w.write_all(sub_main.as_bytes()).await.expect("write");

            let first = read_msg(&mut main_reader).await;
            assert!(matches!(first, ServerMessage::State(ref s) if s.theme == ThemeMode::System));
            let ack = read_msg(&mut main_reader).await;
            assert_eq!(
                ack,
                ServerMessage::CommandResult {
                    id: 2,
                    ok: true,
                    error: None,
                }
            );

            // 3. FocusOrOpenMain from Observer now returns ok=true AND Main receives FocusMainWindow
            let focus_req2 = encode_message(&ClientMessage {
                id: 3,
                request: ClientRequest::FocusOrOpenMain,
            })
            .expect("encode");
            obs_w.write_all(focus_req2.as_bytes()).await.expect("write");

            let focus_resp2 = read_msg(&mut obs_reader).await;
            assert_eq!(
                focus_resp2,
                ServerMessage::CommandResult {
                    id: 3,
                    ok: true,
                    error: None,
                }
            );
            let main_focus_evt = read_msg(&mut main_reader).await;
            assert_eq!(main_focus_evt, ServerMessage::FocusMainWindow);

            // 4. SetTheme(Dark) updates state and pushes live State to Main
            let theme_req = encode_message(&ClientMessage {
                id: 4,
                request: ClientRequest::SetTheme {
                    mode: ThemeMode::Dark,
                },
            })
            .expect("encode");
            obs_w.write_all(theme_req.as_bytes()).await.expect("write");

            let theme_ack = loop {
                let msg = read_msg(&mut obs_reader).await;
                if !matches!(msg, ServerMessage::State(_)) {
                    break msg;
                }
            };
            assert_eq!(
                theme_ack,
                ServerMessage::CommandResult {
                    id: 4,
                    ok: true,
                    error: None,
                }
            );
            let pushed_state = read_msg(&mut main_reader).await;
            assert!(
                matches!(pushed_state, ServerMessage::State(ref s) if s.theme == ThemeMode::Dark)
            );

            // 5. Connect Popup client, subscribe, trigger toggle_popup -> receives DismissPopup
            let client_popup = ClientOptions::new().open(&pipe_name).expect("open popup");
            let (popup_r, mut popup_w) = tokio::io::split(client_popup);
            let mut popup_reader = BufReader::new(popup_r);

            let sub_popup = encode_message(&ClientMessage {
                id: 5,
                request: ClientRequest::Subscribe {
                    role: UiRole::Popup,
                },
            })
            .expect("encode");
            popup_w
                .write_all(sub_popup.as_bytes())
                .await
                .expect("write");
            let _initial_popup_state = read_msg(&mut popup_reader).await;
            let _popup_sub_ack = read_msg(&mut popup_reader).await;

            hub.toggle_popup(None);
            let dismiss_evt = read_msg(&mut popup_reader).await;
            assert_eq!(dismiss_evt, ServerMessage::DismissPopup);

            // 6. OpenMainWindow from Popup focuses existing Main, dismisses Popup, and returns ok=true
            let open_req = encode_message(&ClientMessage {
                id: 6,
                request: ClientRequest::OpenMainWindow,
            })
            .expect("encode");
            popup_w.write_all(open_req.as_bytes()).await.expect("write");
            let main_focus_from_popup = read_msg(&mut main_reader).await;
            assert_eq!(main_focus_from_popup, ServerMessage::FocusMainWindow);
            let popup_msg1 = read_msg(&mut popup_reader).await;
            let popup_msg2 = read_msg(&mut popup_reader).await;
            let expected_ack = ServerMessage::CommandResult {
                id: 6,
                ok: true,
                error: None,
            };
            assert!(
                (popup_msg1 == ServerMessage::DismissPopup && popup_msg2 == expected_ack)
                    || (popup_msg1 == expected_ack && popup_msg2 == ServerMessage::DismissPopup),
                "expected DismissPopup + CommandResult(ok=true), got ({popup_msg1:?}, {popup_msg2:?})"
            );

            // Clean shutdown
            let _ = shutdown_tx.send(true);
            controller.shutdown_sync();
            drop(obs_w);
            drop(main_w);
            drop(popup_w);
            let _ = tokio::time::timeout(Duration::from_secs(2), server_handle).await;
            let _ = tokio::time::timeout(Duration::from_secs(2), actor_handle).await;
            state_forwarder.abort();
            let _ = std::fs::remove_dir_all(&data_dir);
        }
    }

    #[test]
    fn popup_spawn_guard_blocks_double_click_and_clears_on_popup_subscribe() {
        let hub = IpcHub::new();
        let mut spawns = 0usize;

        // First toggle starts spawn
        assert!(hub.toggle_popup_with(|| spawns += 1));
        assert_eq!(spawns, 1);

        // Immediate second toggle within 500ms is ignored while spawn is in flight
        assert!(!hub.toggle_popup_with(|| spawns += 1));
        assert_eq!(spawns, 1);

        // Once a Popup client subscribes, the in-flight guard clears
        let (tx, mut rx) = mpsc::unbounded_channel();
        let cid = hub.register_client(tx);
        hub.set_client_role(cid, UiRole::Popup);
        assert!(hub.popup_spawn_in_flight_at.lock().expect("lock").is_none());

        // Toggling while popup is connected dismisses it rather than spawning
        assert!(!hub.toggle_popup_with(|| spawns += 1));
        assert_eq!(spawns, 1);
        assert_eq!(rx.try_recv().ok(), Some(ServerMessage::DismissPopup));

        // Simulate expired in-flight timestamp (> 500ms) after popup closes
        hub.unregister_client(cid);
        *hub.last_popup_closed_at.lock().expect("lock") = None;
        *hub.popup_spawn_in_flight_at.lock().expect("lock") =
            Some(Instant::now() - POPUP_SPAWN_GUARD - Duration::from_millis(10));
        assert!(hub.toggle_popup_with(|| spawns += 1));
        assert_eq!(spawns, 2);
    }

    #[test]
    fn open_main_focuses_existing_or_spawns_and_dismisses_popups() {
        let hub = IpcHub::new();
        let (popup_tx, mut popup_rx) = mpsc::unbounded_channel();
        let popup_id = hub.register_client(popup_tx);
        hub.set_client_role(popup_id, UiRole::Popup);

        // No Main window connected -> spawns main and dismisses popup
        let mut spawns = 0usize;
        assert!(!hub.focus_or_spawn_main_with(|| spawns += 1));
        assert_eq!(spawns, 1);
        assert!(hub.dismiss_popups());
        assert_eq!(popup_rx.try_recv().ok(), Some(ServerMessage::DismissPopup));

        // With Main window connected -> focuses existing main (no spawn) and dismisses popup
        let (main_tx, mut main_rx) = mpsc::unbounded_channel();
        let main_id = hub.register_client(main_tx);
        hub.set_client_role(main_id, UiRole::Main);

        assert!(hub.focus_or_spawn_main_with(|| spawns += 1));
        assert_eq!(spawns, 1);
        assert_eq!(
            main_rx.try_recv().ok(),
            Some(ServerMessage::FocusMainWindow)
        );
        assert!(hub.dismiss_popups());
        assert_eq!(popup_rx.try_recv().ok(), Some(ServerMessage::DismissPopup));
    }

    #[test]
    fn open_tray_menu_dismisses_popups_and_guards_double_right_click() {
        let hub = IpcHub::new();
        let mut popup_spawns = 0usize;
        let mut menu_spawns = 0usize;

        // Left-click spawns popup
        assert!(hub.toggle_popup_with(|| popup_spawns += 1));
        assert_eq!(popup_spawns, 1);

        // Register active popup client
        let (popup_tx, mut popup_rx) = mpsc::unbounded_channel();
        let popup_id = hub.register_client(popup_tx);
        hub.set_client_role(popup_id, UiRole::Popup);

        // Right-click immediately after left-click is NOT blocked and dismisses active popup
        assert!(hub.open_tray_menu_with(|| menu_spawns += 1));
        assert_eq!(menu_spawns, 1);
        assert_eq!(popup_rx.try_recv().ok(), Some(ServerMessage::DismissPopup));

        // Rapid second right-click within 250ms is suppressed
        assert!(!hub.open_tray_menu_with(|| menu_spawns += 1));
        assert_eq!(menu_spawns, 1);

        // After 250ms guard expires, right-click spawns again
        *hub.menu_spawn_in_flight_at.lock().expect("lock") =
            Some(Instant::now() - MENU_SPAWN_GUARD - Duration::from_millis(10));
        assert!(hub.open_tray_menu_with(|| menu_spawns += 1));
        assert_eq!(menu_spawns, 2);
    }
}
