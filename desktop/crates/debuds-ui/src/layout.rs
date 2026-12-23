use debuds_core::model::{AppStateSnapshot, ConnectionStatus, ThemeMode};

pub const MAIN_LOGICAL_WIDTH: f32 = 368.0;
pub const MAIN_LOGICAL_HEIGHT: f32 = 550.0;

pub const POPUP_LOGICAL_WIDTH: f32 = 320.0;
pub const POPUP_LOGICAL_HEIGHT_BASE: f32 = 304.0;
pub const POPUP_LOGICAL_HEIGHT_WITH_ERROR: f32 = 326.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowMode {
    Main,
    Popup {
        anchor: Option<(i32, i32, i32, i32)>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlId {
    LowLatencySwitch,
    AutoLowLatencySwitch,
    LaunchAtLoginSwitch,
    ThemeOption(ThemeMode),
    FooterRetry,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

pub struct UiModel {
    pub mode: WindowMode,
    pub state: AppStateSnapshot,
    pub hovered: Option<ControlId>,
    pub pressed: Option<ControlId>,
    pub error_hint: Option<String>,
    pub pending_ll_req_id: Option<u64>,
    pub pending_autostart_req: Option<(u64, bool)>,
    pub pulse_dim: bool,
    pub now_unix_secs: u64,
}

impl UiModel {
    pub fn new(mode: WindowMode, state: AppStateSnapshot, now_unix_secs: u64) -> Self {
        Self {
            mode,
            state,
            hovered: None,
            pressed: None,
            error_hint: None,
            pending_ll_req_id: None,
            pending_autostart_req: None,
            pulse_dim: false,
            now_unix_secs,
        }
    }

    pub fn is_connected(&self) -> bool {
        self.state.device.status == ConnectionStatus::Connected
    }

    pub fn can_toggle_low_latency(&self) -> bool {
        self.is_connected() && !self.state.device.low_latency.pending
    }

    pub fn can_retry(&self) -> bool {
        matches!(self.mode, WindowMode::Main)
            && self.state.device.status == ConnectionStatus::Disconnected
    }

    pub fn needs_relative_time_timer(&self) -> bool {
        let c = &self.state.device.case_battery;
        !c.is_live && c.percentage.is_some() && c.last_updated_at.is_some()
    }

    pub fn needs_pulse_timer(&self) -> bool {
        self.state.device.status == ConnectionStatus::Connecting
    }
}

#[derive(Debug, Clone)]
pub struct Layout {
    pub width: f32,
    pub height: f32,
    pub is_popup: bool,
    pub header_rect: Rect,
    pub left_tile: Rect,
    pub right_tile: Rect,
    pub case_tile: Rect,
    pub divider_y: f32,
    pub low_latency_row: Rect,
    pub low_latency_switch: Rect,
    pub error_hint_rect: Option<Rect>,
    pub auto_low_latency_row: Option<Rect>,
    pub auto_low_latency_switch: Option<Rect>,
    pub launch_at_login_row: Option<Rect>,
    pub launch_at_login_switch: Option<Rect>,
    pub theme_row: Option<Rect>,
    pub theme_container: Option<Rect>,
    pub theme_segments: Option<[(ThemeMode, Rect); 3]>,
    pub footer_rect: Option<Rect>,
    pub footer_retry_btn: Option<Rect>,
}

impl Layout {
    pub fn compute(model: &UiModel) -> Self {
        match model.mode {
            WindowMode::Main => Self::compute_main(model),
            WindowMode::Popup { .. } => Self::compute_popup(model),
        }
    }

    fn compute_main(model: &UiModel) -> Self {
        let pad_x = 18.0;
        let inner_w = MAIN_LOGICAL_WIDTH - pad_x * 2.0; // 332.0
        let tile_gap = 12.0;
        let half_w = (inner_w - tile_gap) * 0.5; // 160.0

        let header_rect = Rect::new(pad_x, 18.0, inner_w, 34.0);
        let left_tile = Rect::new(pad_x, 64.0, half_w, 84.0);
        let right_tile = Rect::new(pad_x + half_w + tile_gap, 64.0, half_w, 84.0);
        let case_tile = Rect::new(pad_x, 160.0, inner_w, 72.0);
        let divider_y = 246.0;

        let switch_w = 44.0;
        let switch_h = 24.0;

        let low_latency_row = Rect::new(pad_x, 258.0, inner_w, 44.0);
        let low_latency_switch = Rect::new(
            pad_x + inner_w - switch_w,
            low_latency_row.y + (low_latency_row.h - switch_h) * 0.5,
            switch_w,
            switch_h,
        );

        let error_hint_rect = model
            .error_hint
            .as_ref()
            .map(|_| Rect::new(pad_x, 304.0, inner_w, 16.0));

        let auto_y = if model.error_hint.is_some() {
            326.0
        } else {
            314.0
        };
        let auto_low_latency_row = Rect::new(pad_x, auto_y, inner_w, 44.0);
        let auto_low_latency_switch = Rect::new(
            pad_x + inner_w - switch_w,
            auto_low_latency_row.y + (auto_low_latency_row.h - switch_h) * 0.5,
            switch_w,
            switch_h,
        );

        let launch_y = auto_y + 54.0;
        let launch_at_login_row = Rect::new(pad_x, launch_y, inner_w, 44.0);
        let launch_at_login_switch = Rect::new(
            pad_x + inner_w - switch_w,
            launch_at_login_row.y + (launch_at_login_row.h - switch_h) * 0.5,
            switch_w,
            switch_h,
        );

        let theme_y = launch_y + 54.0;
        let theme_row = Rect::new(pad_x, theme_y, inner_w, 46.0);
        let seg_container_w = 192.0;
        let seg_container_h = 30.0;
        let theme_container = Rect::new(
            pad_x + inner_w - seg_container_w,
            theme_row.y + (theme_row.h - seg_container_h) * 0.5,
            seg_container_w,
            seg_container_h,
        );
        let seg_pad = 3.0;
        let seg_w = (seg_container_w - seg_pad * 2.0) / 3.0;
        let seg_h = seg_container_h - seg_pad * 2.0;
        let theme_segments = [
            (
                ThemeMode::System,
                Rect::new(
                    theme_container.x + seg_pad,
                    theme_container.y + seg_pad,
                    seg_w,
                    seg_h,
                ),
            ),
            (
                ThemeMode::Light,
                Rect::new(
                    theme_container.x + seg_pad + seg_w,
                    theme_container.y + seg_pad,
                    seg_w,
                    seg_h,
                ),
            ),
            (
                ThemeMode::Dark,
                Rect::new(
                    theme_container.x + seg_pad + seg_w * 2.0,
                    theme_container.y + seg_pad,
                    seg_w,
                    seg_h,
                ),
            ),
        ];

        let (footer_rect, footer_retry_btn) =
            if model.state.device.status != ConnectionStatus::Connected {
                let footer = Rect::new(pad_x, MAIN_LOGICAL_HEIGHT - 54.0, inner_w, 38.0);
                let btn_w = 72.0;
                let btn_h = 28.0;
                let btn = Rect::new(
                    footer.x + footer.w - btn_w - 6.0,
                    footer.y + (footer.h - btn_h) * 0.5,
                    btn_w,
                    btn_h,
                );
                (Some(footer), Some(btn))
            } else {
                (None, None)
            };

        Self {
            width: MAIN_LOGICAL_WIDTH,
            height: MAIN_LOGICAL_HEIGHT,
            is_popup: false,
            header_rect,
            left_tile,
            right_tile,
            case_tile,
            divider_y,
            low_latency_row,
            low_latency_switch,
            error_hint_rect,
            auto_low_latency_row: Some(auto_low_latency_row),
            auto_low_latency_switch: Some(auto_low_latency_switch),
            launch_at_login_row: Some(launch_at_login_row),
            launch_at_login_switch: Some(launch_at_login_switch),
            theme_row: Some(theme_row),
            theme_container: Some(theme_container),
            theme_segments: Some(theme_segments),
            footer_rect,
            footer_retry_btn,
        }
    }

    fn compute_popup(model: &UiModel) -> Self {
        let pad_x = 16.0;
        let inner_w = POPUP_LOGICAL_WIDTH - pad_x * 2.0; // 288.0
        let tile_gap = 10.0;
        let half_w = (inner_w - tile_gap) * 0.5; // 139.0

        let header_rect = Rect::new(pad_x, 14.0, inner_w, 30.0);
        let left_tile = Rect::new(pad_x, 54.0, half_w, 80.0);
        let right_tile = Rect::new(pad_x + half_w + tile_gap, 54.0, half_w, 80.0);
        let case_tile = Rect::new(pad_x, 144.0, inner_w, 68.0);
        let divider_y = 226.0;

        let switch_w = 44.0;
        let switch_h = 24.0;
        let low_latency_row = Rect::new(pad_x, 238.0, inner_w, 46.0);
        let low_latency_switch = Rect::new(
            pad_x + inner_w - switch_w,
            low_latency_row.y + (low_latency_row.h - switch_h) * 0.5,
            switch_w,
            switch_h,
        );

        let (height, error_hint_rect) = if model.error_hint.is_some() {
            (
                POPUP_LOGICAL_HEIGHT_WITH_ERROR,
                Some(Rect::new(pad_x, 290.0, inner_w, 18.0)),
            )
        } else {
            (POPUP_LOGICAL_HEIGHT_BASE, None)
        };

        Self {
            width: POPUP_LOGICAL_WIDTH,
            height,
            is_popup: true,
            header_rect,
            left_tile,
            right_tile,
            case_tile,
            divider_y,
            low_latency_row,
            low_latency_switch,
            error_hint_rect,
            auto_low_latency_row: None,
            auto_low_latency_switch: None,
            launch_at_login_row: None,
            launch_at_login_switch: None,
            theme_row: None,
            theme_container: None,
            theme_segments: None,
            footer_rect: None,
            footer_retry_btn: None,
        }
    }

    pub fn hit_test(&self, model: &UiModel, x: f32, y: f32) -> Option<ControlId> {
        if model.can_toggle_low_latency() && self.low_latency_switch.contains(x, y) {
            return Some(ControlId::LowLatencySwitch);
        }
        if let Some(auto_sw) = self.auto_low_latency_switch
            && auto_sw.contains(x, y)
        {
            return Some(ControlId::AutoLowLatencySwitch);
        }
        if let Some(launch_sw) = self.launch_at_login_switch
            && launch_sw.contains(x, y)
        {
            return Some(ControlId::LaunchAtLoginSwitch);
        }
        if let Some(segments) = self.theme_segments {
            for (mode, rect) in segments {
                if rect.contains(x, y) {
                    return Some(ControlId::ThemeOption(mode));
                }
            }
        }
        if model.can_retry()
            && let Some(btn) = self.footer_retry_btn
            && btn.contains(x, y)
        {
            return Some(ControlId::FooterRetry);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use debuds_core::model::{CaseBattery, DeviceSnapshot, DisconnectedReason, LowLatencyState};

    fn sample_state(status: ConnectionStatus) -> AppStateSnapshot {
        let mut device = DeviceSnapshot::initial(None);
        device.status = status;
        device.reason = if status == ConnectionStatus::Disconnected {
            Some(DisconnectedReason::Waiting)
        } else {
            None
        };
        AppStateSnapshot {
            device,
            auto_low_latency: false,
            launch_at_login: false,
            theme: ThemeMode::System,
            system_dark: true,
        }
    }

    fn rects_overlap(a: Rect, b: Rect) -> bool {
        a.x < b.x + b.w && a.x + a.w > b.x && a.y < b.y + b.h && a.y + a.h > b.y
    }

    #[test]
    fn main_layout_has_no_overlapping_controls_and_respects_disabled_states() {
        let mut model = UiModel::new(
            WindowMode::Main,
            sample_state(ConnectionStatus::Disconnected),
            1_700_000_000,
        );
        model.error_hint = Some("Unable to update mode".to_string());
        let layout = Layout::compute(&model);

        let mut hit_rects = vec![layout.low_latency_switch];
        hit_rects.push(layout.auto_low_latency_switch.expect("auto switch"));
        let launch_sw = layout
            .launch_at_login_switch
            .expect("launch at login switch");
        hit_rects.push(launch_sw);
        for (_, r) in layout.theme_segments.expect("theme segments") {
            hit_rects.push(r);
        }
        hit_rects.push(layout.footer_retry_btn.expect("retry btn"));

        for i in 0..hit_rects.len() {
            for j in (i + 1)..hit_rects.len() {
                assert!(
                    !rects_overlap(hit_rects[i], hit_rects[j]),
                    "rects {i} and {j} overlap"
                );
            }
        }

        // Start at login switch responds cleanly to hit_test
        assert_eq!(
            layout.hit_test(&model, launch_sw.x + 5.0, launch_sw.y + 5.0),
            Some(ControlId::LaunchAtLoginSwitch)
        );

        // Low latency switch is disabled while disconnected
        let ll = layout.low_latency_switch;
        assert_eq!(layout.hit_test(&model, ll.x + 5.0, ll.y + 5.0), None);

        // Retry button is enabled while disconnected
        let retry = layout.footer_retry_btn.expect("retry");
        assert_eq!(
            layout.hit_test(&model, retry.x + 5.0, retry.y + 5.0),
            Some(ControlId::FooterRetry)
        );

        // Connecting disables Retry button
        model.state.device.status = ConnectionStatus::Connecting;
        let layout_conn = Layout::compute(&model);
        assert_eq!(
            layout_conn.hit_test(&model, retry.x + 5.0, retry.y + 5.0),
            None
        );

        // Connected enables Low Latency switch (unless pending) and hides footer
        model.state.device.status = ConnectionStatus::Connected;
        model.state.device.low_latency = LowLatencyState {
            enabled: Some(false),
            pending: false,
        };
        let layout_ok = Layout::compute(&model);
        assert!(layout_ok.footer_rect.is_none());
        assert_eq!(
            layout_ok.hit_test(&model, ll.x + 5.0, ll.y + 5.0),
            Some(ControlId::LowLatencySwitch)
        );

        model.state.device.low_latency.pending = true;
        assert_eq!(layout_ok.hit_test(&model, ll.x + 5.0, ll.y + 5.0), None);
    }

    #[test]
    fn popup_layout_expands_for_error_hint_and_checks_relative_time_timer() {
        let mut model = UiModel::new(
            WindowMode::Popup { anchor: None },
            sample_state(ConnectionStatus::Connected),
            1_700_000_500,
        );
        let base_layout = Layout::compute(&model);
        assert_eq!(base_layout.width, POPUP_LOGICAL_WIDTH);
        assert_eq!(base_layout.height, POPUP_LOGICAL_HEIGHT_BASE);
        assert!(base_layout.error_hint_rect.is_none());
        assert!(base_layout.auto_low_latency_row.is_none());
        assert!(base_layout.theme_row.is_none());
        assert!(!model.needs_relative_time_timer());

        model.error_hint = Some("Unable to update mode".to_string());
        model.state.device.case_battery = CaseBattery {
            percentage: Some(70),
            is_charging: false,
            is_live: false,
            last_updated_at: Some(1_700_000_000),
        };
        let err_layout = Layout::compute(&model);
        assert_eq!(err_layout.height, POPUP_LOGICAL_HEIGHT_WITH_ERROR);
        assert!(err_layout.error_hint_rect.is_some());
        assert!(model.needs_relative_time_timer());
    }
}
