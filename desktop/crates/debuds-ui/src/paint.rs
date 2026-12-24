use debuds_core::formatting::format_case_caption;
use debuds_core::model::{ConnectionStatus, DisconnectedReason, ThemeMode};
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, PixmapMut, Stroke, Transform,
};

use crate::layout::{ControlId, Layout, Rect, UiModel, theme_mode_index};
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

    if layout.is_menu {
        render_menu(model, layout, s, palette, fonts, pixmap);
        return;
    }

    if layout.has_custom_titlebar || layout.is_popup {
        pixmap.fill(Color::TRANSPARENT);
        let outer = Rect::new(0.0, 0.0, layout.width, layout.height);
        fill_rounded_rect(pixmap, outer, 12.0, s, palette.bg);
        stroke_rounded_rect(pixmap, outer, 12.0, 1.0, s, palette.border);
    } else {
        pixmap.fill(palette.bg.to_color());
    }

    if layout.has_custom_titlebar {
        draw_custom_titlebar(model, layout, s, palette, fonts, pixmap);
    }

    draw_header(model, layout, s, palette, fonts, pixmap);
    draw_battery_section(model, layout, s, palette, fonts, pixmap);

    // Hairline divider (pixel-snapped)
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
            (hint_rect.y + 11.5) * s,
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
            model.anim_auto_low_latency.value(),
            true,
            model.hovered == Some(ControlId::AutoLowLatencySwitch),
            model.pressed == Some(ControlId::AutoLowLatencySwitch),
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
            model.anim_launch_at_login.value(),
            true,
            model.hovered == Some(ControlId::LaunchAtLoginSwitch),
            model.pressed == Some(ControlId::LaunchAtLoginSwitch),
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

fn draw_custom_titlebar(
    model: &UiModel,
    layout: &Layout,
    s: f32,
    palette: &Palette,
    fonts: &mut FontCache,
    pixmap: &mut PixmapMut<'_>,
) {
    let bar = layout
        .titlebar_rect
        .unwrap_or_else(|| Rect::new(0.0, 0.0, layout.width, 38.0));
    let cy = bar.y + bar.h * 0.5;

    // Left: compact monochrome earbud-pair vector mark (14x14) + "Debuds" label
    draw_earbud_pair_mark(pixmap, 18.0, cy - 7.0, 14.0, s, palette.muted);
    fonts.draw_text(
        pixmap,
        (18.0 + 14.0 + 7.0) * s,
        (cy + 4.2) * s,
        "Debuds",
        12.0 * s,
        true,
        palette.muted.to_array(),
        None,
    );

    if let Some(min_rect) = layout.window_minimize_btn {
        let hovered = model.hovered == Some(ControlId::WindowMinimize);
        let pressed = model.pressed == Some(ControlId::WindowMinimize);
        if pressed {
            fill_rounded_rect(pixmap, min_rect, 6.0, s, palette.border);
        } else if hovered {
            fill_rounded_rect(pixmap, min_rect, 6.0, s, palette.surface_hover);
        }
        let icon_color = if hovered || pressed {
            palette.fg
        } else {
            palette.muted
        };
        let cx = ((min_rect.x + min_rect.w * 0.5) * s).round();
        let my = ((min_rect.y + min_rect.h * 0.5) * s).round() + 0.5;
        let half_w = (5.0 * s).round().max(4.0);
        let mut pb = PathBuilder::new();
        pb.move_to(cx - half_w, my);
        pb.line_to(cx + half_w, my);
        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(icon_color.to_color());
            paint.anti_alias = true;
            let stroke = Stroke {
                width: (1.4 * s).max(1.2),
                line_cap: LineCap::Round,
                ..Stroke::default()
            };
            pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }

    if let Some(close_rect) = layout.window_close_btn {
        let hovered = model.hovered == Some(ControlId::WindowClose);
        let pressed = model.pressed == Some(ControlId::WindowClose);
        if pressed {
            fill_rounded_rect(pixmap, close_rect, 6.0, s, Rgba::rgb(0xB9, 0x1C, 0x1C));
        } else if hovered {
            fill_rounded_rect(pixmap, close_rect, 6.0, s, Rgba::rgb(0xDC, 0x26, 0x26));
        }
        let icon_color = if hovered || pressed {
            Rgba::rgb(0xFF, 0xFF, 0xFF)
        } else {
            palette.muted
        };
        let cx = ((close_rect.x + close_rect.w * 0.5) * s).round();
        let my = ((close_rect.y + close_rect.h * 0.5) * s).round();
        let half = (4.25 * s).round().max(3.5);
        let mut pb = PathBuilder::new();
        pb.move_to(cx - half, my - half);
        pb.line_to(cx + half, my + half);
        pb.move_to(cx + half, my - half);
        pb.line_to(cx - half, my + half);
        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(icon_color.to_color());
            paint.anti_alias = true;
            let stroke = Stroke {
                width: (1.45 * s).max(1.25),
                line_cap: LineCap::Round,
                ..Stroke::default()
            };
            pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }
}

fn draw_earbud_pair_mark(
    pixmap: &mut PixmapMut<'_>,
    x: f32,
    y: f32,
    size: f32,
    s: f32,
    color: Rgba,
) {
    // Left earbud: rounded head + stem
    fill_circle(
        pixmap,
        (x + size * 0.28) * s,
        (y + size * 0.34) * s,
        (size * 0.22) * s,
        color,
    );
    fill_rounded_rect(
        pixmap,
        Rect::new(x + size * 0.22, y + size * 0.42, size * 0.16, size * 0.48),
        size * 0.08,
        s,
        color,
    );
    // Right earbud: mirrored rounded head + stem
    fill_circle(
        pixmap,
        (x + size * 0.72) * s,
        (y + size * 0.34) * s,
        (size * 0.22) * s,
        color,
    );
    fill_rounded_rect(
        pixmap,
        Rect::new(x + size * 0.62, y + size * 0.42, size * 0.16, size * 0.48),
        size * 0.08,
        s,
        color,
    );
}

fn render_menu(
    model: &UiModel,
    layout: &Layout,
    s: f32,
    palette: &Palette,
    fonts: &mut FontCache,
    pixmap: &mut PixmapMut<'_>,
) {
    pixmap.fill(Color::TRANSPARENT);
    let outer = Rect::new(0.0, 0.0, layout.width, layout.height);
    fill_rounded_rect(pixmap, outer, 10.0, s, palette.bg);
    stroke_rounded_rect(pixmap, outer, 10.0, 1.0, s, palette.border);

    if let Some(open_rect) = layout.menu_open_item {
        let hovered = model.hovered == Some(ControlId::MenuOpenApp);
        let pressed = model.pressed == Some(ControlId::MenuOpenApp);
        if pressed {
            fill_rounded_rect(pixmap, open_rect, 6.0, s, palette.border);
        } else if hovered {
            fill_rounded_rect(pixmap, open_rect, 6.0, s, palette.surface_hover);
        }
        let icon_color = if hovered || pressed {
            palette.fg
        } else {
            palette.muted
        };
        draw_expand_window_icon(
            pixmap,
            ((open_rect.x + 17.0) * s).round(),
            ((open_rect.y + open_rect.h * 0.5) * s).round(),
            s,
            icon_color,
        );
        fonts.draw_text(
            pixmap,
            (open_rect.x + 32.0) * s,
            (open_rect.y + open_rect.h * 0.5 + 4.3) * s,
            "Open Debuds",
            12.5 * s,
            false,
            palette.fg.to_array(),
            Some((open_rect.w - 38.0) * s),
        );
    }

    if let Some(quit_rect) = layout.menu_quit_item {
        let hovered = model.hovered == Some(ControlId::MenuQuit);
        let pressed = model.pressed == Some(ControlId::MenuQuit);
        if pressed {
            fill_rounded_rect(pixmap, quit_rect, 6.0, s, palette.border);
        } else if hovered {
            fill_rounded_rect(pixmap, quit_rect, 6.0, s, palette.surface_hover);
        }
        let active = hovered || pressed;
        let icon_color = if active {
            palette.status_low
        } else {
            palette.muted
        };
        let text_color = if active {
            palette.status_low
        } else {
            palette.fg
        };
        draw_power_icon(
            pixmap,
            ((quit_rect.x + 17.0) * s).round(),
            ((quit_rect.y + quit_rect.h * 0.5) * s).round(),
            s,
            icon_color,
        );
        fonts.draw_text(
            pixmap,
            (quit_rect.x + 32.0) * s,
            (quit_rect.y + quit_rect.h * 0.5 + 4.3) * s,
            "Quit Debuds",
            12.5 * s,
            false,
            text_color.to_array(),
            Some((quit_rect.w - 38.0) * s),
        );
    }
}

fn draw_expand_window_icon(pixmap: &mut PixmapMut<'_>, cx: f32, cy: f32, s: f32, icon_color: Rgba) {
    let half = (5.0 * s).round().max(4.0);
    let left = cx - half + 0.5;
    let right = cx + half - 0.5;
    let top = cy - half + 0.5;
    let bottom = cy + half - 0.5;
    let corner = (1.6 * s).max(1.0);
    let gap = (3.5 * s).round().max(3.0);

    let stroke_w = (1.35 * s).max(1.2);
    let mut paint = Paint::default();
    paint.set_color(icon_color.to_color());
    paint.anti_alias = true;
    let stroke = Stroke {
        width: stroke_w,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };

    let mut frame = PathBuilder::new();
    frame.move_to(cx + 0.5 * s, top);
    frame.line_to(left + corner, top);
    frame.quad_to(left, top, left, top + corner);
    frame.line_to(left, bottom - corner);
    frame.quad_to(left, bottom, left + corner, bottom);
    frame.line_to(right - corner, bottom);
    frame.quad_to(right, bottom, right, bottom - corner);
    frame.line_to(right, cy - 0.5 * s);
    if let Some(path) = frame.finish() {
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }

    let mut arrow = PathBuilder::new();
    arrow.move_to(cx - 0.5 * s, cy + 0.5 * s);
    arrow.line_to(right, top);
    arrow.move_to(right - gap, top);
    arrow.line_to(right, top);
    arrow.line_to(right, top + gap);
    if let Some(path) = arrow.finish() {
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

fn draw_power_icon(pixmap: &mut PixmapMut<'_>, cx: f32, cy: f32, s: f32, icon_color: Rgba) {
    let r = (4.8 * s).max(3.8);
    let stroke_w = (1.35 * s).max(1.2);
    let mut paint = Paint::default();
    paint.set_color(icon_color.to_color());
    paint.anti_alias = true;
    let stroke = Stroke {
        width: stroke_w,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };

    // Open-top arc (~280 degrees from -40 deg to +220 deg in screen coordinates)
    let start_deg: f32 = -45.0;
    let end_deg: f32 = 225.0;
    let steps = 20;
    let mut arc = PathBuilder::new();
    for i in 0..=steps {
        let deg = start_deg + (end_deg - start_deg) * (i as f32 / steps as f32);
        let rad = deg.to_radians();
        let px = cx + r * rad.cos();
        let py = cy + r * rad.sin();
        if i == 0 {
            arc.move_to(px, py);
        } else {
            arc.line_to(px, py);
        }
    }
    if let Some(path) = arc.finish() {
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }

    // Vertical power stem at top center
    let mut stem = PathBuilder::new();
    stem.move_to(cx, cy - r - 0.8 * s);
    stem.line_to(cx, cy - 0.4 * s);
    if let Some(path) = stem.finish() {
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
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

    let badge_right_edge = if let Some(open_btn) = layout.popup_open_app_btn {
        draw_open_full_app_button(
            open_btn,
            model.hovered == Some(ControlId::OpenFullApp),
            model.pressed == Some(ControlId::OpenFullApp),
            s,
            palette,
            pixmap,
        );
        open_btn.x - 6.0
    } else {
        hdr.x + hdr.w
    };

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
    let badge_w = text_w + 24.0;
    let badge_h = 22.0;
    let badge_rect = Rect::new(
        badge_right_edge - badge_w,
        hdr.y + (hdr.h - badge_h) * 0.5,
        badge_w,
        badge_h,
    );

    fill_rounded_rect(pixmap, badge_rect, badge_h * 0.5, s, palette.surface);
    fill_circle(
        pixmap,
        (badge_rect.x + 9.5) * s,
        (badge_rect.y + badge_rect.h * 0.5) * s,
        3.0 * s,
        dot_color,
    );
    fonts.draw_text(
        pixmap,
        (badge_rect.x + 17.0) * s,
        (badge_rect.y + 14.8) * s,
        status_label,
        badge_text_px,
        false,
        palette.muted.to_array(),
        None,
    );

    let title_max_w = (badge_rect.x - hdr.x - 8.0).max(40.0);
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

fn draw_open_full_app_button(
    rect: Rect,
    hovered: bool,
    pressed: bool,
    s: f32,
    palette: &Palette,
    pixmap: &mut PixmapMut<'_>,
) {
    let bg = if pressed {
        palette.border
    } else if hovered {
        palette.surface_hover
    } else {
        palette.surface
    };
    fill_rounded_rect(pixmap, rect, 6.0, s, bg);

    let icon_color = if hovered || pressed {
        palette.fg
    } else {
        palette.muted
    };

    let cx = ((rect.x + rect.w * 0.5) * s).round();
    let cy = ((rect.y + rect.h * 0.5) * s).round();
    draw_expand_window_icon(pixmap, cx, cy, s, icon_color);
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
        (rect.y + 20.5) * s,
        label,
        12.0 * s,
        false,
        palette.muted.to_array(),
        None,
    );

    if let Some(caption) = right_caption {
        let cap_px = 11.5 * s;
        let max_w = (rect.w - pad * 2.0 - 44.0).max(40.0);
        let measured = (fonts.measure_text(caption, cap_px, false) / s).min(max_w);
        fonts.draw_text(
            pixmap,
            (rect.x + rect.w - pad - measured) * s,
            (rect.y + 20.5) * s,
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

    let val_px = if rect.h >= 80.0 { 22.0 } else { 19.5 };
    let val_baseline = if rect.h >= 80.0 {
        rect.y + 52.0
    } else {
        rect.y + 45.5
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
            (val_baseline - 13.0) * s,
            12.5 * s,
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
        model.anim_low_latency.value(),
        model.can_toggle_low_latency(),
        model.hovered == Some(ControlId::LowLatencySwitch),
        model.pressed == Some(ControlId::LowLatencySwitch),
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
    progress: f32,
    enabled: bool,
    hovered: bool,
    pressed: bool,
    s: f32,
    palette: &Palette,
    fonts: &mut FontCache,
    pixmap: &mut PixmapMut<'_>,
) {
    let p = progress.clamp(0.0, 1.0);
    let max_text_w = (sw.x - row.x - 12.0).max(40.0);
    let title_color = if enabled { palette.fg } else { palette.muted };
    fonts.draw_text(
        pixmap,
        row.x * s,
        (row.y + 17.5) * s,
        title,
        13.5 * s,
        true,
        title_color.to_array(),
        Some(max_text_w * s),
    );
    fonts.draw_text(
        pixmap,
        row.x * s,
        (row.y + 34.5) * s,
        subtitle,
        11.5 * s,
        false,
        palette.muted.to_array(),
        Some(max_text_w * s),
    );

    let track_color = if !enabled {
        palette.switch_off.with_alpha(130)
    } else {
        let off_color = if hovered {
            palette.muted
        } else {
            palette.switch_off
        };
        off_color.lerp(palette.primary, p)
    };

    fill_rounded_rect(pixmap, sw, sw.h * 0.5, s, track_color);

    let thumb_inset = 3.0;
    let thumb_d = sw.h - thumb_inset * 2.0;
    let thumb_r = thumb_d * 0.5;
    let travel = (sw.w - thumb_inset * 2.0 - thumb_d).max(0.0);
    let stretch = if pressed && enabled { 2.5 } else { 0.0 };
    let thumb_w = thumb_d + stretch;
    let base_x = sw.x + thumb_inset + travel * p;
    let thumb_x = if p >= 0.5 {
        (base_x - stretch).max(sw.x + thumb_inset)
    } else {
        base_x
    };
    let thumb_rect = Rect::new(thumb_x, sw.y + thumb_inset, thumb_w, thumb_d);
    let thumb_color = palette.switch_thumb.lerp(palette.on_primary, p);
    fill_rounded_rect_subpixel(pixmap, thumb_rect, thumb_r, s, thumb_color);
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

    // Subtle hover highlight for non-active hovered segment behind the sliding pill
    for (mode, seg_rect) in segments {
        if model.state.theme != mode && model.hovered == Some(ControlId::ThemeOption(mode)) {
            fill_rounded_rect(pixmap, seg_rect, 6.0, s, palette.surface_hover);
        }
    }

    // Smoothly sliding active pill behind the segment labels
    let anim_idx = model.anim_theme_index.value().clamp(0.0, 2.0);
    let first_seg = segments[0].1;
    let pill_rect = Rect::new(
        first_seg.x + first_seg.w * anim_idx,
        first_seg.y,
        first_seg.w,
        first_seg.h,
    );
    fill_rounded_rect_subpixel(pixmap, pill_rect, 6.0, s, palette.primary);

    for (mode, seg_rect) in segments {
        let active = model.state.theme == mode;
        let label = match mode {
            ThemeMode::System => "System",
            ThemeMode::Light => "Light",
            ThemeMode::Dark => "Dark",
        };
        let seg_idx = theme_mode_index(mode);
        let focus_t = (1.0 - (anim_idx - seg_idx).abs()).clamp(0.0, 1.0);
        let label_px = 11.5 * s;
        let tw = fonts.measure_text(label, label_px, active) / s;
        let text_color = palette.muted.lerp(palette.on_primary, focus_t);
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
    let x = (r.x * scale).round();
    let y = (r.y * scale).round();
    let w = (r.w * scale).round().max(1.0);
    let h = (r.h * scale).round().max(1.0);
    let Some(rect) = tiny_skia::Rect::from_xywh(x, y, w, h) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color.to_color());
    paint.anti_alias = false;
    pixmap.fill_rect(rect, &paint, Transform::identity(), None);
}

fn fill_rounded_rect(pixmap: &mut PixmapMut<'_>, r: Rect, radius: f32, scale: f32, color: Rgba) {
    let x0 = (r.x * scale).round();
    let y0 = (r.y * scale).round();
    let x1 = ((r.x + r.w) * scale).round();
    let y1 = ((r.y + r.h) * scale).round();
    let w = (x1 - x0).max(1.0);
    let h = (y1 - y0).max(1.0);
    let Some(path) = rounded_rect_path(x0, y0, w, h, radius * scale) else {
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

fn fill_rounded_rect_subpixel(
    pixmap: &mut PixmapMut<'_>,
    r: Rect,
    radius: f32,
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
    let stroke_px = (stroke_width * scale).round().max(1.0);
    let half = 0.5 * stroke_px;
    let x0 = (r.x * scale).round();
    let y0 = (r.y * scale).round();
    let x1 = ((r.x + r.w) * scale).round();
    let y1 = ((r.y + r.h) * scale).round();
    let w = (x1 - x0 - stroke_px).max(1.0);
    let h = (y1 - y0 - stroke_px).max(1.0);
    let rad = (radius * scale - half).max(0.0);

    let Some(path) = rounded_rect_path(x0 + half, y0 + half, w, h, rad) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color.to_color());
    paint.anti_alias = true;
    let stroke = Stroke {
        width: stroke_px,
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

                let menu_pm = render_fixture(WindowMode::Menu { anchor: None }, dark, connected);
                let menu_non_zero = menu_pm.data().iter().filter(|&&b| b != 0).count();
                assert!(menu_non_zero > 2_000);
                assert_eq!(&menu_pm.data()[0..4], &[0, 0, 0, 0]);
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
