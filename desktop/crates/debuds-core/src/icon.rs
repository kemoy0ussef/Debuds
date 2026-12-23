pub const TRAY_ICON_SIZE: usize = 32;
const SAMPLES: usize = 4;

/// Renders a crisp, supersampled 32x32 earbud-pair icon in straight-alpha RGBA
/// using the specified foreground RGB ink color.
pub fn render_earbud_icon_rgba(rgb: [u8; 3]) -> Vec<u8> {
    let [r, g, b] = rgb;
    let mut rgba = vec![0u8; TRAY_ICON_SIZE * TRAY_ICON_SIZE * 4];
    for py in 0..TRAY_ICON_SIZE {
        for px in 0..TRAY_ICON_SIZE {
            let mut hits = 0u32;
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let x =
                        (px as f32 + (sx as f32 + 0.5) / SAMPLES as f32) / TRAY_ICON_SIZE as f32;
                    let y =
                        (py as f32 + (sy as f32 + 0.5) / SAMPLES as f32) / TRAY_ICON_SIZE as f32;
                    if is_inside_earbud_pair(x, y) {
                        hits += 1;
                    }
                }
            }
            if hits > 0 {
                let alpha = ((hits * 255) / (SAMPLES * SAMPLES) as u32) as u8;
                let idx = (py * TRAY_ICON_SIZE + px) * 4;
                rgba[idx] = r;
                rgba[idx + 1] = g;
                rgba[idx + 2] = b;
                rgba[idx + 3] = alpha;
            }
        }
    }
    rgba
}

/// Renders a crisp, supersampled 32x32 monochrome earbud-pair tray icon with high contrast
/// for either a light taskbar (dark ink) or dark taskbar (white ink).
pub fn render_tray_icon_rgba(light_taskbar: bool) -> Vec<u8> {
    let rgb = if light_taskbar {
        [23u8, 23u8, 23u8]
    } else {
        [250u8, 250u8, 250u8]
    };
    render_earbud_icon_rgba(rgb)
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

fn is_inside_left_earbud(x: f32, y: f32) -> bool {
    let head = sd_capsule(x, y, 0.25, 0.30, 0.36, 0.30) <= 0.125;
    let stem = sd_capsule(x, y, 0.23, 0.34, 0.23, 0.80) <= 0.068;
    head || stem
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
