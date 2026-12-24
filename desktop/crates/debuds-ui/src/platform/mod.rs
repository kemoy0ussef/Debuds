use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use debuds_core::ipc::ServerMessage;
use debuds_core::model::{AppStateSnapshot, ConnectionStatus};
use tiny_skia::Pixmap;

use crate::ipc_client::IpcClient;
use crate::layout::{ControlId, Layout, UiModel, WindowMode};
use crate::paint::render_ui;
use crate::text::FontCache;

#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
mod linux;

pub const RELATIVE_TIME_INTERVAL_MS: u32 = 15_000;
pub const PULSE_INTERVAL_MS: u32 = 600;
pub const ERROR_HINT_DURATION_MS: u32 = 3_000;
#[cfg(target_os = "linux")]
pub const ANIM_INTERVAL_MS: u32 = 8;

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub struct UiController {
    pub model: UiModel,
    pub layout: Layout,
    pub client: IpcClient,
    pub rx: mpsc::Receiver<ServerMessage>,
    pub fonts: FontCache,
    pub should_exit: bool,
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub should_minimize: bool,
    pub should_focus_main: bool,
    pub dirty: bool,
    pub size_changed: bool,
    pub error_hint_deadline: Option<Instant>,
}

impl UiController {
    pub fn new(
        mode: WindowMode,
        client: IpcClient,
        rx: mpsc::Receiver<ServerMessage>,
        initial_state: AppStateSnapshot,
        pending_messages: Vec<ServerMessage>,
    ) -> Self {
        let model = UiModel::new(mode, initial_state, now_unix_secs());
        let layout = Layout::compute(&model);
        let mut ctrl = Self {
            model,
            layout,
            client,
            rx,
            fonts: FontCache::load_system(),
            should_exit: false,
            should_minimize: false,
            should_focus_main: false,
            dirty: true,
            size_changed: false,
            error_hint_deadline: None,
        };
        for msg in pending_messages {
            ctrl.handle_message(msg);
        }
        ctrl.model.snap_animations();
        ctrl
    }

    pub fn drain_ipc(&mut self) {
        loop {
            match self.rx.try_recv() {
                Ok(msg) => self.handle_message(msg),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.should_exit = true;
                    break;
                }
            }
        }
    }

    pub fn handle_message(&mut self, msg: ServerMessage) {
        match msg {
            ServerMessage::State(new_state) => {
                let prev_height = self.layout.height;

                self.model.now_unix_secs = now_unix_secs();
                self.model.state = new_state;
                self.model.sync_animation_targets(Instant::now());
                if self.model.state.device.status != ConnectionStatus::Connecting {
                    self.model.pulse_dim = false;
                }
                if self.model.state.device.status != ConnectionStatus::Connected {
                    self.model.pending_ll_req_id = None;
                    self.model.error_hint = None;
                    self.error_hint_deadline = None;
                }

                // Popup dismisses automatically if earbuds disconnect
                if matches!(self.model.mode, WindowMode::Popup { .. })
                    && self.model.state.device.status != ConnectionStatus::Connected
                {
                    self.should_exit = true;
                }

                self.recompute_layout(prev_height);
                self.dirty = true;
            }
            ServerMessage::CommandResult { id, ok, error } => {
                if self.model.pending_ll_req_id == Some(id) {
                    self.model.pending_ll_req_id = None;
                    let prev_height = self.layout.height;
                    if !ok {
                        let text = error.unwrap_or_else(|| "Command failed".to_string());
                        self.model.error_hint = Some(text);
                        self.error_hint_deadline = Some(
                            Instant::now() + Duration::from_millis(ERROR_HINT_DURATION_MS as u64),
                        );
                    } else {
                        self.model.error_hint = None;
                        self.error_hint_deadline = None;
                    }
                    self.recompute_layout(prev_height);
                    self.dirty = true;
                } else if let Some((pending_id, prev_value)) = self.model.pending_autostart_req
                    && pending_id == id
                {
                    self.model.pending_autostart_req = None;
                    if !ok {
                        let prev_height = self.layout.height;
                        self.model.state.launch_at_login = prev_value;
                        self.model.sync_animation_targets(Instant::now());
                        let text = error.unwrap_or_else(|| "Unable to update startup".to_string());
                        self.model.error_hint = Some(text);
                        self.error_hint_deadline = Some(
                            Instant::now() + Duration::from_millis(ERROR_HINT_DURATION_MS as u64),
                        );
                        self.recompute_layout(prev_height);
                        self.dirty = true;
                    }
                }
            }
            ServerMessage::FocusMainWindow => {
                if matches!(self.model.mode, WindowMode::Main) {
                    self.should_focus_main = true;
                }
            }
            ServerMessage::DismissPopup => {
                if matches!(
                    self.model.mode,
                    WindowMode::Popup { .. } | WindowMode::Menu { .. }
                ) {
                    self.should_exit = true;
                }
            }
            ServerMessage::Shutdown => {
                self.should_exit = true;
            }
        }
    }

    fn recompute_layout(&mut self, prev_height: f32) {
        self.layout = Layout::compute(&self.model);
        if (self.layout.height - prev_height).abs() > 0.5 {
            self.size_changed = true;
        }
    }

    pub fn on_mouse_move(&mut self, logical_x: f32, logical_y: f32) -> bool {
        let hit = self.layout.hit_test(&self.model, logical_x, logical_y);
        if hit != self.model.hovered {
            self.model.hovered = hit;
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn on_mouse_leave(&mut self) {
        if self.model.hovered.is_some() || self.model.pressed.is_some() {
            self.model.hovered = None;
            self.model.pressed = None;
            self.dirty = true;
        }
    }

    pub fn on_mouse_down(&mut self, logical_x: f32, logical_y: f32) {
        let hit = self.layout.hit_test(&self.model, logical_x, logical_y);
        if hit != self.model.pressed {
            self.model.pressed = hit;
            self.dirty = true;
        }
    }

    pub fn on_mouse_up(&mut self, logical_x: f32, logical_y: f32) {
        let pressed = self.model.pressed.take();
        if let Some(ctrl) = pressed {
            let hit = self.layout.hit_test(&self.model, logical_x, logical_y);
            if Some(ctrl) == hit {
                self.activate_control(ctrl);
            }
            self.dirty = true;
        }
    }

    fn activate_control(&mut self, ctrl: ControlId) {
        match ctrl {
            ControlId::WindowMinimize => {
                self.should_minimize = true;
            }
            ControlId::WindowClose => {
                self.should_exit = true;
            }
            ControlId::OpenFullApp | ControlId::MenuOpenApp => {
                if !self.model.open_main_sent {
                    self.model.open_main_sent = true;
                    let _ = self.client.open_main_window();
                }
            }
            ControlId::MenuQuit => {
                if !self.model.quit_sent {
                    self.model.quit_sent = true;
                    let _ = self.client.quit_daemon();
                }
            }
            ControlId::LowLatencySwitch => {
                if self.model.can_toggle_low_latency() {
                    let target = !self.model.state.device.low_latency.enabled.unwrap_or(false);
                    let prev_height = self.layout.height;
                    self.model.error_hint = None;
                    self.error_hint_deadline = None;
                    self.model.state.device.low_latency.pending = true;
                    let id = self.client.set_low_latency(target);
                    self.model.pending_ll_req_id = Some(id);
                    self.recompute_layout(prev_height);
                }
            }
            ControlId::AutoLowLatencySwitch => {
                let target = !self.model.state.auto_low_latency;
                self.model.state.auto_low_latency = target;
                self.model.sync_animation_targets(Instant::now());
                let _ = self.client.set_auto_low_latency(target);
            }
            ControlId::LaunchAtLoginSwitch => {
                let prev = self.model.state.launch_at_login;
                let target = !prev;
                self.model.state.launch_at_login = target;
                self.model.sync_animation_targets(Instant::now());
                let id = self.client.set_launch_at_login(target);
                self.model.pending_autostart_req = Some((id, prev));
            }
            ControlId::ThemeOption(mode) => {
                if self.model.state.theme != mode {
                    self.model.state.theme = mode;
                    self.model.sync_animation_targets(Instant::now());
                    let _ = self.client.set_theme(mode);
                }
            }
            ControlId::FooterRetry => {
                if self.model.can_retry() {
                    let _ = self.client.retry_connection();
                }
            }
        }
    }

    pub fn has_active_animations(&self) -> bool {
        self.model.has_active_animations()
    }

    pub fn step_animations(&mut self, now: Instant) {
        if self.model.step_animations(now) {
            self.dirty = true;
        }
    }

    pub fn on_relative_time_tick(&mut self) {
        self.model.now_unix_secs = now_unix_secs();
        self.dirty = true;
    }

    pub fn on_pulse_tick(&mut self) {
        if self.model.needs_pulse_timer() {
            self.model.pulse_dim = !self.model.pulse_dim;
            self.dirty = true;
        }
    }

    pub fn on_error_hint_expired(&mut self) {
        if self.model.error_hint.is_some() {
            let prev_height = self.layout.height;
            self.model.error_hint = None;
            self.error_hint_deadline = None;
            self.recompute_layout(prev_height);
            self.dirty = true;
        }
    }

    #[cfg(target_os = "windows")]
    pub fn quit_daemon(&mut self) {
        let _ = self.client.quit_daemon();
        self.should_exit = true;
    }

    pub fn render_into_pixmap(&mut self, pixmap: &mut Pixmap, scale: f32) {
        pixmap.fill(tiny_skia::Color::TRANSPARENT);
        let mut pm_mut = pixmap.as_mut();
        render_ui(
            &self.model,
            &self.layout,
            scale,
            &mut self.fonts,
            &mut pm_mut,
        );
    }
}

pub fn run(
    mode: WindowMode,
    client: IpcClient,
    rx: mpsc::Receiver<ServerMessage>,
    initial_state: AppStateSnapshot,
    pending_messages: Vec<ServerMessage>,
) {
    let ctrl = UiController::new(mode, client, rx, initial_state, pending_messages);
    #[cfg(target_os = "windows")]
    windows::run(ctrl);

    #[cfg(target_os = "linux")]
    linux::run(ctrl);
}

#[cfg(test)]
mod tests {
    use super::*;
    use debuds_core::model::{DeviceSnapshot, ThemeMode};

    fn make_connected_snapshot(ll_pending: bool) -> AppStateSnapshot {
        let mut device = DeviceSnapshot::initial(None);
        device.status = ConnectionStatus::Connected;
        device.low_latency.enabled = Some(false);
        device.low_latency.pending = ll_pending;
        AppStateSnapshot {
            device,
            auto_low_latency: false,
            launch_at_login: false,
            theme: ThemeMode::System,
            system_dark: false,
        }
    }

    #[test]
    fn state_pending_false_before_command_result_preserves_error_hint_and_disconnect_clears_it() {
        let (_tx, rx) = mpsc::channel();
        let initial = make_connected_snapshot(false);
        let mut ctrl = UiController::new(
            WindowMode::Main,
            IpcClient::new_test(),
            rx,
            initial,
            Vec::new(),
        );

        // Simulate user clicking the low-latency toggle
        ctrl.activate_control(ControlId::LowLatencySwitch);
        let req_id = ctrl
            .model
            .pending_ll_req_id
            .expect("pending_ll_req_id should be set");
        assert!(ctrl.model.state.device.low_latency.pending);

        // Daemon emits State(pending=false) right before CommandResult(ok=false)
        ctrl.handle_message(ServerMessage::State(make_connected_snapshot(false)));
        assert_eq!(ctrl.model.pending_ll_req_id, Some(req_id));

        // Now CommandResult arrives with an error
        ctrl.handle_message(ServerMessage::CommandResult {
            id: req_id,
            ok: false,
            error: Some("Unable to update mode".to_string()),
        });
        assert_eq!(ctrl.model.pending_ll_req_id, None);
        assert_eq!(
            ctrl.model.error_hint.as_deref(),
            Some("Unable to update mode")
        );
        assert!(ctrl.error_hint_deadline.is_some());

        // Subsequent disconnect clears error_hint and deadline
        let mut disconnected = make_connected_snapshot(false);
        disconnected.device.status = ConnectionStatus::Disconnected;
        ctrl.handle_message(ServerMessage::State(disconnected));
        assert_eq!(ctrl.model.error_hint, None);
        assert!(ctrl.error_hint_deadline.is_none());
        assert_eq!(ctrl.model.pending_ll_req_id, None);
    }
}
