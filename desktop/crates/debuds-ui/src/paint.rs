use debuds_core::formatting::format_case_caption;
use debuds_core::model::{ConnectionStatus, DisconnectedReason, ThemeMode};
use tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, PixmapMut, Stroke, Transform};

use crate::layout::{ControlId, Layout, Rect, UiModel};
use crate::text::FontCache;
use crate::theme::{Palette, Rgba};

pub fn render_ui(
    model: &UiModel,
    layout: &Layout,
    scale: f32,
    fonts: &mut FontCache,
    pixmap: &mut PixmapMut<'_>,
) {
    let palette = Palette::for_dark(model.state.resolved_dark());
    let s = scale.max(0.5);

    if layout.is_popup {
        pixmap.fill(Color::TRANSPARENT);
        let outer = Rect::new(0.5, 0.5, layout.width - 1.0, layout.height - 1.0);
        fill_rounded_rect(pixmap, outer, 12.0, s, palette.bg);
        stroke_rounded_rect(pixmap, outer, 12.0, 1.0, s, palette.border);
    } else {
        pixmap.fill(palette.bg.to_color());
    }

    draw_header(model, layout, s, palette, fonts, pixmap);
    draw_battery_section(model, layout, s, palette, fonts, pixmap);

    // Hairline divider
    fill_rect(
        pixmap,
        Rect::new(
            layout.header_rect.x,
            layout.divider_y,
            layout.header_rect.w,
            1.0,
        ),
        s,
        palette.border,
    );

    draw_low_latency_row(model, layout, s, palette, fonts, pixmap);

    if let Some(hint_rect) = layout.error_hint_rect
        && let Some(hint) = model.error_hint.as_deref()
    {
        fonts.draw_text(
            pixmap,
            hint_rect.x * s,
            (hint_rect.y + 12.0) * s,
            hint,
            11.5 * s,
            false,
            palette.status_low.to_array(),
            Some(hint_rect.w * s),
        );
    }

    if let (Some(auto_row), Some(auto_sw)) =
        (layout.auto_low_latency_row, layout.auto_low_latency_switch)
    {
        draw_toggle_row(
            auto_row,
            auto_sw,
            "Auto low latency",
            "Enable automatically on connect",
            model.state.auto_low_latency,
            true,
            model.hovered == Some(ControlId::AutoLowLatencySwitch),
            s,
            palette,
            fonts,
            pixmap,
        );
    }

    if let (Some(launch_row), Some(launch_sw)) =
        (layout.launch_at_login_row, layout.launch_at_login_switch)
    {
        draw_toggle_row(
            launch_row,
            launch_sw,
            "Start at login",
            "Run Debuds quietly in the background",
            model.state.launch_at_login,
            true,
            model.hovered == Some(ControlId::LaunchAtLoginSwitch),
            s,
            palette,
            fonts,
            pixmap,
        );
    }

    if let (Some(theme_row), Some(container), Some(segments)) = (
        layout.theme_row,
        layout.theme_container,
        layout.theme_segments,
    ) {
        draw_theme_row(
            model, theme_row, container, segments, s, palette, fonts, pixmap,
        );
    }

    if let (Some(footer), Some(retry_btn)) = (layout.footer_rect, layout.footer_retry_btn) {
        draw_footer(model, footer, retry_btn, s, palette, fonts, pixmap);
    }
}

fn draw_header(
    model: &UiModel,
    layout: &Layout,
    s: f32,
    palette: &Palette,
    fonts: &mut FontCache,
    pixmap: &mut PixmapMut<'_>,
) {
    let hdr = layout.header_rect;
    let title_px = if layout.is_popup { 14.5 } else { 15.5 };

    let (status_label, dot_color) = match model.state.device.status {
        ConnectionStatus::Connected => ("Connected", palette.status_connected),
        ConnectionStatus::Connecting => (
            "Connecting",
            if model.pulse_dim {
                palette.muted.with_alpha(110)
            } else {
                palette.muted
            },
        ),
        ConnectionStatus::Disconnected => ("Disconnected", palette.status_disconnected_dot),
    };

    let badge_text_px = 11.5 * s;
    let text_w = fonts.measure_text(status_label, badge_text_px, false) / s;
    let badge_w = text_w + 26.0;
    let badge_h = 22.0;
    let badge_rect = Rect::new(
        hdr.x + hdr.w - badge_w,
        hdr.y + (hdr.h - badge_h) * 0.5,
        badge_w,
        badge_h,
    );

    fill_rounded_rect(pixmap, badge_rect, badge_h * 0.5, s, palette.surface);
    fill_circle(
        pixmap,
        (badge_rect.x + 10.0) * s,
        (badge_rect.y + badge_rect.h * 0.5) * s,
        3.2 * s,
        dot_color,
    );
    fonts.draw_text(
        pixmap,
        (badge_rect.x + 18.0) * s,
        (badge_rect.y + 15.0) * s,
        status_label,
        badge_text_px,
        false,
        palette.muted.to_array(),
        None,
    );

    let title_max_w = (badge_rect.x - hdr.x - 10.0).max(40.0);
    fonts.draw_text(
        pixmap,
        hdr.x * s,
        (hdr.y + hdr.h * 0.5 + 5.0) * s,
        "Redmi Buds 6 Play",
        title_px * s,
        true,
        palette.fg.to_array(),
        Some(title_max_w * s),
    );
}

fn draw_battery_section(
    model: &UiModel,
    layout: &Layout,
    s: f32,
    palette: &Palette,
    fonts: &mut FontCache,
    pixmap: &mut PixmapMut<'_>,
) {
    let dev = &model.state.device;
    let connected = dev.status == ConnectionStatus::Connected;

    let (left_pct, left_chg) = match (connected, dev.left) {
        (true, Some(b)) => (Some(b.percentage), b.is_charging),
        _ => (None, false),
    };
    draw_battery_tile(
        layout.left_tile,
        "Left",
        left_pct,
        left_chg,
        left_pct.is_some(),
        None,
        s,
        palette,
        fonts,
        pixmap,
    );

    let (right_pct, right_chg) = match (connected, dev.right) {
        (true, Some(b)) => (Some(b.percentage), b.is_charging),
        _ => (None, false),
    };
    draw_battery_tile(
        layout.right_tile,
        "Right",
        right_pct,
        right_chg,
        right_pct.is_some(),
        None,
        s,
        palette,
        fonts,
        pixmap,
    );

    let case = &dev.case_battery;
    let caption = format_case_caption(case, model.now_unix_secs);
    draw_battery_tile(
        layout.case_tile,
        "Case",
        case.percentage,
        case.is_live && case.is_charging,
        case.is_live,
        caption.as_deref(),
        s,
        palette,
        fonts,
        pixmap,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_battery_tile(
    rect: Rect,
    label: &str,
    percentage: Option<u8>,
    is_charging: bool,
    is_live: bool,
    right_caption: Option<&str>,
    s: f32,
    palette: &Palette,
    fonts: &mut FontCache,
    pixmap: &mut PixmapMut<'_>,
) {
    fill_rounded_rect(pixmap, rect, 10.0, s, palette.surface);

    let pad = 12.0;
    fonts.draw_text(
        pixmap,
        (rect.x + pad) * s,
        (rect.y + 21.0) * s,
        label,
        12.0 * s,
        false,
        palette.muted.to_array(),
        None,
    );

    if let Some(caption) = right_caption {
        let cap_px = 11.0 * s;
        let max_w = (rect.w - pad * 2.0 - 44.0).max(40.0);
        let measured = (fonts.measure_text(caption, cap_px, false) / s).min(max_w);
        fonts.draw_text(
            pixmap,
            (rect.x + rect.w - pad - measured) * s,
            (rect.y + 21.0) * s,
            caption,
            cap_px,
            false,
            palette.muted.to_array(),
            Some(max_w * s),
        );
    }

    let (value_text, tone_color, bar_color) = match percentage {
        Some(pct) => {
            let text = format!("{pct}%");
            if !is_live {
                (text, palette.muted, palette.muted.with_alpha(150))
            } else if is_charging {
                (text, palette.status_charging, palette.status_charging)
            } else if pct <= 20 {
                (text, palette.status_low, palette.status_low)
            } else {
                (text, palette.fg, palette.primary)
            }
        }
        None => ("\u{2014}".to_string(), palette.muted, palette.track),
    };

    let val_px = if rect.h >= 80.0 { 22.0 } else { 19.0 };
    let val_baseline = if rect.h >= 80.0 {
        rect.y + 52.0
    } else {
        rect.y + 46.0
    };
    fonts.draw_text_tabular(
        pixmap,
        (rect.x + pad) * s,
        val_baseline * s,
        &value_text,
        val_px * s,
        true,
        tone_color.to_array(),
        None,
    );

    if is_live && is_charging {
        let val_w = fonts.measure_text_tabular(&value_text, val_px * s, true) / s;
        draw_lightning_bolt(
            pixmap,
            (rect.x + pad + val_w + 5.0) * s,
            (val_baseline - 13.5) * s,
            13.0 * s,
            palette.status_charging,
        );
    }

    let bar_h = 5.0;
    let bar_rect = Rect::new(
        rect.x + pad,
        rect.y + rect.h - pad - bar_h,
        rect.w - pad * 2.0,
        bar_h,
    );
    fill_rounded_rect(pixmap, bar_rect, bar_h * 0.5, s, palette.track);

    if let Some(pct) = percentage {
        let frac = (f32::from(pct.min(100)) / 100.0).clamp(0.0, 1.0);
        let fill_w = (bar_rect.w * frac).max(if pct > 0 { bar_h } else { 0.0 });
        if fill_w > 0.0 {
            fill_rounded_rect(
                pixmap,
                Rect::new(bar_rect.x, bar_rect.y, fill_w, bar_rect.h),
                bar_h * 0.5,
                s,
                bar_color,
            );
        }
    }
}

fn draw_low_latency_row(
    model: &UiModel,
    layout: &Layout,
    s: f32,
    palette: &Palette,
    fonts: &mut FontCache,
    pixmap: &mut PixmapMut<'_>,
) {
    let ll = model.state.device.low_latency;
    let subtitle = if !model.is_connected() {
        "Connect earbuds to toggle"
    } else if ll.pending {
        "Updating\u{2026}"
    } else if ll.enabled == Some(true) {
        "Gaming mode active"
    } else {
        "Reduce audio delay"
    };

    draw_toggle_row(
        layout.low_latency_row,
        layout.low_latency_switch,
        "Low latency mode",
        subtitle,
        ll.enabled == Some(true),
        model.can_toggle_low_latency(),
        model.hovered == Some(ControlId::LowLatencySwitch),
        s,
        palette,
        fonts,
        pixmap,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_toggle_row(
    row: Rect,
    sw: Rect,
    title: &str,
    subtitle: &str,
    checked: bool,
    enabled: bool,
    hovered: bool,
    s: f32,
    palette: &Palette,
    fonts: &mut FontCache,
    pixmap: &mut PixmapMut<'_>,
) {
    let max_text_w = (sw.x - row.x - 12.0).max(40.0);
    let title_color = if enabled { palette.fg } else { palette.muted };
    fonts.draw_text(
        pixmap,
        row.x * s,
        (row.y + 18.0) * s,
        title,
        13.5 * s,
        true,
        title_color.to_array(),
        Some(max_text_w * s),
    );
    fonts.draw_text(
        pixmap,
        row.x * s,
        (row.y + 35.0) * s,
        subtitle,
        11.5 * s,
        false,
        palette.muted.to_array(),
        Some(max_text_w * s),
    );

    let track_color = if !enabled {
        palette.switch_off.with_alpha(130)
    } else if checked {
        palette.primary
    } else if hovered {
        palette.muted
    } else {
        palette.switch_off
    };

    fill_rounded_rect(pixmap, sw, sw.h * 0.5, s, track_color);

    let thumb_r = (sw.h - 6.0) * 0.5;
    let thumb_cx = if checked {
        sw.x + sw.w - 3.0 - thumb_r
    } else {
        sw.x + 3.0 + thumb_r
    };
    let thumb_cy = sw.y + sw.h * 0.5;
    let thumb_color = if checked {
        palette.on_primary
    } else {
        palette.switch_thumb
    };
    fill_circle(pixmap, thumb_cx * s, thumb_cy * s, thumb_r * s, thumb_color);
}

#[allow(clippy::too_many_arguments)]
fn draw_theme_row(
    model: &UiModel,
    row: Rect,
    container: Rect,
    segments: [(ThemeMode, Rect); 3],
    s: f32,
    palette: &Palette,
    fonts: &mut FontCache,
    pixmap: &mut PixmapMut<'_>,
) {
    fonts.draw_text(
        pixmap,
        row.x * s,
        (row.y + row.h * 0.5 + 4.5) * s,
        "Theme",
        13.5 * s,
        true,
        palette.fg.to_array(),
        None,
    );

    fill_rounded_rect(pixmap, container, 8.0, s, palette.surface);
    stroke_rounded_rect(pixmap, container, 8.0, 1.0, s, palette.border);

    for (mode, seg_rect) in segments {
        let active = model.state.theme == mode;
        let hovered = model.hovered == Some(ControlId::ThemeOption(mode));
        if active {
            fill_rounded_rect(pixmap, seg_rect, 6.0, s, palette.primary);
        } else if hovered {
            fill_rounded_rect(pixmap, seg_rect, 6.0, s, palette.surface_hover);
        }

        let label = match mode {
            ThemeMode::System => "System",
            ThemeMode::Light => "Light",
            ThemeMode::Dark => "Dark",
        };
        let label_px = 11.5 * s;
        let tw = fonts.measure_text(label, label_px, active) / s;
        let text_color = if active {
            palette.on_primary
        } else {
            palette.muted
        };
        fonts.draw_text(
            pixmap,
            (seg_rect.x + (seg_rect.w - tw) * 0.5) * s,
            (seg_rect.y + seg_rect.h * 0.5 + 4.0) * s,
            label,
            label_px,
            active,
            text_color.to_array(),
            None,
        );
    }
}

fn draw_footer(
    model: &UiModel,
    footer: Rect,
    retry_btn: Rect,
    s: f32,
    palette: &Palette,
    fonts: &mut FontCache,
    pixmap: &mut PixmapMut<'_>,
) {
    fill_rounded_rect(pixmap, footer, 9.0, s, palette.surface);

    let msg = match model.state.device.status {
        ConnectionStatus::Connecting => "Connecting to earbuds\u{2026}",
        ConnectionStatus::Disconnected => match model.state.device.reason {
            Some(DisconnectedReason::BluetoothOff) => "Turn on Bluetooth to connect",
            Some(DisconnectedReason::NotPaired) => "Pair Redmi Buds 6 Play in settings",
            Some(DisconnectedReason::PermissionRequired) => "Bluetooth permission required",
            Some(DisconnectedReason::Waiting) | None => "Open case or connect earbuds",
        },
        ConnectionStatus::Connected => "",
    };

    let max_msg_w = (retry_btn.x - footer.x - 18.0).max(40.0);
    fonts.draw_text(
        pixmap,
        (footer.x + 12.0) * s,
        (footer.y + footer.h * 0.5 + 4.0) * s,
        msg,
        11.5 * s,
        false,
        palette.muted.to_array(),
        Some(max_msg_w * s),
    );

    let can_retry = model.can_retry();
    let hovered = model.hovered == Some(ControlId::FooterRetry);
    let btn_bg = if !can_retry {
        palette.track
    } else if hovered {
        palette.primary.with_alpha(220)
    } else {
        palette.primary
    };
    let btn_fg = if can_retry {
        palette.on_primary
    } else {
        palette.muted
    };

    fill_rounded_rect(pixmap, retry_btn, 7.0, s, btn_bg);
    let label = "Retry";
    let label_px = 11.5 * s;
    let tw = fonts.measure_text(label, label_px, true) / s;
    fonts.draw_text(
        pixmap,
        (retry_btn.x + (retry_btn.w - tw) * 0.5) * s,
        (retry_btn.y + retry_btn.h * 0.5 + 4.0) * s,
        label,
        label_px,
        true,
        btn_fg.to_array(),
        None,
    );
}

fn fill_rect(pixmap: &mut PixmapMut<'_>, r: Rect, scale: f32, color: Rgba) {
    let Some(rect) = tiny_skia::Rect::from_xywh(r.x * scale, r.y * scale, r.w * scale, r.h * scale)
    else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color.to_color());
    paint.anti_alias = false;
    pixmap.fill_rect(rect, &paint, Transform::identity(), None);
}

fn fill_rounded_rect(pixmap: &mut PixmapMut<'_>, r: Rect, radius: f32, scale: f32, color: Rgba) {
    let Some(path) = rounded_rect_path(
        r.x * scale,
        r.y * scale,
        r.w * scale,
        r.h * scale,
        radius * scale,
    ) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color.to_color());
    paint.anti_alias = true;
    pixmap.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}

fn stroke_rounded_rect(
    pixmap: &mut PixmapMut<'_>,
    r: Rect,
    radius: f32,
    stroke_width: f32,
    scale: f32,
    color: Rgba,
) {
    let Some(path) = rounded_rect_path(
        r.x * scale,
        r.y * scale,
        r.w * scale,
        r.h * scale,
        radius * scale,
    ) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color.to_color());
    paint.anti_alias = true;
    let stroke = Stroke {
        width: (stroke_width * scale).max(1.0),
        ..Stroke::default()
    };
    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

fn fill_circle(pixmap: &mut PixmapMut<'_>, cx: f32, cy: f32, radius: f32, color: Rgba) {
    let Some(path) = PathBuilder::from_circle(cx, cy, radius) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color.to_color());
    paint.anti_alias = true;
    pixmap.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}

fn draw_lightning_bolt(pixmap: &mut PixmapMut<'_>, x: f32, y: f32, size: f32, color: Rgba) {
    let mut pb = PathBuilder::new();
    pb.move_to(x + size * 0.56, y + size * 0.04);
    pb.line_to(x + size * 0.14, y + size * 0.56);
    pb.line_to(x + size * 0.46, y + size * 0.56);
    pb.line_to(x + size * 0.36, y + size * 0.96);
    pb.line_to(x + size * 0.86, y + size * 0.42);
    pb.line_to(x + size * 0.52, y + size * 0.42);
    pb.close();
    let Some(path) = pb.finish() else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color.to_color());
    paint.anti_alias = true;
    pixmap.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let k = r * 0.552_284_8;
    let right = x + w;
    let bottom = y + h;

    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(right - r, y);
    pb.cubic_to(right - r + k, y, right, y + r - k, right, y + r);
    pb.line_to(right, bottom - r);
    pb.cubic_to(
        right,
        bottom - r + k,
        right - r + k,
        bottom,
        right - r,
        bottom,
    );
    pb.line_to(x + r, bottom);
    pb.cubic_to(x + r - k, bottom, x, bottom - r + k, x, bottom - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

/// Swaps R and B channels in-place for zero-copy Win32 DIB / X11 / Wayland ARGB8888 blitting.
pub fn rgba_premul_to_bgra_premul_in_place(bytes: &mut [u8]) {
    for px in bytes.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::WindowMode;
    use debuds_core::model::{
        AppStateSnapshot, CaseBattery, ConnectionStatus, DeviceSnapshot, EarbudBattery,
        LowLatencyState,
    };
    use tiny_skia::Pixmap;

    fn render_fixture(mode: WindowMode, dark: bool, connected: bool) -> Pixmap {
        let mut device = DeviceSnapshot::initial(None);
        if connected {
            device.status = ConnectionStatus::Connected;
            device.reason = None;
            device.left = Some(EarbudBattery {
                percentage: 88,
                is_charging: true,
            });
            device.right = Some(EarbudBattery {
                percentage: 15,
                is_charging: false,
            });
            device.case_battery = CaseBattery {
                percentage: Some(64),
                is_charging: false,
                is_live: false,
                last_updated_at: Some(1_700_000_000),
            };
            device.low_latency = LowLatencyState {
                enabled: Some(true),
                pending: false,
            };
        }
        let state = AppStateSnapshot {
            device,
            auto_low_latency: true,
            launch_at_login: false,
            theme: if dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            system_dark: dark,
        };
        let model = UiModel::new(mode, state, 1_700_000_300);
        let layout = Layout::compute(&model);
        let mut pixmap =
            Pixmap::new(layout.width as u32, layout.height as u32).expect("pixmap alloc");
        let mut fonts = FontCache::load_system();
        render_ui(&model, &layout, 1.0, &mut fonts, &mut pixmap.as_mut());
        pixmap
    }

    #[test]
    fn renders_main_and_popup_frames_in_light_and_dark_modes() {
        for dark in [false, true] {
            for connected in [false, true] {
                let main_pm = render_fixture(WindowMode::Main, dark, connected);
                let non_zero = main_pm.data().iter().filter(|&&b| b != 0).count();
                assert!(non_zero > 10_000);

                let popup_pm = render_fixture(WindowMode::Popup { anchor: None }, dark, connected);
                let popup_non_zero = popup_pm.data().iter().filter(|&&b| b != 0).count();
                assert!(popup_non_zero > 10_000);

                // Top-left (0, 0) corner pixel outside 12px rounded border must be fully transparent!
                assert_eq!(&popup_pm.data()[0..4], &[0, 0, 0, 0]);
            }
        }
    }

    #[test]
    fn swaps_rgba_to_bgra_in_place() {
        let mut buf = [10u8, 20, 30, 255, 100, 150, 200, 128];
        rgba_premul_to_bgra_premul_in_place(&mut buf);
        assert_eq!(buf, [30, 20, 10, 255, 200, 150, 100, 128]);
    }
}
