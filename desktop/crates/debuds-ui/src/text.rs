use std::collections::HashMap;
use std::path::Path;

use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use tiny_skia::PixmapMut;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    bold: bool,
    px_tenths: u16,
    ch: char,
}

struct CachedGlyph {
    width: usize,
    height: usize,
    left: i32,
    top: i32,
    advance: f32,
    alpha: Vec<u8>,
}

pub struct FontCache {
    regular: Option<FontVec>,
    bold: Option<FontVec>,
    glyphs: HashMap<GlyphKey, CachedGlyph>,
}

impl FontCache {
    pub fn load_system() -> Self {
        let regular = load_first_font(regular_font_candidates());
        let bold = load_first_font(bold_font_candidates());
        Self {
            regular,
            bold,
            glyphs: HashMap::with_capacity(256),
        }
    }

    pub fn measure_text(&mut self, text: &str, px: f32, bold: bool) -> f32 {
        self.measure_text_impl(text, px, bold, false)
    }

    pub fn measure_text_tabular(&mut self, text: &str, px: f32, bold: bool) -> f32 {
        self.measure_text_impl(text, px, bold, true)
    }

    fn measure_text_impl(&mut self, text: &str, px: f32, bold: bool, tabular: bool) -> f32 {
        let digit_adv = if tabular {
            Some(self.max_digit_advance(px, bold))
        } else {
            None
        };
        let mut width = 0.0f32;
        for ch in text.chars() {
            if let Some(d_adv) = digit_adv
                && ch.is_ascii_digit()
            {
                width += d_adv;
                continue;
            }
            width += self.get_or_rasterize(ch, px, bold).advance;
        }
        width
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text(
        &mut self,
        pixmap: &mut PixmapMut<'_>,
        x: f32,
        baseline_y: f32,
        text: &str,
        px: f32,
        bold: bool,
        color: [u8; 4],
        max_width: Option<f32>,
    ) {
        self.draw_text_impl(
            pixmap, x, baseline_y, text, px, bold, color, max_width, false,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_tabular(
        &mut self,
        pixmap: &mut PixmapMut<'_>,
        x: f32,
        baseline_y: f32,
        text: &str,
        px: f32,
        bold: bool,
        color: [u8; 4],
        max_width: Option<f32>,
    ) {
        self.draw_text_impl(
            pixmap, x, baseline_y, text, px, bold, color, max_width, true,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text_impl(
        &mut self,
        pixmap: &mut PixmapMut<'_>,
        x: f32,
        baseline_y: f32,
        text: &str,
        px: f32,
        bold: bool,
        color: [u8; 4],
        max_width: Option<f32>,
        tabular: bool,
    ) {
        if color[3] == 0 || text.is_empty() {
            return;
        }

        let display: String;
        let to_draw = if let Some(limit) = max_width {
            if self.measure_text_impl(text, px, bold, tabular) <= limit {
                text
            } else {
                display = self.truncate_with_ellipsis(text, px, bold, limit, tabular);
                &display
            }
        } else {
            text
        };

        let digit_adv = if tabular {
            Some(self.max_digit_advance(px, bold))
        } else {
            None
        };

        let mut cursor_x = x;
        for ch in to_draw.chars() {
            let cell_adv = if let Some(d_adv) = digit_adv
                && ch.is_ascii_digit()
            {
                Some(d_adv)
            } else {
                None
            };

            let glyph = self.get_or_rasterize(ch, px, bold);
            let x_offset = match cell_adv {
                Some(d_adv) => ((d_adv - glyph.advance) * 0.5).max(0.0),
                None => 0.0,
            };
            let gx = (cursor_x + x_offset).round() as i32 + glyph.left;
            let gy = baseline_y.round() as i32 + glyph.top;
            blit_glyph(
                pixmap,
                gx,
                gy,
                glyph.width,
                glyph.height,
                &glyph.alpha,
                color,
            );
            cursor_x += cell_adv.unwrap_or(glyph.advance);
        }
    }

    fn truncate_with_ellipsis(
        &mut self,
        text: &str,
        px: f32,
        bold: bool,
        max_width: f32,
        tabular: bool,
    ) -> String {
        let ellipsis = "\u{2026}";
        let ell_w = self.measure_text(ellipsis, px, bold);
        if ell_w >= max_width {
            return ellipsis.to_string();
        }
        let digit_adv = if tabular {
            Some(self.max_digit_advance(px, bold))
        } else {
            None
        };
        let mut out = String::new();
        let mut used = 0.0f32;
        for ch in text.chars() {
            let adv = if let Some(d_adv) = digit_adv
                && ch.is_ascii_digit()
            {
                d_adv
            } else {
                self.get_or_rasterize(ch, px, bold).advance
            };
            if used + adv + ell_w > max_width {
                break;
            }
            out.push(ch);
            used += adv;
        }
        while out.ends_with(' ') {
            out.pop();
        }
        out.push('\u{2026}');
        out
    }

    fn max_digit_advance(&mut self, px: f32, bold: bool) -> f32 {
        let mut max_adv = 0.0f32;
        for ch in '0'..='9' {
            let adv = self.get_or_rasterize(ch, px, bold).advance;
            if adv > max_adv {
                max_adv = adv;
            }
        }
        max_adv
    }

    fn get_or_rasterize(&mut self, ch: char, px: f32, bold: bool) -> &CachedGlyph {
        let px_clamped = px.clamp(6.0, 200.0);
        let key = GlyphKey {
            bold,
            px_tenths: (px_clamped * 10.0).round() as u16,
            ch,
        };
        if !self.glyphs.contains_key(&key) {
            let glyph = self.rasterize_glyph(ch, px_clamped, bold);
            self.glyphs.insert(key, glyph);
        }
        &self.glyphs[&key]
    }

    fn rasterize_glyph(&self, ch: char, px: f32, bold: bool) -> CachedGlyph {
        let font_opt = if bold {
            self.bold.as_ref().or(self.regular.as_ref())
        } else {
            self.regular.as_ref().or(self.bold.as_ref())
        };

        if let Some(font) = font_opt {
            let scale = PxScale::from(px);
            let scaled = font.as_scaled(scale);
            let glyph_id = font.glyph_id(ch);
            let advance = scaled.h_advance(glyph_id);
            let positioned = glyph_id.with_scale(scale);
            if let Some(outlined) = font.outline_glyph(positioned) {
                let bounds = outlined.px_bounds();
                let width = bounds.width().ceil().max(0.0) as usize;
                let height = bounds.height().ceil().max(0.0) as usize;
                let mut alpha = vec![0u8; width * height];
                outlined.draw(|gx, gy, cov| {
                    let x = gx as usize;
                    let y = gy as usize;
                    if x < width && y < height {
                        alpha[y * width + x] = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
                    }
                });
                return CachedGlyph {
                    width,
                    height,
                    left: bounds.min.x.floor() as i32,
                    top: bounds.min.y.floor() as i32,
                    advance,
                    alpha,
                };
            }
            return CachedGlyph {
                width: 0,
                height: 0,
                left: 0,
                top: 0,
                advance,
                alpha: Vec::new(),
            };
        }

        rasterize_fallback_bitmap(ch, px)
    }
}

fn blit_glyph(
    pixmap: &mut PixmapMut<'_>,
    gx: i32,
    gy: i32,
    gw: usize,
    gh: usize,
    alpha: &[u8],
    color: [u8; 4],
) {
    if gw == 0 || gh == 0 {
        return;
    }
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let data = pixmap.data_mut();

    let src_r = u32::from(color[0]);
    let src_g = u32::from(color[1]);
    let src_b = u32::from(color[2]);
    let src_a = u32::from(color[3]);

    for row in 0..gh {
        let dy = gy + row as i32;
        if dy < 0 || dy >= ph {
            continue;
        }
        for col in 0..gw {
            let dx = gx + col as i32;
            if dx < 0 || dx >= pw {
                continue;
            }
            let cov = u32::from(alpha[row * gw + col]);
            if cov == 0 {
                continue;
            }
            let eff_a = (cov * src_a + 127) / 255;
            if eff_a == 0 {
                continue;
            }
            let idx = ((dy as usize) * (pw as usize) + (dx as usize)) * 4;
            let inv_a = 255 - eff_a;

            let pr = (src_r * eff_a + 127) / 255;
            let pg = (src_g * eff_a + 127) / 255;
            let pb = (src_b * eff_a + 127) / 255;

            data[idx] = (pr + (u32::from(data[idx]) * inv_a + 127) / 255).min(255) as u8;
            data[idx + 1] = (pg + (u32::from(data[idx + 1]) * inv_a + 127) / 255).min(255) as u8;
            data[idx + 2] = (pb + (u32::from(data[idx + 2]) * inv_a + 127) / 255).min(255) as u8;
            data[idx + 3] = (eff_a + (u32::from(data[idx + 3]) * inv_a + 127) / 255).min(255) as u8;
        }
    }
}

fn load_first_font(candidates: &[&str]) -> Option<FontVec> {
    for path in candidates {
        if Path::new(path).is_file()
            && let Ok(bytes) = std::fs::read(path)
            && let Ok(font) = FontVec::try_from_vec(bytes)
        {
            return Some(font);
        }
    }
    None
}

fn regular_font_candidates() -> &'static [&'static str] {
    #[cfg(target_os = "windows")]
    {
        &[
            r"C:\Windows\Fonts\segoeui.ttf",
            r"C:\Windows\Fonts\arial.ttf",
        ]
    }
    #[cfg(not(target_os = "windows"))]
    {
        &[
            "/usr/share/fonts/inter/Inter-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        ]
    }
}

fn bold_font_candidates() -> &'static [&'static str] {
    #[cfg(target_os = "windows")]
    {
        &[
            r"C:\Windows\Fonts\seguisb.ttf",
            r"C:\Windows\Fonts\segoeuib.ttf",
            r"C:\Windows\Fonts\arialbd.ttf",
        ]
    }
    #[cfg(not(target_os = "windows"))]
    {
        &[
            "/usr/share/fonts/inter/Inter-SemiBold.ttf",
            "/usr/share/fonts/inter/Inter-Bold.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/noto/NotoSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        ]
    }
}

/// Minimal 5x7 bitmap fallback so headless environments without system fonts never panic.
fn rasterize_fallback_bitmap(ch: char, px: f32) -> CachedGlyph {
    let scale = (px / 9.0).round().max(1.0) as usize;
    let w = 5 * scale;
    let h = 7 * scale;
    let advance = (6 * scale) as f32;

    if ch == ' ' {
        return CachedGlyph {
            width: 0,
            height: 0,
            left: 0,
            top: 0,
            advance,
            alpha: Vec::new(),
        };
    }

    let rows: [u8; 7] = match ch {
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x0E, 0x11, 0x01, 0x06, 0x01, 0x11, 0x0E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        '%' => [0x19, 0x19, 0x02, 0x04, 0x08, 0x13, 0x13],
        '-' | '\u{2014}' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '.' | '\u{00B7}' => [0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00],
        '\u{2026}' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x15],
        _ => [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F],
    };

    let mut alpha = vec![0u8; w * h];
    for (r_idx, &bits) in rows.iter().enumerate() {
        for c_idx in 0..5 {
            if ((bits >> (4 - c_idx)) & 1) != 0 {
                for sy in 0..scale {
                    for sx in 0..scale {
                        let py = r_idx * scale + sy;
                        let px_i = c_idx * scale + sx;
                        alpha[py * w + px_i] = 255;
                    }
                }
            }
        }
    }

    CachedGlyph {
        width: w,
        height: h,
        left: 0,
        top: -(h as i32),
        advance,
        alpha,
    }
}
