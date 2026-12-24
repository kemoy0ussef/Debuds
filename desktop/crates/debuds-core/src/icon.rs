pub const TRAY_ICON_SIZE: usize = 32;

/// Renders a crisp, supersampled earbud-pair icon at `size x size` pixels in straight-alpha RGBA
/// using the specified foreground RGB ink color.
pub fn render_earbud_icon_rgba_sized(rgb: [u8; 3], size: usize) -> Vec<u8> {
    let size = size.max(1);
    let samples: usize = if size <= 32 { 8 } else { 6 };
    let total_samples = (samples * samples) as u32;
    let [r, g, b] = rgb;
    let mut rgba = vec![0u8; size * size * 4];
    for py in 0..size {
        for px in 0..size {
            let mut hits = 0u32;
            for sy in 0..samples {
                for sx in 0..samples {
                    let x = (px as f32 + (sx as f32 + 0.5) / samples as f32) / size as f32;
                    let y = (py as f32 + (sy as f32 + 0.5) / samples as f32) / size as f32;
                    if is_inside_earbud_pair(x, y) {
                        hits += 1;
                    }
                }
            }
            if hits > 0 {
                let alpha = ((hits * 255 + total_samples / 2) / total_samples).min(255) as u8;
                let idx = (py * size + px) * 4;
                rgba[idx] = r;
                rgba[idx + 1] = g;
                rgba[idx + 2] = b;
                rgba[idx + 3] = alpha;
            }
        }
    }
    rgba
}

/// Renders a crisp, supersampled 32x32 earbud-pair icon in straight-alpha RGBA
/// using the specified foreground RGB ink color.
pub fn render_earbud_icon_rgba(rgb: [u8; 3]) -> Vec<u8> {
    render_earbud_icon_rgba_sized(rgb, TRAY_ICON_SIZE)
}

/// Renders a crisp, supersampled monochrome earbud-pair tray icon at `size x size` pixels
/// with high contrast for either a light taskbar (dark ink) or dark taskbar (white ink).
pub fn render_tray_icon_rgba_sized(light_taskbar: bool, size: usize) -> Vec<u8> {
    let rgb = if light_taskbar {
        [23u8, 23u8, 23u8]
    } else {
        [250u8, 250u8, 250u8]
    };
    render_earbud_icon_rgba_sized(rgb, size)
}

/// Renders a crisp, supersampled 32x32 monochrome earbud-pair tray icon with high contrast
/// for either a light taskbar (dark ink) or dark taskbar (white ink).
pub fn render_tray_icon_rgba(light_taskbar: bool) -> Vec<u8> {
    render_tray_icon_rgba_sized(light_taskbar, TRAY_ICON_SIZE)
}

/// Converts straight-alpha RGBA bytes into premultiplied BGRA bytes for Win32 32-bit DIB `HICON`.
pub fn rgba_to_bgra_premultiplied(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for px in rgba.as_chunks::<4>().0 {
        let a = u16::from(px[3]);
        let r = ((u16::from(px[0]) * a + 127) / 255) as u8;
        let g = ((u16::from(px[1]) * a + 127) / 255) as u8;
        let b = ((u16::from(px[2]) * a + 127) / 255) as u8;
        out.extend_from_slice(&[b, g, r, px[3]]);
    }
    out
}

/// Converts straight-alpha RGBA bytes into big-endian ARGB32 bytes for Linux `StatusNotifierItem`.
pub fn rgba_to_argb_be(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for px in rgba.as_chunks::<4>().0 {
        out.extend_from_slice(&[px[3], px[0], px[1], px[2]]);
    }
    out
}

fn is_inside_earbud_pair(x: f32, y: f32) -> bool {
    is_inside_left_earbud(x, y) || is_inside_left_earbud(1.0 - x, y)
}

/// Sleek minimalist in-ear earbud silhouette: contoured acoustic head facing inward,
/// slender tapered stem, and subtle vertical acoustic vent negative-space cutout.
fn is_inside_left_earbud(x: f32, y: f32) -> bool {
    // Contoured head: smooth union of outer shell and inward-facing ear-tip bulb
    let outer_head = sd_ellipse(x - 0.255, y - 0.305, 0.145, 0.145);
    let inner_tip = sd_capsule(x, y, 0.26, 0.295, 0.385, 0.295) - 0.105;
    let head_sd = smooth_min(outer_head, inner_tip, 0.045);

    // Tapered slender stem descending smoothly from outer side of housing
    let stem_sd = sd_tapered_capsule(x, y, 0.195, 0.34, 0.185, 0.825, 0.064, 0.046);

    let body_sd = smooth_min(head_sd, stem_sd, 0.04);
    if body_sd > 0.0 {
        return false;
    }

    // Subtle inner acoustic vent slit cutout (kept clean so it remains crisp at small sizes)
    let vent = sd_capsule(x, y, 0.215, 0.255, 0.215, 0.345) <= 0.022;
    !vent
}

fn smooth_min(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

fn sd_ellipse(px: f32, py: f32, rx: f32, ry: f32) -> f32 {
    let nx = px / rx;
    let ny = py / ry;
    let len = (nx * nx + ny * ny).sqrt();
    (len - 1.0) * rx.min(ry)
}

fn sd_capsule(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let ba_dot = bax * bax + bay * bay;
    let h = if ba_dot <= f32::EPSILON {
        0.0
    } else {
        ((pax * bax + pay * bay) / ba_dot).clamp(0.0, 1.0)
    };
    let dx = pax - bax * h;
    let dy = pay - bay * h;
    (dx * dx + dy * dy).sqrt()
}

#[allow(clippy::too_many_arguments)]
fn sd_tapered_capsule(
    px: f32,
    py: f32,
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    ra: f32,
    rb: f32,
) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let ba_dot = bax * bax + bay * bay;
    let h = if ba_dot <= f32::EPSILON {
        0.0
    } else {
        ((pax * bax + pay * bay) / ba_dot).clamp(0.0, 1.0)
    };
    let dx = pax - bax * h;
    let dy = pay - bay * h;
    let r = ra + (rb - ra) * h;
    (dx * dx + dy * dy).sqrt() - r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_expected_dimensions_and_foreground_ink() {
        let dark_ink = render_tray_icon_rgba(true);
        let light_ink = render_tray_icon_rgba(false);

        assert_eq!(dark_ink.len(), TRAY_ICON_SIZE * TRAY_ICON_SIZE * 4);
        assert_eq!(light_ink.len(), TRAY_ICON_SIZE * TRAY_ICON_SIZE * 4);

        // Top-left corner must remain fully transparent
        assert_eq!(&dark_ink[0..4], &[0, 0, 0, 0]);
        assert_eq!(&light_ink[0..4], &[0, 0, 0, 0]);

        let dark_opaque = dark_ink
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] == 255 && px[0] == 23 && px[1] == 23 && px[2] == 23)
            .count();
        let light_opaque = light_ink
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] == 255 && px[0] == 250 && px[1] == 250 && px[2] == 250)
            .count();
        assert!(dark_opaque > 50);
        assert_eq!(dark_opaque, light_opaque);

        // Sized variant at 20x20 (125% DPI tray icon)
        let sized_20 = render_tray_icon_rgba_sized(false, 20);
        assert_eq!(sized_20.len(), 20 * 20 * 4);
        assert_eq!(&sized_20[0..4], &[0, 0, 0, 0]);
    }

    #[test]
    fn converts_rgba_to_premultiplied_bgra_and_argb_be() {
        let sample = [200u8, 100, 50, 128, 250, 250, 250, 255, 10, 20, 30, 0];

        let bgra = rgba_to_bgra_premultiplied(&sample);
        assert_eq!(bgra.len(), sample.len());
        // Half-alpha pixel premultiplied + swapped R/B
        assert_eq!(bgra[3], 128);
        assert_eq!(bgra[0], 25); // 50 * 128 / 255 ≈ 25
        assert_eq!(bgra[1], 50); // 100 * 128 / 255 ≈ 50
        assert_eq!(bgra[2], 100); // 200 * 128 / 255 ≈ 100
        // Fully opaque pixel
        assert_eq!(&bgra[4..8], &[250, 250, 250, 255]);
        // Fully transparent pixel premultiplies RGB to 0
        assert_eq!(&bgra[8..12], &[0, 0, 0, 0]);

        let argb = rgba_to_argb_be(&sample);
        assert_eq!(
            argb,
            vec![128, 200, 100, 50, 255, 250, 250, 250, 0, 10, 20, 30]
        );
    }
}
