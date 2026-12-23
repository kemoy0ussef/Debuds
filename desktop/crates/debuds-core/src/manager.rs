use std::borrow::Cow;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;

use crate::model::{
    AppStateSnapshot, CaseBattery, ConnectionStatus, DeviceSnapshot, DisconnectedReason,
    LowLatencyState, ThemeMode,
};
use crate::protocol::{
    BATTERY_REQUEST, BatterySlot, FrameDecoder, HANDSHAKE_REQUEST, HandshakeFrame, LowLatencyAck,
    TelemetryReading, classify_handshake_frame, encode_low_latency_command,
    parse_battery_telemetry, parse_low_latency_ack,
};
use crate::storage::{AppPreferencesStore, CaseBatteryStore, StoredPreferences};
use crate::transport::{
    BluetoothTransport, RfcommStream, StreamEvent, TransportProbe, TransportSignal,
};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(3);
const HANDSHAKE_FALLBACK_PROBE_DELAY: Duration = Duration::from_secs(1);
const STRATEGY_RETRY_COOLDOWN: Duration = Duration::from_millis(300);
const INITIAL_TELEMETRY_TIMEOUT: Duration = Duration::from_secs(2);
const TELEMETRY_POLL_INTERVAL: Duration = Duration::from_secs(5);
const LOW_LATENCY_ACK_TIMEOUT: Duration = Duration::from_millis(2500);
const AUTO_LOW_LATENCY_RETRY_DELAY: Duration = Duration::from_millis(400);
const MAX_MISSED_POLLS: u8 = 2;
const FAST_CONNECT_RETRY_MS: [u64; 4] = [400, 800, 1500, 2500];
const BACKOFF_INITIAL_SECS: u64 = 5;
const BACKOFF_MAX_SECS: u64 = 30;
const FAST_OS_LINK_RECHECK_SECS: u64 = 3;
const IDLE_WAITING_RECHECK_SECS: u64 = 4;

enum ActorCommand {
    SetLowLatency {
        enabled: bool,
        reply: oneshot::Sender<Result<DeviceSnapshot, String>>,
    },
    RetryConnection,
    Shutdown,
}

#[derive(Clone)]
pub struct CoreController {
    state_tx: watch::Sender<AppStateSnapshot>,
    cmd_tx: mpsc::UnboundedSender<ActorCommand>,
    cancel_connect: Arc<AtomicBool>,
    shutdown_transport: Arc<dyn Fn() + Send + Sync>,
    prefs_store: AppPreferencesStore,
    prefs_lock: Arc<Mutex<StoredPreferences>>,
    auto_low_latency: Arc<AtomicBool>,
}

impl CoreController {
    pub fn start<T: BluetoothTransport>(
        transport: Arc<T>,
        app_data_dir: PathBuf,
        initial_system_dark: bool,
    ) -> (Self, impl Future<Output = ()> + Send) {
        let store = CaseBatteryStore::new(app_data_dir.clone());
        let prefs_store = AppPreferencesStore::new(app_data_dir);
        let initial_prefs = prefs_store.load();
        let auto_low_latency = Arc::new(AtomicBool::new(initial_prefs.auto_low_latency));
        let prefs_lock = Arc::new(Mutex::new(initial_prefs));

        let initial_case = store.load();
        let initial_state = AppStateSnapshot {
            device: DeviceSnapshot::initial(initial_case),
            auto_low_latency: initial_prefs.auto_low_latency,
            launch_at_login: initial_prefs.launch_at_login,
            theme: initial_prefs.theme,
            system_dark: initial_system_dark,
        };
        let (state_tx, _state_rx) = watch::channel(initial_state);
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let cancel_connect = Arc::new(AtomicBool::new(false));

        let shutdown_transport_ref = transport.clone();
        let shutdown_transport: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            shutdown_transport_ref.shutdown_sync();
        });

        let last_case_updated_at = initial_case.and_then(|c| c.updated_at);
        let actor = ManagerActor {
            store,
            state_tx: state_tx.clone(),
            transport,
            auto_low_latency: auto_low_latency.clone(),
            cancel_connect: cancel_connect.clone(),
            last_case_percentage: initial_case.map(|c| c.percentage),
            last_case_updated_at,
            last_persisted_at: last_case_updated_at,
            case_dirty_for_disk: false,
            counter: 0x90,
            auto_low_latency_applied_in_epoch: false,
            manual_low_latency_override_in_epoch: false,
            shutdown_requested: false,
        };

        let controller = Self {
            state_tx,
            cmd_tx,
            cancel_connect,
            shutdown_transport,
            prefs_store,
            prefs_lock,
            auto_low_latency,
        };

        (controller, actor.run(cmd_rx))
    }

    pub fn subscribe_state(&self) -> watch::Receiver<AppStateSnapshot> {
        self.state_tx.subscribe()
    }

    pub fn current_state(&self) -> AppStateSnapshot {
        self.state_tx.borrow().clone()
    }

    pub async fn set_low_latency(&self, enabled: bool) -> Result<DeviceSnapshot, String> {
        let (tx, rx) = oneshot::channel();
        self.cmd_tx
            .send(ActorCommand::SetLowLatency { enabled, reply: tx })
            .map_err(|_| "Device service unavailable".to_string())?;
        rx.await
            .map_err(|_| "Device service unavailable".to_string())?
    }

    pub fn set_auto_low_latency(&self, enabled: bool) -> Result<bool, String> {
        {
            let mut guard = match self.prefs_lock.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            let mut candidate = *guard;
            candidate.auto_low_latency = enabled;
            if let Err(err) = self.prefs_store.save(candidate) {
                crate::logging::log_error("storage", &format!("failed to save preferences: {err}"));
                return Err("Unable to save preference".to_string());
            }
            *guard = candidate;
        }
        self.auto_low_latency.store(enabled, Ordering::Release);
        self.state_tx.send_if_modified(|state| {
            if state.auto_low_latency != enabled {
                state.auto_low_latency = enabled;
                true
            } else {
                false
            }
        });
        Ok(enabled)
    }

    pub fn set_launch_at_login(&self, enabled: bool) -> Result<bool, String> {
        {
            let mut guard = match self.prefs_lock.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            let mut candidate = *guard;
            candidate.launch_at_login = enabled;
            if let Err(err) = self.prefs_store.save(candidate) {
                crate::logging::log_error("storage", &format!("failed to save preferences: {err}"));
                return Err("Unable to save preference".to_string());
            }
            *guard = candidate;
        }
        self.state_tx.send_if_modified(|state| {
            if state.launch_at_login != enabled {
                state.launch_at_login = enabled;
                true
            } else {
                false
            }
        });
        Ok(enabled)
    }

    pub fn set_theme(&self, mode: ThemeMode) -> Result<ThemeMode, String> {
        {
            let mut guard = match self.prefs_lock.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            let mut candidate = *guard;
            candidate.theme = mode;
            if let Err(err) = self.prefs_store.save(candidate) {
                crate::logging::log_error("storage", &format!("failed to save preferences: {err}"));
                return Err("Unable to save preference".to_string());
            }
            *guard = candidate;
        }
        self.state_tx.send_if_modified(|state| {
            if state.theme != mode {
                state.theme = mode;
                true
            } else {
                false
            }
        });
        Ok(mode)
    }

    pub fn retry_connection(&self) -> Result<(), String> {
        self.cmd_tx
            .send(ActorCommand::RetryConnection)
            .map_err(|_| "Device service unavailable".to_string())
    }

    pub fn shutdown_sync(&self) {
        self.cancel_connect.store(true, Ordering::Release);
        let _ = self.cmd_tx.send(ActorCommand::Shutdown);
        (self.shutdown_transport)();
    }
}

struct ManagerActor<T: BluetoothTransport> {
    store: CaseBatteryStore,
    state_tx: watch::Sender<AppStateSnapshot>,
    transport: Arc<T>,
    auto_low_latency: Arc<AtomicBool>,
    cancel_connect: Arc<AtomicBool>,
    last_case_percentage: Option<u8>,
    last_case_updated_at: Option<u64>,
    last_persisted_at: Option<u64>,
    case_dirty_for_disk: bool,
    counter: u8,
    auto_low_latency_applied_in_epoch: bool,
    manual_low_latency_override_in_epoch: bool,
    shutdown_requested: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HandshakeOutcome {
    Ready {
        initial_telemetry: Option<TelemetryReading>,
    },
    RetryNextTarget,
    Aborted,
    SystemSuspend,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionPrepOutcome {
    Ready,
    Aborted,
    SystemSuspend,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CooldownOutcome {
    Continue,
    Aborted,
    SystemSuspend,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionExit {
    LostConnection,
    SystemSuspend,
    Shutdown,
}

#[derive(Debug, Default, Clone, Copy)]
struct DrainedSignals {
    system_suspend: bool,
    wake_or_resume: bool,
}

struct PendingLowLatency {
    counter: u8,
    target_enabled: bool,
    reply: Option<oneshot::Sender<Result<DeviceSnapshot, String>>>,
    is_auto: bool,
    auto_retries_remaining: u8,
    deadline: Instant,
}

struct ActiveSessionState {
    shutdown_requested: bool,
    counter: u8,
    auto_low_latency_enabled: bool,
    auto_low_latency_applied_in_epoch: bool,
    manual_low_latency_override_in_epoch: bool,
}

trait SessionHost {
    fn on_telemetry(&mut self, reading: TelemetryReading);
    fn set_low_latency_pending(&self, pending: bool);
    fn set_low_latency_confirmed(&self, enabled: bool) -> DeviceSnapshot;
    fn flush_case_battery_to_disk(&mut self);
    fn set_system_dark(&self, is_dark: bool);
}

impl<T: BluetoothTransport> SessionHost for ManagerActor<T> {
    fn on_telemetry(&mut self, reading: TelemetryReading) {
        self.apply_telemetry_and_emit(reading);
    }

    fn set_low_latency_pending(&self, pending: bool) {
        self.set_low_latency_pending(pending);
    }

    fn set_low_latency_confirmed(&self, enabled: bool) -> DeviceSnapshot {
        self.set_low_latency_confirmed(enabled)
    }

    fn flush_case_battery_to_disk(&mut self) {
        self.flush_case_battery_to_disk();
    }

    fn set_system_dark(&self, is_dark: bool) {
        self.set_system_dark(is_dark);
    }
}

impl<T: BluetoothTransport> ManagerActor<T> {
    async fn run(mut self, mut cmd_rx: mpsc::UnboundedReceiver<ActorCommand>) {
        let mut sig_rx = self.transport.subscribe_signals();
        let mut fast_retry_index: usize = 0;
        let mut backoff_secs = BACKOFF_INITIAL_SECS;

        while !self.shutdown_requested {
            let probe = self.transport.probe().await;
            match probe {
                TransportProbe::Unavailable(reason) => {
                    fast_retry_index = 0;
                    self.set_disconnected(reason);
                    let wait_duration = match reason {
                        DisconnectedReason::PermissionRequired
                        | DisconnectedReason::BluetoothOff => Duration::from_secs(60),
                        DisconnectedReason::NotPaired => Duration::from_secs(5),
                        DisconnectedReason::Waiting => {
                            Duration::from_secs(IDLE_WAITING_RECHECK_SECS)
                        }
                    };
                    let wake_immediately = self
                        .wait_for_reconnect(wait_duration, &mut cmd_rx, &mut sig_rx)
                        .await;
                    if wake_immediately {
                        fast_retry_index = 0;
                        backoff_secs = BACKOFF_INITIAL_SECS;
                    }
                }
                TransportProbe::Ready { targets } => {
                    self.set_connecting();
                    let total_targets = targets.len();
                    let mut connected_once = false;
                    let mut session_exit: Option<SessionExit> = None;
                    let mut suspended = false;

                    for (idx, target) in targets.into_iter().enumerate() {
                        let drained = self.drain_pending_signals(&mut sig_rx);
                        if drained.system_suspend {
                            suspended = true;
                            break;
                        }
                        if self.shutdown_requested {
                            break;
                        }

                        let (socket, mut rx_bytes) =
                            match self.transport.open(target, &self.cancel_connect).await {
                                Ok(conn) => conn,
                                Err(_) => {
                                    if idx + 1 < total_targets {
                                        match self
                                            .wait_strategy_cooldown(
                                                STRATEGY_RETRY_COOLDOWN,
                                                &mut cmd_rx,
                                                &mut sig_rx,
                                            )
                                            .await
                                        {
                                            CooldownOutcome::Continue => {}
                                            CooldownOutcome::Aborted => break,
                                            CooldownOutcome::SystemSuspend => {
                                                suspended = true;
                                                break;
                                            }
                                        }
                                    }
                                    continue;
                                }
                            };

                        let mut decoder = FrameDecoder::new();

                        let initial_telemetry = match self
                            .await_handshake(
                                &socket,
                                &mut rx_bytes,
                                &mut decoder,
                                &mut cmd_rx,
                                &mut sig_rx,
                            )
                            .await
                        {
                            HandshakeOutcome::Ready { initial_telemetry } => initial_telemetry,
                            HandshakeOutcome::RetryNextTarget => {
                                socket.close().await;
                                if idx + 1 < total_targets {
                                    match self
                                        .wait_strategy_cooldown(
                                            STRATEGY_RETRY_COOLDOWN,
                                            &mut cmd_rx,
                                            &mut sig_rx,
                                        )
                                        .await
                                    {
                                        CooldownOutcome::Continue => {}
                                        CooldownOutcome::Aborted => break,
                                        CooldownOutcome::SystemSuspend => {
                                            suspended = true;
                                            break;
                                        }
                                    }
                                }
                                continue;
                            }
                            HandshakeOutcome::SystemSuspend => {
                                socket.close().await;
                                suspended = true;
                                break;
                            }
                            HandshakeOutcome::Aborted => {
                                socket.close().await;
                                break;
                            }
                        };

                        connected_once = true;
                        fast_retry_index = 0;
                        backoff_secs = BACKOFF_INITIAL_SECS;

                        if let Some(reading) = initial_telemetry {
                            self.apply_telemetry_without_emit(reading);
                        } else {
                            match self
                                .await_initial_telemetry(
                                    &socket,
                                    &mut rx_bytes,
                                    &mut decoder,
                                    &mut cmd_rx,
                                    &mut sig_rx,
                                )
                                .await
                            {
                                SessionPrepOutcome::Ready => {}
                                SessionPrepOutcome::SystemSuspend => {
                                    socket.close().await;
                                    suspended = true;
                                    break;
                                }
                                SessionPrepOutcome::Aborted => {
                                    socket.close().await;
                                    break;
                                }
                            }
                        }

                        let exit = self
                            .run_active_session(
                                &socket,
                                &mut rx_bytes,
                                &mut decoder,
                                &mut cmd_rx,
                                &mut sig_rx,
                            )
                            .await;
                        socket.close().await;
                        session_exit = Some(exit);
                        break;
                    }

                    let drained = self.drain_pending_signals(&mut sig_rx);
                    if drained.system_suspend {
                        suspended = true;
                    }

                    if self.shutdown_requested {
                        break;
                    }

                    if suspended || session_exit == Some(SessionExit::SystemSuspend) {
                        fast_retry_index = 0;
                        backoff_secs = BACKOFF_INITIAL_SECS;
                        self.set_disconnected(DisconnectedReason::Waiting);
                        self.wait_until_resume(&mut cmd_rx, &mut sig_rx).await;
                        continue;
                    }

                    if session_exit == Some(SessionExit::Shutdown) {
                        break;
                    }

                    self.set_disconnected(DisconnectedReason::Waiting);
                    let delay = if drained.wake_or_resume {
                        fast_retry_index = 0;
                        backoff_secs = BACKOFF_INITIAL_SECS;
                        Duration::from_millis(FAST_CONNECT_RETRY_MS[0])
                    } else if connected_once {
                        Duration::from_secs(FAST_OS_LINK_RECHECK_SECS)
                    } else if let Some(&fast_ms) = FAST_CONNECT_RETRY_MS.get(fast_retry_index) {
                        fast_retry_index += 1;
                        Duration::from_millis(fast_ms)
                    } else {
                        let d = Duration::from_secs(backoff_secs);
                        backoff_secs = (backoff_secs * 2).min(BACKOFF_MAX_SECS);
                        d
                    };

                    if self
                        .wait_for_reconnect(delay, &mut cmd_rx, &mut sig_rx)
                        .await
                    {
                        fast_retry_index = 0;
                        backoff_secs = BACKOFF_INITIAL_SECS;
                    }
                }
            }
        }
    }

    async fn wait_until_resume(
        &mut self,
        cmd_rx: &mut mpsc::UnboundedReceiver<ActorCommand>,
        sig_rx: &mut mpsc::UnboundedReceiver<TransportSignal>,
    ) {
        let fallback = tokio::time::sleep(Duration::from_secs(15));
        tokio::pin!(fallback);

        loop {
            tokio::select! {
                () = &mut fallback => return,
                cmd = cmd_rx.recv() => {
                    match cmd {
                        Some(ActorCommand::SetLowLatency { reply, .. }) => {
                            let _ = reply.send(Err("Earbuds are disconnected".into()));
                        }
                        Some(ActorCommand::RetryConnection) => return,
                        Some(ActorCommand::Shutdown) | None => {
                            self.shutdown_requested = true;
                            return;
                        }
                    }
                }
                sig = sig_rx.recv() => {
                    match sig {
                        Some(TransportSignal::SystemResume | TransportSignal::WakeReconnect) => {
                            return;
                        }
                        Some(TransportSignal::SystemThemeChanged { is_dark }) => {
                            self.set_system_dark(is_dark);
                        }
                        Some(TransportSignal::SystemSuspend) | None => {}
                    }
                }
            }
        }
    }

    async fn wait_strategy_cooldown(
        &mut self,
        duration: Duration,
        cmd_rx: &mut mpsc::UnboundedReceiver<ActorCommand>,
        sig_rx: &mut mpsc::UnboundedReceiver<TransportSignal>,
    ) -> CooldownOutcome {
        let sleep = tokio::time::sleep(duration);
        tokio::pin!(sleep);

        loop {
            tokio::select! {
                () = &mut sleep => return CooldownOutcome::Continue,
                cmd = cmd_rx.recv() => {
                    match cmd {
                        Some(ActorCommand::SetLowLatency { reply, .. }) => {
                            let _ = reply.send(Err("Connecting to earbuds".into()));
                        }
                        Some(ActorCommand::RetryConnection) => {}
                        Some(ActorCommand::Shutdown) | None => {
                            self.shutdown_requested = true;
                            return CooldownOutcome::Aborted;
                        }
                    }
                }
                sig = sig_rx.recv() => {
                    match sig {
                        Some(TransportSignal::SystemSuspend) => {
                            return CooldownOutcome::SystemSuspend;
                        }
                        Some(TransportSignal::SystemThemeChanged { is_dark }) => {
                            self.set_system_dark(is_dark);
                        }
                        Some(TransportSignal::WakeReconnect | TransportSignal::SystemResume)
                        | None => {}
                    }
                }
            }
        }
    }

    async fn wait_for_reconnect(
        &mut self,
        duration: Duration,
        cmd_rx: &mut mpsc::UnboundedReceiver<ActorCommand>,
        sig_rx: &mut mpsc::UnboundedReceiver<TransportSignal>,
    ) -> bool {
        let sleep = tokio::time::sleep(duration);
        tokio::pin!(sleep);

        loop {
            tokio::select! {
                () = &mut sleep => return false,
                cmd = cmd_rx.recv() => {
                    match cmd {
                        Some(ActorCommand::SetLowLatency { reply, .. }) => {
                            let _ = reply.send(Err("Earbuds are disconnected".into()));
                        }
                        Some(ActorCommand::RetryConnection) => {
                            return true;
                        }
                        Some(ActorCommand::Shutdown) | None => {
                            self.shutdown_requested = true;
                            return false;
                        }
                    }
                }
                sig = sig_rx.recv() => {
                    match sig {
                        Some(TransportSignal::WakeReconnect | TransportSignal::SystemResume) => {
                            return true;
                        }
                        Some(TransportSignal::SystemThemeChanged { is_dark }) => {
                            self.set_system_dark(is_dark);
                        }
                        Some(TransportSignal::SystemSuspend) => {
                            self.set_disconnected(DisconnectedReason::Waiting);
                            self.wait_until_resume(cmd_rx, sig_rx).await;
                            return true;
                        }
                        None => {}
                    }
                }
            }
        }
    }

    async fn await_handshake(
        &mut self,
        socket: &T::Stream,
        rx_bytes: &mut mpsc::UnboundedReceiver<StreamEvent>,
        decoder: &mut FrameDecoder,
        cmd_rx: &mut mpsc::UnboundedReceiver<ActorCommand>,
        sig_rx: &mut mpsc::UnboundedReceiver<TransportSignal>,
    ) -> HandshakeOutcome {
        let state_tx = self.state_tx.clone();
        run_handshake_exchange(
            |frame| socket.write_all(frame),
            |is_dark| {
                state_tx.send_if_modified(|state| {
                    if state.system_dark != is_dark {
                        state.system_dark = is_dark;
                        true
                    } else {
                        false
                    }
                });
            },
            rx_bytes,
            decoder,
            cmd_rx,
            sig_rx,
            &mut self.shutdown_requested,
            HANDSHAKE_FALLBACK_PROBE_DELAY,
            HANDSHAKE_TIMEOUT,
        )
        .await
    }

    async fn await_initial_telemetry(
        &mut self,
        socket: &T::Stream,
        rx_bytes: &mut mpsc::UnboundedReceiver<StreamEvent>,
        decoder: &mut FrameDecoder,
        cmd_rx: &mut mpsc::UnboundedReceiver<ActorCommand>,
        sig_rx: &mut mpsc::UnboundedReceiver<TransportSignal>,
    ) -> SessionPrepOutcome {
        if socket.write_all(&BATTERY_REQUEST).await.is_err() {
            return SessionPrepOutcome::Aborted;
        }

        let deadline = tokio::time::sleep(INITIAL_TELEMETRY_TIMEOUT);
        tokio::pin!(deadline);

        loop {
            tokio::select! {
                () = &mut deadline => return SessionPrepOutcome::Ready,
                ev = rx_bytes.recv() => {
                    match ev {
                        Some(StreamEvent::Bytes(chunk)) => {
                            for frame in decoder.push(&chunk) {
                                if let Some(reading) = parse_battery_telemetry(&frame) {
                                    self.apply_telemetry_without_emit(reading);
                                    return SessionPrepOutcome::Ready;
                                }
                            }
                        }
                        Some(StreamEvent::Disconnected) | None => {
                            return SessionPrepOutcome::Aborted;
                        }
                    }
                }
                cmd = cmd_rx.recv() => {
                    match cmd {
                        Some(ActorCommand::SetLowLatency { reply, .. }) => {
                            let _ = reply.send(Err("Connecting to earbuds".into()));
                        }
                        Some(ActorCommand::RetryConnection) => {}
                        Some(ActorCommand::Shutdown) | None => {
                            self.shutdown_requested = true;
                            return SessionPrepOutcome::Aborted;
                        }
                    }
                }
                sig = sig_rx.recv() => {
                    match sig {
                        Some(TransportSignal::SystemSuspend) => {
                            return SessionPrepOutcome::SystemSuspend;
                        }
                        Some(TransportSignal::SystemThemeChanged { is_dark }) => {
                            self.set_system_dark(is_dark);
                        }
                        Some(TransportSignal::WakeReconnect | TransportSignal::SystemResume)
                        | None => {}
                    }
                }
            }
        }
    }

    async fn run_active_session(
        &mut self,
        socket: &T::Stream,
        rx_bytes: &mut mpsc::UnboundedReceiver<StreamEvent>,
        decoder: &mut FrameDecoder,
        cmd_rx: &mut mpsc::UnboundedReceiver<ActorCommand>,
        sig_rx: &mut mpsc::UnboundedReceiver<TransportSignal>,
    ) -> SessionExit {
        self.set_connected();

        let mut state = ActiveSessionState {
            shutdown_requested: self.shutdown_requested,
            counter: self.counter,
            auto_low_latency_enabled: self.auto_low_latency.load(Ordering::Acquire),
            auto_low_latency_applied_in_epoch: self.auto_low_latency_applied_in_epoch,
            manual_low_latency_override_in_epoch: self.manual_low_latency_override_in_epoch,
        };

        let exit = run_active_session_loop(
            |frame: Cow<'static, [u8]>| async move { socket.write_all(&frame).await },
            rx_bytes,
            decoder,
            cmd_rx,
            sig_rx,
            &mut state,
            self,
            TELEMETRY_POLL_INTERVAL,
            LOW_LATENCY_ACK_TIMEOUT,
            AUTO_LOW_LATENCY_RETRY_DELAY,
        )
        .await;

        self.shutdown_requested = state.shutdown_requested;
        self.counter = state.counter;
        self.auto_low_latency_applied_in_epoch = state.auto_low_latency_applied_in_epoch;
        self.manual_low_latency_override_in_epoch = state.manual_low_latency_override_in_epoch;
        exit
    }

    fn drain_pending_signals(
        &mut self,
        sig_rx: &mut mpsc::UnboundedReceiver<TransportSignal>,
    ) -> DrainedSignals {
        let mut drained = DrainedSignals::default();
        while let Ok(sig) = sig_rx.try_recv() {
            match sig {
                TransportSignal::SystemSuspend => drained.system_suspend = true,
                TransportSignal::SystemResume | TransportSignal::WakeReconnect => {
                    drained.wake_or_resume = true;
                }
                TransportSignal::SystemThemeChanged { is_dark } => {
                    self.set_system_dark(is_dark);
                }
            }
        }
        drained
    }

    fn update_device_and_emit<F>(&self, mutate: F) -> DeviceSnapshot
    where
        F: FnOnce(&mut DeviceSnapshot),
    {
        self.state_tx.send_if_modified(|state| {
            let prev = state.device.clone();
            mutate(&mut state.device);
            state.device != prev
        });
        self.state_tx.borrow().device.clone()
    }

    fn set_system_dark(&self, is_dark: bool) {
        self.state_tx.send_if_modified(|state| {
            if state.system_dark != is_dark {
                state.system_dark = is_dark;
                true
            } else {
                false
            }
        });
    }

    fn set_connecting(&self) {
        self.update_device_and_emit(|snap| {
            snap.status = ConnectionStatus::Connecting;
            snap.reason = None;
        });
    }

    fn set_connected(&self) {
        self.update_device_and_emit(|snap| {
            snap.status = ConnectionStatus::Connected;
            snap.reason = None;
        });
    }

    fn set_disconnected(&mut self, reason: DisconnectedReason) {
        self.auto_low_latency_applied_in_epoch = false;
        self.manual_low_latency_override_in_epoch = false;
        self.flush_case_battery_to_disk();
        let last_case = self.last_case_percentage;
        let last_updated_at = self.last_case_updated_at;
        self.update_device_and_emit(|snap| {
            snap.status = ConnectionStatus::Disconnected;
            snap.reason = Some(reason);
            snap.left = None;
            snap.right = None;
            snap.case_battery = CaseBattery {
                percentage: last_case,
                is_charging: false,
                is_live: false,
                last_updated_at,
            };
            snap.low_latency = LowLatencyState {
                enabled: None,
                pending: false,
            };
        });
    }

    fn set_low_latency_pending(&self, pending: bool) {
        self.update_device_and_emit(|snap| {
            snap.low_latency.pending = pending;
        });
    }

    fn set_low_latency_confirmed(&self, enabled: bool) -> DeviceSnapshot {
        self.update_device_and_emit(|snap| {
            snap.low_latency = LowLatencyState {
                enabled: Some(enabled),
                pending: false,
            };
        })
    }

    fn apply_telemetry_without_emit(&mut self, reading: TelemetryReading) {
        let next_case = self.resolve_case_battery(reading.case_slot);
        self.state_tx.send_if_modified(|state| {
            state.device.left = reading.left;
            state.device.right = reading.right;
            state.device.case_battery = next_case;
            false
        });
    }

    fn apply_telemetry_and_emit(&mut self, reading: TelemetryReading) {
        let next_case = self.resolve_case_battery(reading.case_slot);
        self.update_device_and_emit(|snap| {
            snap.left = reading.left;
            snap.right = reading.right;
            snap.case_battery = next_case;
        });
    }

    fn flush_case_battery_to_disk(&mut self) {
        if self.case_dirty_for_disk
            && let Some(pct) = self.last_case_percentage
        {
            match self.store.save(pct, self.last_case_updated_at) {
                Ok(()) => {
                    self.last_persisted_at = self.last_case_updated_at;
                    self.case_dirty_for_disk = false;
                }
                Err(err) => {
                    crate::logging::log_error(
                        "storage",
                        &format!("failed to flush case battery: {err}"),
                    );
                }
            }
        }
    }

    fn resolve_case_battery(&mut self, slot: BatterySlot) -> CaseBattery {
        match slot {
            BatterySlot::Connected(battery) => {
                let now = now_unix_secs();
                let pct_changed = self.last_case_percentage != Some(battery.percentage);
                self.last_case_percentage = Some(battery.percentage);
                if now.is_some() {
                    self.last_case_updated_at = now;
                }
                let persist_interval_elapsed =
                    match (self.last_case_updated_at, self.last_persisted_at) {
                        (Some(curr), Some(prev)) => curr.saturating_sub(prev) >= 60,
                        (Some(_), None) => true,
                        _ => false,
                    };
                if pct_changed || persist_interval_elapsed {
                    match self
                        .store
                        .save(battery.percentage, self.last_case_updated_at)
                    {
                        Ok(()) => {
                            self.last_persisted_at = self.last_case_updated_at;
                            self.case_dirty_for_disk = false;
                        }
                        Err(err) => {
                            crate::logging::log_error(
                                "storage",
                                &format!("failed to save case battery: {err}"),
                            );
                            self.case_dirty_for_disk = true;
                        }
                    }
                } else {
                    self.case_dirty_for_disk = true;
                }
                CaseBattery {
                    percentage: Some(battery.percentage),
                    is_charging: battery.is_charging,
                    is_live: true,
                    last_updated_at: self.last_case_updated_at,
                }
            }
            BatterySlot::Disconnected => {
                self.flush_case_battery_to_disk();
                CaseBattery {
                    percentage: self.last_case_percentage,
                    is_charging: false,
                    is_live: false,
                    last_updated_at: self.last_case_updated_at,
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_handshake_exchange<F, Fut, OnTheme>(
    mut write_frame: F,
    mut on_theme_change: OnTheme,
    rx_bytes: &mut mpsc::UnboundedReceiver<StreamEvent>,
    decoder: &mut FrameDecoder,
    cmd_rx: &mut mpsc::UnboundedReceiver<ActorCommand>,
    sig_rx: &mut mpsc::UnboundedReceiver<TransportSignal>,
    shutdown_requested: &mut bool,
    fallback_delay: Duration,
    timeout: Duration,
) -> HandshakeOutcome
where
    F: FnMut(&'static [u8]) -> Fut,
    Fut: Future<Output = Result<(), ()>>,
    OnTheme: FnMut(bool),
{
    if write_frame(&HANDSHAKE_REQUEST).await.is_err() {
        return HandshakeOutcome::RetryNextTarget;
    }

    let fallback_sleep = tokio::time::sleep(fallback_delay);
    tokio::pin!(fallback_sleep);
    let mut fallback_sent = false;

    let deadline = tokio::time::sleep(timeout);
    tokio::pin!(deadline);

    loop {
        tokio::select! {
            () = &mut fallback_sleep, if !fallback_sent => {
                fallback_sent = true;
                if write_frame(&BATTERY_REQUEST).await.is_err() {
                    return HandshakeOutcome::RetryNextTarget;
                }
            }
            () = &mut deadline => return HandshakeOutcome::RetryNextTarget,
            ev = rx_bytes.recv() => {
                match ev {
                    Some(StreamEvent::Bytes(chunk)) => {
                        for frame in decoder.push(&chunk) {
                            match classify_handshake_frame(&frame) {
                                Some(HandshakeFrame::Ack) => {
                                    return HandshakeOutcome::Ready {
                                        initial_telemetry: None,
                                    };
                                }
                                Some(HandshakeFrame::Telemetry(reading)) => {
                                    return HandshakeOutcome::Ready {
                                        initial_telemetry: Some(reading),
                                    };
                                }
                                None => {}
                            }
                        }
                    }
                    Some(StreamEvent::Disconnected) | None => {
                        return HandshakeOutcome::RetryNextTarget;
                    }
                }
            }
            cmd = cmd_rx.recv() => {
                match cmd {
                    Some(ActorCommand::SetLowLatency { reply, .. }) => {
                        let _ = reply.send(Err("Connecting to earbuds".into()));
                    }
                    Some(ActorCommand::RetryConnection) => {}
                    Some(ActorCommand::Shutdown) | None => {
                        *shutdown_requested = true;
                        return HandshakeOutcome::Aborted;
                    }
                }
            }
            sig = sig_rx.recv() => {
                match sig {
                    Some(TransportSignal::SystemSuspend) => {
                        return HandshakeOutcome::SystemSuspend;
                    }
                    Some(TransportSignal::SystemThemeChanged { is_dark }) => {
                        on_theme_change(is_dark);
                    }
                    Some(TransportSignal::WakeReconnect | TransportSignal::SystemResume) | None => {}
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_active_session_loop<W, WFut, H>(
    mut write_frame: W,
    rx_bytes: &mut mpsc::UnboundedReceiver<StreamEvent>,
    decoder: &mut FrameDecoder,
    cmd_rx: &mut mpsc::UnboundedReceiver<ActorCommand>,
    sig_rx: &mut mpsc::UnboundedReceiver<TransportSignal>,
    state: &mut ActiveSessionState,
    host: &mut H,
    poll_interval: Duration,
    low_latency_ack_timeout: Duration,
    auto_retry_delay: Duration,
) -> SessionExit
where
    W: FnMut(Cow<'static, [u8]>) -> WFut,
    WFut: Future<Output = Result<(), ()>>,
    H: SessionHost,
{
    let mut next_poll_at = Instant::now() + poll_interval;
    let mut missed_polls: u8 = 0;
    let mut pending_ll: Option<PendingLowLatency> = None;
    let mut auto_retry_at: Option<Instant> = None;

    if state.auto_low_latency_enabled
        && !state.auto_low_latency_applied_in_epoch
        && !state.manual_low_latency_override_in_epoch
    {
        state.counter = state.counter.wrapping_add(1);
        let counter = state.counter;
        let frame = encode_low_latency_command(counter, true);
        host.set_low_latency_pending(true);
        if write_frame(Cow::Owned(frame.to_vec())).await.is_err() {
            host.set_low_latency_pending(false);
            host.flush_case_battery_to_disk();
            return SessionExit::LostConnection;
        }
        pending_ll = Some(PendingLowLatency {
            counter,
            target_enabled: true,
            reply: None,
            is_auto: true,
            auto_retries_remaining: 1,
            deadline: Instant::now() + low_latency_ack_timeout,
        });
    }

    let exit = loop {
        let ack_deadline = pending_ll.as_ref().map(|p| p.deadline);

        tokio::select! {
            () = tokio::time::sleep_until(next_poll_at) => {
                next_poll_at = Instant::now() + poll_interval;
                if pending_ll.is_some() {
                    continue;
                }
                if write_frame(Cow::Borrowed(&BATTERY_REQUEST)).await.is_err() {
                    break SessionExit::LostConnection;
                }
                missed_polls = missed_polls.saturating_add(1);
                if missed_polls > MAX_MISSED_POLLS {
                    break SessionExit::LostConnection;
                }
            }
            () = async {
                if let Some(deadline) = auto_retry_at {
                    tokio::time::sleep_until(deadline).await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {
                auto_retry_at = None;
                if pending_ll.is_none()
                    && !state.auto_low_latency_applied_in_epoch
                    && !state.manual_low_latency_override_in_epoch
                {
                    state.counter = state.counter.wrapping_add(1);
                    let counter = state.counter;
                    let frame = encode_low_latency_command(counter, true);
                    host.set_low_latency_pending(true);
                    if write_frame(Cow::Owned(frame.to_vec())).await.is_err() {
                        host.set_low_latency_pending(false);
                        break SessionExit::LostConnection;
                    }
                    pending_ll = Some(PendingLowLatency {
                        counter,
                        target_enabled: true,
                        reply: None,
                        is_auto: true,
                        auto_retries_remaining: 0,
                        deadline: Instant::now() + low_latency_ack_timeout,
                    });
                }
            }
            () = async {
                if let Some(deadline) = ack_deadline {
                    tokio::time::sleep_until(deadline).await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {
                if let Some(pending) = pending_ll.take() {
                    host.set_low_latency_pending(false);
                    if pending.is_auto {
                        if pending.auto_retries_remaining > 0
                            && !state.manual_low_latency_override_in_epoch
                        {
                            auto_retry_at = Some(Instant::now() + auto_retry_delay);
                        }
                    } else if let Some(reply) = pending.reply {
                        let _ = reply.send(Err("Unable to update mode".into()));
                    }
                }
            }
            ev = rx_bytes.recv() => {
                match ev {
                    Some(StreamEvent::Bytes(chunk)) => {
                        for frame in decoder.push(&chunk) {
                            if let Some(reading) = parse_battery_telemetry(&frame) {
                                missed_polls = 0;
                                host.on_telemetry(reading);
                                continue;
                            }
                            if let Some(pending) = pending_ll.as_ref()
                                && let Some(ack) =
                                    parse_low_latency_ack(&frame, pending.counter)
                            {
                                let completed =
                                    pending_ll.take().expect("pending exists");
                                match ack {
                                    LowLatencyAck::Accepted => {
                                        if completed.is_auto {
                                            state.auto_low_latency_applied_in_epoch = true;
                                        }
                                        let snap = host.set_low_latency_confirmed(
                                            completed.target_enabled,
                                        );
                                        if let Some(reply) = completed.reply {
                                            let _ = reply.send(Ok(snap));
                                        }
                                    }
                                    LowLatencyAck::Rejected => {
                                        host.set_low_latency_pending(false);
                                        if completed.is_auto {
                                            if completed.auto_retries_remaining > 0
                                                && !state.manual_low_latency_override_in_epoch
                                            {
                                                auto_retry_at =
                                                    Some(Instant::now() + auto_retry_delay);
                                            }
                                        } else if let Some(reply) = completed.reply {
                                            let _ = reply
                                                .send(Err("Unable to update mode".into()));
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Some(StreamEvent::Disconnected) | None => {
                        break SessionExit::LostConnection;
                    }
                }
            }
            cmd = cmd_rx.recv() => {
                match cmd {
                    Some(ActorCommand::SetLowLatency { enabled, reply }) => {
                        // A manual toggle always wins over an in-flight/scheduled auto toggle.
                        state.manual_low_latency_override_in_epoch = true;
                        state.auto_low_latency_applied_in_epoch = true;
                        auto_retry_at = None;

                        if let Some(existing) = pending_ll.as_ref() {
                            if !existing.is_auto {
                                let _ = reply.send(Err("Updating mode".into()));
                                continue;
                            }
                            pending_ll = None;
                        }

                        state.counter = state.counter.wrapping_add(1);
                        let counter = state.counter;
                        let frame = encode_low_latency_command(counter, enabled);
                        host.set_low_latency_pending(true);
                        if write_frame(Cow::Owned(frame.to_vec())).await.is_err() {
                            host.set_low_latency_pending(false);
                            let _ = reply.send(Err("Connection lost".into()));
                            break SessionExit::LostConnection;
                        }
                        pending_ll = Some(PendingLowLatency {
                            counter,
                            target_enabled: enabled,
                            reply: Some(reply),
                            is_auto: false,
                            auto_retries_remaining: 0,
                            deadline: Instant::now() + low_latency_ack_timeout,
                        });
                    }
                    Some(ActorCommand::RetryConnection) => {}
                    Some(ActorCommand::Shutdown) | None => {
                        state.shutdown_requested = true;
                        break SessionExit::Shutdown;
                    }
                }
            }
            sig = sig_rx.recv() => {
                match sig {
                    Some(TransportSignal::SystemSuspend) => {
                        break SessionExit::SystemSuspend;
                    }
                    Some(TransportSignal::SystemThemeChanged { is_dark }) => {
                        host.set_system_dark(is_dark);
                    }
                    Some(TransportSignal::WakeReconnect | TransportSignal::SystemResume) | None => {}
                }
            }
        }
    };

    host.flush_case_battery_to_disk();
    if let Some(pending) = pending_ll.take() {
        host.set_low_latency_pending(false);
        if let Some(reply) = pending.reply {
            let _ = reply.send(Err("Connection lost".into()));
        }
    }
    exit
}

fn now_unix_secs() -> Option<u64> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::EarbudBattery;
    use crate::transport::BluetoothAddress;

    const SPEC_TELEMETRY_HEX: [u8; 62] = [
        0xFE, 0xDC, 0xBA, 0x04, 0x02, 0x00, 0x36, 0x00, 0x0B, 0x12, 0x00, 0x52, 0x65, 0x64, 0x6D,
        0x69, 0x20, 0x42, 0x75, 0x64, 0x73, 0x20, 0x36, 0x20, 0x50, 0x6C, 0x61, 0x79, 0x05, 0x01,
        0x20, 0x22, 0x20, 0x22, 0x02, 0x02, 0x0A, 0x05, 0x03, 0x27, 0x17, 0x50, 0x9B, 0x02, 0x04,
        0x01, 0x02, 0x05, 0x00, 0x03, 0x06, 0x02, 0x02, 0x04, 0x07, 0x5A, 0x50, 0xFF, 0x02, 0x0D,
        0x02, 0xEF,
    ];

    struct TestSessionHost {
        snapshot: Mutex<DeviceSnapshot>,
        system_dark: AtomicBool,
        telemetry_count: usize,
        flush_count: usize,
        pending_history: Mutex<Vec<bool>>,
    }

    impl TestSessionHost {
        fn connected() -> Self {
            let mut snapshot = DeviceSnapshot::initial(None);
            snapshot.status = ConnectionStatus::Connected;
            snapshot.reason = None;
            snapshot.left = Some(EarbudBattery {
                percentage: 95,
                is_charging: false,
            });
            snapshot.right = Some(EarbudBattery {
                percentage: 85,
                is_charging: false,
            });
            Self {
                snapshot: Mutex::new(snapshot),
                system_dark: AtomicBool::new(false),
                telemetry_count: 0,
                flush_count: 0,
                pending_history: Mutex::new(Vec::new()),
            }
        }

        fn snapshot(&self) -> DeviceSnapshot {
            self.snapshot.lock().expect("lock").clone()
        }
    }

    impl SessionHost for TestSessionHost {
        fn on_telemetry(&mut self, reading: TelemetryReading) {
            self.telemetry_count += 1;
            let mut snap = self.snapshot.lock().expect("lock");
            snap.left = reading.left;
            snap.right = reading.right;
        }

        fn set_low_latency_pending(&self, pending: bool) {
            self.pending_history.lock().expect("lock").push(pending);
            self.snapshot.lock().expect("lock").low_latency.pending = pending;
        }

        fn set_low_latency_confirmed(&self, enabled: bool) -> DeviceSnapshot {
            let mut snap = self.snapshot.lock().expect("lock");
            snap.low_latency = LowLatencyState {
                enabled: Some(enabled),
                pending: false,
            };
            snap.clone()
        }

        fn flush_case_battery_to_disk(&mut self) {
            self.flush_count += 1;
        }

        fn set_system_dark(&self, is_dark: bool) {
            self.system_dark.store(is_dark, Ordering::Release);
        }
    }

    struct DummyStream;

    impl RfcommStream for DummyStream {
        async fn write_all(&self, _data: &[u8]) -> Result<(), ()> {
            Ok(())
        }

        async fn close(&self) {}
    }

    struct IdleMockTransport {
        sig_rx: Mutex<Option<mpsc::UnboundedReceiver<TransportSignal>>>,
        shutdown_called: AtomicBool,
    }

    impl IdleMockTransport {
        fn new() -> (Arc<Self>, mpsc::UnboundedSender<TransportSignal>) {
            let (tx, rx) = mpsc::unbounded_channel();
            (
                Arc::new(Self {
                    sig_rx: Mutex::new(Some(rx)),
                    shutdown_called: AtomicBool::new(false),
                }),
                tx,
            )
        }
    }

    impl BluetoothTransport for IdleMockTransport {
        type Stream = DummyStream;

        fn subscribe_signals(&self) -> mpsc::UnboundedReceiver<TransportSignal> {
            self.sig_rx
                .lock()
                .expect("lock")
                .take()
                .unwrap_or_else(|| mpsc::unbounded_channel().1)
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

        fn shutdown_sync(&self) {
            self.shutdown_called.store(true, Ordering::Release);
        }
    }

    #[tokio::test]
    async fn handshake_accepts_relaxed_c7_f4_counter() {
        let (bytes_tx, mut bytes_rx) = mpsc::unbounded_channel();
        let (_cmd_tx, mut cmd_rx) = mpsc::unbounded_channel();
        let (_sig_tx, mut sig_rx) = mpsc::unbounded_channel();
        let mut decoder = FrameDecoder::new();
        let mut shutdown = false;

        let sent = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let sent_clone = sent.clone();
        let reply_tx = bytes_tx.clone();

        let outcome = run_handshake_exchange(
            move |frame| {
                sent_clone.lock().expect("lock").push(frame.to_vec());
                if frame == HANDSHAKE_REQUEST.as_slice() {
                    let _ = reply_tx.send(StreamEvent::Bytes(vec![
                        0xFE, 0xDC, 0xBA, 0xC7, 0xF4, 0x00, 0x05, 0x1F, 0x03, 0x00, 0x07, 0x01,
                        0xEF,
                    ]));
                }
                async { Ok(()) }
            },
            |_| {},
            &mut bytes_rx,
            &mut decoder,
            &mut cmd_rx,
            &mut sig_rx,
            &mut shutdown,
            Duration::from_millis(50),
            Duration::from_millis(250),
        )
        .await;

        assert_eq!(
            outcome,
            HandshakeOutcome::Ready {
                initial_telemetry: None,
            }
        );
        let frames = sent.lock().expect("lock");
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0], HANDSHAKE_REQUEST);
    }

    #[tokio::test]
    async fn handshake_falls_back_to_battery_request_when_c7_f4_is_omitted() {
        let (bytes_tx, mut bytes_rx) = mpsc::unbounded_channel();
        let (_cmd_tx, mut cmd_rx) = mpsc::unbounded_channel();
        let (_sig_tx, mut sig_rx) = mpsc::unbounded_channel();
        let mut decoder = FrameDecoder::new();
        let mut shutdown = false;

        let sent = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let sent_clone = sent.clone();
        let reply_tx = bytes_tx.clone();

        let outcome = run_handshake_exchange(
            move |frame| {
                sent_clone.lock().expect("lock").push(frame.to_vec());
                if frame == BATTERY_REQUEST.as_slice() {
                    let _ = reply_tx.send(StreamEvent::Bytes(SPEC_TELEMETRY_HEX.to_vec()));
                }
                async { Ok(()) }
            },
            |_| {},
            &mut bytes_rx,
            &mut decoder,
            &mut cmd_rx,
            &mut sig_rx,
            &mut shutdown,
            Duration::from_millis(20),
            Duration::from_millis(250),
        )
        .await;

        assert_eq!(
            outcome,
            HandshakeOutcome::Ready {
                initial_telemetry: Some(TelemetryReading {
                    left: Some(EarbudBattery {
                        percentage: 90,
                        is_charging: false,
                    }),
                    right: Some(EarbudBattery {
                        percentage: 80,
                        is_charging: false,
                    }),
                    case_slot: BatterySlot::Disconnected,
                }),
            }
        );

        let frames = sent.lock().expect("lock");
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0], HANDSHAKE_REQUEST);
        assert_eq!(frames[1], BATTERY_REQUEST);
    }

    #[tokio::test]
    async fn handshake_times_out_when_device_stays_silent() {
        let (_bytes_tx, mut bytes_rx) = mpsc::unbounded_channel();
        let (_cmd_tx, mut cmd_rx) = mpsc::unbounded_channel();
        let (_sig_tx, mut sig_rx) = mpsc::unbounded_channel();
        let mut decoder = FrameDecoder::new();
        let mut shutdown = false;

        let outcome = run_handshake_exchange(
            |_frame| async { Ok(()) },
            |_| {},
            &mut bytes_rx,
            &mut decoder,
            &mut cmd_rx,
            &mut sig_rx,
            &mut shutdown,
            Duration::from_millis(15),
            Duration::from_millis(60),
        )
        .await;

        assert_eq!(outcome, HandshakeOutcome::RetryNextTarget);
    }

    #[tokio::test]
    async fn auto_low_latency_triggers_once_on_fresh_connect_and_respects_manual_off() {
        let (bytes_tx, mut bytes_rx) = mpsc::unbounded_channel();
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel();
        let (_sig_tx, mut sig_rx) = mpsc::unbounded_channel();
        let mut decoder = FrameDecoder::new();
        let mut host = TestSessionHost::connected();
        let mut state = ActiveSessionState {
            shutdown_requested: false,
            counter: 0x90,
            auto_low_latency_enabled: true,
            auto_low_latency_applied_in_epoch: false,
            manual_low_latency_override_in_epoch: false,
        };

        let sent = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let sent_writer = sent.clone();
        let ack_tx = bytes_tx.clone();
        let cmd_driver = cmd_tx.clone();

        let driver = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            let (reply_tx, reply_rx) = oneshot::channel();
            let _ = cmd_driver.send(ActorCommand::SetLowLatency {
                enabled: false,
                reply: reply_tx,
            });
            let result = reply_rx.await.expect("oneshot").expect("manual off ok");
            assert_eq!(result.low_latency.enabled, Some(false));
            let _ = cmd_driver.send(ActorCommand::Shutdown);
        });

        let exit = run_active_session_loop(
            move |frame: Cow<'static, [u8]>| {
                sent_writer.lock().expect("lock").push(frame.to_vec());
                if frame.len() == 13 && frame[3] == 0xC4 && frame[4] == 0xF2 {
                    let counter = frame[7];
                    let _ = ack_tx.send(StreamEvent::Bytes(vec![
                        0xFE, 0xDC, 0xBA, 0x04, 0xF2, 0x00, 0x02, 0x00, counter, 0xEF,
                    ]));
                }
                async { Ok(()) }
            },
            &mut bytes_rx,
            &mut decoder,
            &mut cmd_rx,
            &mut sig_rx,
            &mut state,
            &mut host,
            Duration::from_secs(5),
            Duration::from_millis(200),
            Duration::from_millis(30),
        )
        .await;

        driver.await.expect("driver");
        assert_eq!(exit, SessionExit::Shutdown);
        assert!(state.auto_low_latency_applied_in_epoch);
        assert!(state.manual_low_latency_override_in_epoch);
        assert_eq!(host.snapshot().low_latency.enabled, Some(false));

        let frames = sent.lock().expect("lock");
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0], encode_low_latency_command(0x91, true));
        assert_eq!(frames[1], encode_low_latency_command(0x92, false));
    }

    #[tokio::test]
    async fn auto_low_latency_retries_once_after_ack_timeout() {
        let (bytes_tx, mut bytes_rx) = mpsc::unbounded_channel();
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel();
        let (_sig_tx, mut sig_rx) = mpsc::unbounded_channel();
        let mut decoder = FrameDecoder::new();
        let mut host = TestSessionHost::connected();
        let mut state = ActiveSessionState {
            shutdown_requested: false,
            counter: 0x90,
            auto_low_latency_enabled: true,
            auto_low_latency_applied_in_epoch: false,
            manual_low_latency_override_in_epoch: false,
        };

        let sent = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let sent_writer = sent.clone();
        let ack_tx = bytes_tx.clone();
        let cmd_shutdown = cmd_tx.clone();

        let exit = run_active_session_loop(
            move |frame: Cow<'static, [u8]>| {
                let mut guard = sent_writer.lock().expect("lock");
                guard.push(frame.to_vec());
                let count = guard.len();
                drop(guard);
                // Drop first ACK, accept second retry ACK
                if count == 2 && frame.len() == 13 && frame[3] == 0xC4 && frame[4] == 0xF2 {
                    let counter = frame[7];
                    let _ = ack_tx.send(StreamEvent::Bytes(vec![
                        0xFE, 0xDC, 0xBA, 0x04, 0xF2, 0x00, 0x02, 0x00, counter, 0xEF,
                    ]));
                    let shutdown_clone = cmd_shutdown.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(15)).await;
                        let _ = shutdown_clone.send(ActorCommand::Shutdown);
                    });
                }
                async { Ok(()) }
            },
            &mut bytes_rx,
            &mut decoder,
            &mut cmd_rx,
            &mut sig_rx,
            &mut state,
            &mut host,
            Duration::from_secs(5),
            Duration::from_millis(35),
            Duration::from_millis(20),
        )
        .await;

        assert_eq!(exit, SessionExit::Shutdown);
        assert!(state.auto_low_latency_applied_in_epoch);
        assert_eq!(host.snapshot().low_latency.enabled, Some(true));
        let frames = sent.lock().expect("lock");
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0], encode_low_latency_command(0x91, true));
        assert_eq!(frames[1], encode_low_latency_command(0x92, true));
    }

    #[tokio::test]
    async fn system_suspend_exits_active_session_cleanly() {
        let (_bytes_tx, mut bytes_rx) = mpsc::unbounded_channel();
        let (_cmd_tx, mut cmd_rx) = mpsc::unbounded_channel();
        let (sig_tx, mut sig_rx) = mpsc::unbounded_channel();
        let mut decoder = FrameDecoder::new();
        let mut host = TestSessionHost::connected();
        let mut state = ActiveSessionState {
            shutdown_requested: false,
            counter: 0x90,
            auto_low_latency_enabled: false,
            auto_low_latency_applied_in_epoch: false,
            manual_low_latency_override_in_epoch: false,
        };

        let _ = sig_tx.send(TransportSignal::SystemSuspend);

        let exit = run_active_session_loop(
            |_frame| async { Ok(()) },
            &mut bytes_rx,
            &mut decoder,
            &mut cmd_rx,
            &mut sig_rx,
            &mut state,
            &mut host,
            Duration::from_secs(5),
            Duration::from_millis(100),
            Duration::from_millis(20),
        )
        .await;

        assert_eq!(exit, SessionExit::SystemSuspend);
        assert!(host.flush_count >= 1);
    }

    #[tokio::test]
    async fn system_theme_changed_updates_watch_state_immediately() {
        let dir =
            std::env::temp_dir().join(format!("debuds_manager_theme_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        let (transport, sig_tx) = IdleMockTransport::new();
        let (controller, actor_fut) = CoreController::start(transport.clone(), dir.clone(), false);
        let mut watch_rx = controller.subscribe_state();

        let handle = tokio::spawn(actor_fut);

        assert!(!controller.current_state().system_dark);
        assert!(!controller.current_state().resolved_dark());

        sig_tx
            .send(TransportSignal::SystemThemeChanged { is_dark: true })
            .expect("send theme signal");

        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                watch_rx.changed().await.expect("watch open");
                if watch_rx.borrow().system_dark {
                    break;
                }
            }
        })
        .await
        .expect("system_dark update received");

        assert!(controller.current_state().system_dark);
        assert!(controller.current_state().resolved_dark());

        controller
            .set_theme(ThemeMode::Light)
            .expect("set theme light");
        assert!(!controller.current_state().resolved_dark());

        controller.shutdown_sync();
        handle.await.expect("actor exited cleanly");
        assert!(transport.shutdown_called.load(Ordering::Acquire));

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn unique_manager_test_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "debuds_manager_{label}_{}_{nanos}",
            std::process::id()
        ))
    }

    #[tokio::test]
    async fn failed_pref_save_does_not_poison_cached_preferences() {
        let dir = unique_manager_test_dir("pref_poison");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create dir");

        let (transport, _sig_tx) = IdleMockTransport::new();
        let (controller, actor_fut) = CoreController::start(transport, dir.clone(), false);
        let handle = tokio::spawn(actor_fut);

        // Block preferences.json by creating a directory at the target path.
        let blocker = dir.join("preferences.json");
        std::fs::create_dir_all(&blocker).expect("create blocker dir");

        assert!(controller.set_auto_low_latency(true).is_err());
        assert!(!controller.current_state().auto_low_latency);
        assert!(controller.set_theme(ThemeMode::Dark).is_err());
        assert_eq!(controller.current_state().theme, ThemeMode::System);

        // Unblock and perform an unrelated save: failed auto_low_latency must NOT be persisted.
        std::fs::remove_dir_all(&blocker).expect("remove blocker");
        controller
            .set_theme(ThemeMode::Light)
            .expect("set theme light");

        let store = AppPreferencesStore::new(dir.clone());
        let saved = store.load();
        assert!(!saved.auto_low_latency);
        assert_eq!(saved.theme, ThemeMode::Light);

        // Now block again, fail set_theme(Dark), unblock, and save auto_low_latency(true).
        std::fs::remove_file(&blocker).expect("remove prefs file");
        std::fs::create_dir_all(&blocker).expect("recreate blocker dir");
        assert!(controller.set_theme(ThemeMode::Dark).is_err());
        std::fs::remove_dir_all(&blocker).expect("remove blocker");

        controller
            .set_auto_low_latency(true)
            .expect("set auto low latency true");
        let saved_after = store.load();
        assert!(saved_after.auto_low_latency);
        assert_eq!(saved_after.theme, ThemeMode::Light);

        controller.shutdown_sync();
        handle.await.expect("actor exited cleanly");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn live_case_battery_updates_timestamp_inside_throttle_window() {
        let dir = unique_manager_test_dir("case_live_ts");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create dir");

        let (transport, _sig_tx) = IdleMockTransport::new();
        let (state_tx, _state_rx) = watch::channel(AppStateSnapshot {
            device: DeviceSnapshot::initial(None),
            auto_low_latency: false,
            launch_at_login: false,
            theme: ThemeMode::System,
            system_dark: false,
        });

        let now = now_unix_secs().expect("unix time");
        let prev_ts = now.saturating_sub(5);
        let mut actor = ManagerActor {
            store: CaseBatteryStore::new(dir.clone()),
            state_tx,
            transport,
            auto_low_latency: Arc::new(AtomicBool::new(false)),
            cancel_connect: Arc::new(AtomicBool::new(false)),
            last_case_percentage: Some(80),
            last_case_updated_at: Some(prev_ts),
            last_persisted_at: Some(prev_ts),
            case_dirty_for_disk: false,
            counter: 0x90,
            auto_low_latency_applied_in_epoch: false,
            manual_low_latency_override_in_epoch: false,
            shutdown_requested: false,
        };

        let result = actor.resolve_case_battery(BatterySlot::Connected(EarbudBattery {
            percentage: 80,
            is_charging: true,
        }));

        assert!(result.is_live);
        assert_eq!(result.percentage, Some(80));
        assert!(result.is_charging);
        assert!(result.last_updated_at.is_some());
        assert!(result.last_updated_at.unwrap() >= now);
        assert_eq!(result.last_updated_at, actor.last_case_updated_at);
        assert_eq!(actor.last_persisted_at, Some(prev_ts));
        assert!(actor.case_dirty_for_disk);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_case_battery_save_remains_dirty_and_retries_on_later_flush() {
        let dir = unique_manager_test_dir("case_retry");
        let _ = std::fs::remove_dir_all(&dir);
        let blocker = dir.join("case_battery.json");
        std::fs::create_dir_all(&blocker).expect("create blocker dir");

        let (transport, _sig_tx) = IdleMockTransport::new();
        let (state_tx, _state_rx) = watch::channel(AppStateSnapshot {
            device: DeviceSnapshot::initial(None),
            auto_low_latency: false,
            launch_at_login: false,
            theme: ThemeMode::System,
            system_dark: false,
        });

        let store = CaseBatteryStore::new(dir.clone());
        let mut actor = ManagerActor {
            store: store.clone(),
            state_tx,
            transport,
            auto_low_latency: Arc::new(AtomicBool::new(false)),
            cancel_connect: Arc::new(AtomicBool::new(false)),
            last_case_percentage: None,
            last_case_updated_at: None,
            last_persisted_at: None,
            case_dirty_for_disk: false,
            counter: 0x90,
            auto_low_latency_applied_in_epoch: false,
            manual_low_latency_override_in_epoch: false,
            shutdown_requested: false,
        };

        let live = actor.resolve_case_battery(BatterySlot::Connected(EarbudBattery {
            percentage: 77,
            is_charging: false,
        }));
        assert_eq!(live.percentage, Some(77));
        assert!(actor.case_dirty_for_disk);
        assert_eq!(actor.last_persisted_at, None);

        // Flush while still blocked keeps case_dirty_for_disk == true
        actor.flush_case_battery_to_disk();
        assert!(actor.case_dirty_for_disk);
        assert_eq!(actor.last_persisted_at, None);

        // Unblock and flush again: succeeds and clears dirty flag
        std::fs::remove_dir_all(&blocker).expect("remove blocker");
        actor.flush_case_battery_to_disk();
        assert!(!actor.case_dirty_for_disk);
        assert_eq!(actor.last_persisted_at, actor.last_case_updated_at);

        let loaded = store.load().expect("persisted case battery");
        assert_eq!(loaded.percentage, 77);
        assert_eq!(loaded.updated_at, actor.last_case_updated_at);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
