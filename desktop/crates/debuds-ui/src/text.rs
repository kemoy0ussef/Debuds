use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

use ab_glyph::{Font, FontVec, GlyphId, PxScale, ScaleFont};
use tiny_skia::PixmapMut;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    bold: bool,
    px_tenths: u16,
    ch: char,
    subpixel_x: u8,
}

struct CachedGlyph {
    width: usize,
    height: usize,
    left: i32,
    top: i32,
    advance: f32,
    alpha: Vec<u8>,
}

const MAX_CACHED_GLYPHS: usize = 512;

struct SrgbLuts {
    to_linear: [f32; 256],
    to_srgb: [u8; 4096],
}

impl SrgbLuts {
    fn get() -> &'static Self {
        static LUTS: OnceLock<SrgbLuts> = OnceLock::new();
        LUTS.get_or_init(|| {
            let mut to_linear = [0.0f32; 256];
            for (i, slot) in to_linear.iter_mut().enumerate() {
                let c = i as f32 / 255.0;
                *slot = if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                };
            }

            let mut to_srgb = [0u8; 4096];
            for (i, slot) in to_srgb.iter_mut().enumerate() {
                let l = i as f32 / 4095.0;
                let s = if l <= 0.0031308 {
                    l * 12.92
                } else {
                    1.055 * l.powf(1.0 / 2.4) - 0.055
                };
                *slot = (s.clamp(0.0, 1.0) * 255.0).round() as u8;
            }

            Self { to_linear, to_srgb }
        })
    }

    #[inline]
    fn linear_of(&self, srgb: u8) -> f32 {
        self.to_linear[usize::from(srgb)]
    }

    #[inline]
    fn srgb_of(&self, linear: f32) -> u8 {
        let idx = (linear.clamp(0.0, 1.0) * 4095.0).round() as usize;
        self.to_srgb[idx.min(4095)]
    }
}

#[inline]
fn quantize_subpixel_x(x: f32) -> (i32, u8) {
    let floor_x = x.floor();
    let frac = x - floor_x;
    let q = (frac * 4.0).round() as i32;
    if q >= 4 {
        (floor_x as i32 + 1, 0)
    } else {
        (floor_x as i32, q.clamp(0, 3) as u8)
    }
}

#[inline]
fn em_px_to_ab_scale(font: &FontVec, em_px: f32) -> PxScale {
    let upem = font.units_per_em().unwrap_or(0.0);
    if upem > 0.0 {
        let ratio = font.height_unscaled() / upem;
        PxScale::from(em_px * ratio)
    } else {
        PxScale::from(em_px)
    }
}

#[cfg(target_os = "windows")]
mod dwrite_backend {
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::sync::OnceLock;

    use tiny_skia::PixmapMut;
    use windows::Win32::Graphics::DirectWrite::{
        DWRITE_FACTORY_TYPE, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_METRICS,
        DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
        DWRITE_FONT_WEIGHT_REGULAR, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_GLYPH_METRICS,
        DWRITE_GLYPH_OFFSET, DWRITE_GLYPH_RUN, DWRITE_MEASURING_MODE_NATURAL,
        DWRITE_PIXEL_GEOMETRY, DWRITE_PIXEL_GEOMETRY_BGR, DWRITE_PIXEL_GEOMETRY_FLAT,
        DWRITE_PIXEL_GEOMETRY_RGB, DWRITE_RENDERING_MODE_CLEARTYPE_NATURAL_SYMMETRIC,
        DWRITE_TEXTURE_CLEARTYPE_3x1, IDWriteFactory, IDWriteFontCollection, IDWriteFontFace,
        IDWriteFontFace1,
    };
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::core::{BOOL, GUID, HRESULT, Interface, PCWSTR, s, w};

    use super::{mul_div_255, quantize_subpixel_x};

    type DWriteCreateFactoryFn = unsafe extern "system" fn(
        factory_type: DWRITE_FACTORY_TYPE,
        iid: *const GUID,
        factory: *mut *mut c_void,
    ) -> HRESULT;

    fn dwrite_create_factory() -> Option<IDWriteFactory> {
        static CREATE_FN: OnceLock<Option<DWriteCreateFactoryFn>> = OnceLock::new();
        let func = (*CREATE_FN.get_or_init(|| unsafe {
            let hmod = LoadLibraryW(w!("dwrite.dll")).ok()?;
            let proc = GetProcAddress(hmod, s!("DWriteCreateFactory"))?;
            Some(std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                DWriteCreateFactoryFn,
            >(proc))
        }))?;
        let mut raw: *mut c_void = std::ptr::null_mut();
        let hr = unsafe { func(DWRITE_FACTORY_TYPE_SHARED, &IDWriteFactory::IID, &mut raw) };
        if hr.is_err() || raw.is_null() {
            return None;
        }
        Some(unsafe { IDWriteFactory::from_raw(raw) })
    }

    const MAX_CACHED_RUNS: usize = 128;

    struct ClearTypeLuts {
        to_linear: [f32; 256],
        to_srgb: [u8; 4096],
        contrast_k: f32,
        pixel_geometry: DWRITE_PIXEL_GEOMETRY,
    }

    impl ClearTypeLuts {
        fn new(gamma: f32, enhanced_contrast: f32, pixel_geometry: DWRITE_PIXEL_GEOMETRY) -> Self {
            let mut to_linear = [0.0f32; 256];
            for (i, slot) in to_linear.iter_mut().enumerate() {
                *slot = (i as f32 / 255.0).powf(gamma);
            }

            let inv_gamma = 1.0 / gamma;
            let mut to_srgb = [0u8; 4096];
            for (i, slot) in to_srgb.iter_mut().enumerate() {
                let s = (i as f32 / 4095.0).powf(inv_gamma);
                *slot = (s.clamp(0.0, 1.0) * 255.0).round() as u8;
            }

            Self {
                to_linear,
                to_srgb,
                contrast_k: (enhanced_contrast * 0.5).clamp(0.0, 0.75),
                pixel_geometry,
            }
        }

        #[inline]
        fn linear_of(&self, srgb: u8) -> f32 {
            self.to_linear[usize::from(srgb)]
        }

        #[inline]
        fn srgb_of(&self, linear: f32) -> u8 {
            let idx = (linear.clamp(0.0, 1.0) * 4095.0).round() as usize;
            self.to_srgb[idx.min(4095)]
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    struct RunKey {
        text: String,
        px_tenths: u16,
        bold: bool,
        tabular: bool,
        subpixel_x: u8,
    }

    struct CachedRun {
        left: i32,
        top: i32,
        width: usize,
        height: usize,
        rgb_alpha: Vec<u8>,
    }

    struct DwFace {
        face: IDWriteFontFace,
        face1: Option<IDWriteFontFace1>,
        upem: f32,
    }

    pub struct DirectWriteBackend {
        factory: IDWriteFactory,
        regular: DwFace,
        bold: DwFace,
        ct_luts: ClearTypeLuts,
        runs: HashMap<RunKey, CachedRun>,
        digit_advances: HashMap<(bool, u16), f32>,
    }

    impl DirectWriteBackend {
        pub fn try_new() -> Option<Self> {
            unsafe {
                let factory = dwrite_create_factory()?;
                let mut collection: Option<IDWriteFontCollection> = None;
                factory
                    .GetSystemFontCollection(&mut collection, false)
                    .ok()?;
                let collection = collection?;

                let regular = load_face(&collection, DWRITE_FONT_WEIGHT_REGULAR)?;
                let bold = load_face(&collection, DWRITE_FONT_WEIGHT_SEMI_BOLD)
                    .or_else(|| load_face(&collection, DWRITE_FONT_WEIGHT_REGULAR))?;

                let (gamma, enhanced_contrast, pixel_geometry) =
                    match factory.CreateRenderingParams() {
                        Ok(params) => (
                            params.GetGamma().clamp(1.0, 2.2),
                            params.GetEnhancedContrast().clamp(0.0, 1.5),
                            params.GetPixelGeometry(),
                        ),
                        Err(_) => (1.8, 0.5, DWRITE_PIXEL_GEOMETRY_RGB),
                    };
                let ct_luts = ClearTypeLuts::new(gamma, enhanced_contrast, pixel_geometry);

                Some(Self {
                    factory,
                    regular,
                    bold,
                    ct_luts,
                    runs: HashMap::with_capacity(64),
                    digit_advances: HashMap::with_capacity(16),
                })
            }
        }

        pub fn clear_cache(&mut self) {
            self.runs.clear();
            self.digit_advances.clear();
        }

        fn face(&self, bold: bool) -> &DwFace {
            if bold { &self.bold } else { &self.regular }
        }

        fn max_digit_advance(&mut self, em_px: f32, bold: bool) -> Option<f32> {
            let px_clamped = em_px.clamp(6.0, 200.0);
            let key = (bold, (px_clamped * 10.0).round() as u16);
            if let Some(&adv) = self.digit_advances.get(&key) {
                return Some(adv);
            }
            let face = self.face(bold);
            let codepoints: [u32; 10] = [
                '0' as u32, '1' as u32, '2' as u32, '3' as u32, '4' as u32, '5' as u32, '6' as u32,
                '7' as u32, '8' as u32, '9' as u32,
            ];
            let mut indices = [0u16; 10];
            let mut metrics = [DWRITE_GLYPH_METRICS::default(); 10];
            unsafe {
                face.face
                    .GetGlyphIndices(codepoints.as_ptr(), 10, indices.as_mut_ptr())
                    .ok()?;
                if indices.contains(&0) {
                    return None;
                }
                face.face
                    .GetDesignGlyphMetrics(indices.as_ptr(), 10, metrics.as_mut_ptr(), false)
                    .ok()?;
            }
            let scale = px_clamped / face.upem;
            let mut max_adv = 0.0f32;
            for m in &metrics {
                let adv = m.advanceWidth as f32 * scale;
                if adv > max_adv {
                    max_adv = adv;
                }
            }
            self.digit_advances.insert(key, max_adv);
            Some(max_adv)
        }

        fn shape_run(
            &mut self,
            text: &str,
            em_px: f32,
            bold: bool,
            tabular: bool,
        ) -> Option<(Vec<u16>, Vec<f32>, Vec<DWRITE_GLYPH_OFFSET>)> {
            let px_clamped = em_px.clamp(6.0, 200.0);
            let digit_adv = if tabular {
                Some(self.max_digit_advance(px_clamped, bold)?)
            } else {
                None
            };

            let chars: Vec<char> = text.chars().collect();
            if chars.is_empty() {
                return Some((Vec::new(), Vec::new(), Vec::new()));
            }
            let codepoints: Vec<u32> = chars.iter().map(|&c| c as u32).collect();
            let count = codepoints.len();

            let face = self.face(bold);
            let mut indices = vec![0u16; count];
            let mut metrics = vec![DWRITE_GLYPH_METRICS::default(); count];
            unsafe {
                face.face
                    .GetGlyphIndices(codepoints.as_ptr(), count as u32, indices.as_mut_ptr())
                    .ok()?;
                if indices.contains(&0) {
                    return None;
                }
                face.face
                    .GetDesignGlyphMetrics(
                        indices.as_ptr(),
                        count as u32,
                        metrics.as_mut_ptr(),
                        false,
                    )
                    .ok()?;
            }

            let scale = px_clamped / face.upem;
            let kerns: Vec<i32> = if !tabular
                && count > 1
                && let Some(ref f1) = face.face1
            {
                let mut adj = vec![0i32; count];
                let ok = unsafe {
                    f1.GetKerningPairAdjustments(count as u32, indices.as_ptr(), adj.as_mut_ptr())
                        .is_ok()
                };
                if ok { adj } else { vec![0i32; count] }
            } else {
                vec![0i32; count]
            };

            let mut advances = Vec::with_capacity(count);
            let mut offsets = Vec::with_capacity(count);
            for i in 0..count {
                let natural_adv = metrics[i].advanceWidth as f32 * scale;
                if let Some(d_adv) = digit_adv
                    && chars[i].is_ascii_digit()
                {
                    let shift = ((d_adv - natural_adv) * 0.5).max(0.0);
                    advances.push(d_adv);
                    offsets.push(DWRITE_GLYPH_OFFSET {
                        advanceOffset: shift,
                        ascenderOffset: 0.0,
                    });
                } else {
                    let kern_px = if !tabular && i + 1 < count {
                        kerns[i] as f32 * scale
                    } else {
                        0.0
                    };
                    advances.push(natural_adv + kern_px);
                    offsets.push(DWRITE_GLYPH_OFFSET::default());
                }
            }

            Some((indices, advances, offsets))
        }

        pub fn measure_text(
            &mut self,
            text: &str,
            em_px: f32,
            bold: bool,
            tabular: bool,
        ) -> Option<f32> {
            let (_, advances, _) = self.shape_run(text, em_px, bold, tabular)?;
            Some(advances.into_iter().sum())
        }

        #[allow(clippy::too_many_arguments)]
        pub fn draw_text(
            &mut self,
            pixmap: &mut PixmapMut<'_>,
            x: f32,
            baseline_y: f32,
            text: &str,
            em_px: f32,
            bold: bool,
            color: [u8; 4],
            tabular: bool,
        ) -> bool {
            if text.is_empty() || color[3] == 0 {
                return true;
            }
            let px_clamped = em_px.clamp(6.0, 200.0);
            let (int_x, sub_q) = quantize_subpixel_x(x);
            let key = RunKey {
                text: text.to_string(),
                px_tenths: (px_clamped * 10.0).round() as u16,
                bold,
                tabular,
                subpixel_x: sub_q,
            };

            if !self.runs.contains_key(&key) {
                let Some(cached) =
                    self.rasterize_run(text, px_clamped, bold, tabular, f32::from(sub_q) * 0.25)
                else {
                    return false;
                };
                if self.runs.len() >= MAX_CACHED_RUNS {
                    self.runs.clear();
                }
                self.runs.insert(key.clone(), cached);
            }

            let run = &self.runs[&key];
            blit_cleartype_run(
                pixmap,
                int_x + run.left,
                baseline_y.round() as i32 + run.top,
                run.width,
                run.height,
                &run.rgb_alpha,
                color,
                &self.ct_luts,
            );
            true
        }

        fn rasterize_run(
            &mut self,
            text: &str,
            em_px: f32,
            bold: bool,
            tabular: bool,
            subpixel_origin_x: f32,
        ) -> Option<CachedRun> {
            let (indices, advances, offsets) = self.shape_run(text, em_px, bold, tabular)?;
            if indices.is_empty() {
                return Some(CachedRun {
                    left: 0,
                    top: 0,
                    width: 0,
                    height: 0,
                    rgb_alpha: Vec::new(),
                });
            }

            let face = self.face(bold).face.clone();
            let glyph_run = DWRITE_GLYPH_RUN {
                fontFace: std::mem::ManuallyDrop::new(Some(face)),
                fontEmSize: em_px,
                glyphCount: indices.len() as u32,
                glyphIndices: indices.as_ptr(),
                glyphAdvances: advances.as_ptr(),
                glyphOffsets: offsets.as_ptr(),
                isSideways: BOOL(0),
                bidiLevel: 0,
            };

            let analysis = unsafe {
                let res = self.factory.CreateGlyphRunAnalysis(
                    &glyph_run,
                    1.0,
                    None,
                    DWRITE_RENDERING_MODE_CLEARTYPE_NATURAL_SYMMETRIC,
                    DWRITE_MEASURING_MODE_NATURAL,
                    subpixel_origin_x,
                    0.0,
                );
                let mut gr = glyph_run;
                std::mem::ManuallyDrop::drop(&mut gr.fontFace);
                res.ok()?
            };

            let bounds = unsafe {
                analysis
                    .GetAlphaTextureBounds(DWRITE_TEXTURE_CLEARTYPE_3x1)
                    .ok()?
            };
            let w = (bounds.right - bounds.left).max(0) as usize;
            let h = (bounds.bottom - bounds.top).max(0) as usize;
            if w == 0 || h == 0 {
                return Some(CachedRun {
                    left: bounds.left,
                    top: bounds.top,
                    width: 0,
                    height: 0,
                    rgb_alpha: Vec::new(),
                });
            }

            let mut rgb_alpha = vec![0u8; w * h * 3];
            unsafe {
                analysis
                    .CreateAlphaTexture(DWRITE_TEXTURE_CLEARTYPE_3x1, &bounds, &mut rgb_alpha)
                    .ok()?;
            }

            Some(CachedRun {
                left: bounds.left,
                top: bounds.top,
                width: w,
                height: h,
                rgb_alpha,
            })
        }
    }

    unsafe fn load_face(
        collection: &IDWriteFontCollection,
        weight: DWRITE_FONT_WEIGHT,
    ) -> Option<DwFace> {
        let candidates: [PCWSTR; 2] = [w!("Segoe UI Variable Text"), w!("Segoe UI")];
        for name in candidates {
            let mut idx = 0u32;
            let mut exists = BOOL(0);
            if unsafe { collection.FindFamilyName(name, &mut idx, &mut exists) }.is_ok()
                && exists.as_bool()
                && let Ok(family) = unsafe { collection.GetFontFamily(idx) }
                && let Ok(font) = unsafe {
                    family.GetFirstMatchingFont(
                        weight,
                        DWRITE_FONT_STRETCH_NORMAL,
                        DWRITE_FONT_STYLE_NORMAL,
                    )
                }
                && let Ok(face) = unsafe { font.CreateFontFace() }
            {
                let mut metrics = DWRITE_FONT_METRICS::default();
                unsafe {
                    face.GetMetrics(&mut metrics);
                }
                if metrics.designUnitsPerEm == 0 {
                    continue;
                }
                let face1 = face.cast::<IDWriteFontFace1>().ok();
                return Some(DwFace {
                    face,
                    face1,
                    upem: f32::from(metrics.designUnitsPerEm),
                });
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn blit_cleartype_run(
        pixmap: &mut PixmapMut<'_>,
        gx: i32,
        gy: i32,
        gw: usize,
        gh: usize,
        rgb_alpha: &[u8],
        color: [u8; 4],
        luts: &ClearTypeLuts,
    ) {
        if gw == 0 || gh == 0 {
            return;
        }
        let pw = pixmap.width() as i32;
        let ph = pixmap.height() as i32;
        let data = pixmap.data_mut();

        let src_r_lin = luts.linear_of(color[0]);
        let src_g_lin = luts.linear_of(color[1]);
        let src_b_lin = luts.linear_of(color[2]);
        let src_r = u32::from(color[0]);
        let src_g = u32::from(color[1]);
        let src_b = u32::from(color[2]);
        let src_a = u32::from(color[3]);
        let src_a_norm = f32::from(color[3]) / 255.0;
        let k = luts.contrast_k;
        let geom = luts.pixel_geometry;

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
                let cov_idx = (row * gw + col) * 3;
                let raw_r = rgb_alpha[cov_idx];
                let raw_g = rgb_alpha[cov_idx + 1];
                let raw_b = rgb_alpha[cov_idx + 2];
                if raw_r == 0 && raw_g == 0 && raw_b == 0 {
                    continue;
                }

                let (cr, cg, cb) = if geom == DWRITE_PIXEL_GEOMETRY_BGR {
                    (raw_b, raw_g, raw_r)
                } else if geom == DWRITE_PIXEL_GEOMETRY_FLAT {
                    let avg =
                        ((u32::from(raw_r) + u32::from(raw_g) + u32::from(raw_b) + 1) / 3) as u8;
                    (avg, avg, avg)
                } else {
                    (raw_r, raw_g, raw_b)
                };

                let idx = ((dy as usize) * (pw as usize) + (dx as usize)) * 4;
                if data[idx + 3] == 255 {
                    let enhance = |c: u8| -> f32 {
                        let a = f32::from(c) / 255.0;
                        let a_adj = (a + k * a * (1.0 - a)).clamp(0.0, 1.0);
                        a_adj * src_a_norm
                    };
                    let ar = enhance(cr);
                    let ag = enhance(cg);
                    let ab = enhance(cb);

                    let out_r = src_r_lin * ar + luts.linear_of(data[idx]) * (1.0 - ar);
                    let out_g = src_g_lin * ag + luts.linear_of(data[idx + 1]) * (1.0 - ag);
                    let out_b = src_b_lin * ab + luts.linear_of(data[idx + 2]) * (1.0 - ab);

                    data[idx] = luts.srgb_of(out_r);
                    data[idx + 1] = luts.srgb_of(out_g);
                    data[idx + 2] = luts.srgb_of(out_b);
                } else {
                    let avg_cov = (u32::from(cr) + u32::from(cg) + u32::from(cb) + 1) / 3;
                    let eff_a = mul_div_255(avg_cov, src_a);
                    if eff_a == 0 {
                        continue;
                    }
                    let inv_a = 255 - eff_a;
                    let pr = mul_div_255(src_r, eff_a);
                    let pg = mul_div_255(src_g, eff_a);
                    let pb = mul_div_255(src_b, eff_a);

                    data[idx] = (pr + mul_div_255(u32::from(data[idx]), inv_a)).min(255) as u8;
                    data[idx + 1] =
                        (pg + mul_div_255(u32::from(data[idx + 1]), inv_a)).min(255) as u8;
                    data[idx + 2] =
                        (pb + mul_div_255(u32::from(data[idx + 2]), inv_a)).min(255) as u8;
                    data[idx + 3] =
                        (eff_a + mul_div_255(u32::from(data[idx + 3]), inv_a)).min(255) as u8;
                }
            }
        }
    }
}

pub struct FontCache {
    #[cfg(target_os = "windows")]
    dwrite: Option<dwrite_backend::DirectWriteBackend>,
    regular: Option<FontVec>,
    bold: Option<FontVec>,
    #[cfg(target_os = "windows")]
    ab_fonts_loaded: bool,
    glyphs: HashMap<GlyphKey, CachedGlyph>,
    digit_advances: HashMap<(bool, u16), f32>,
}

impl FontCache {
    pub fn load_system() -> Self {
        #[cfg(target_os = "windows")]
        {
            let dwrite = dwrite_backend::DirectWriteBackend::try_new();
            let (regular, bold, ab_fonts_loaded) = if dwrite.is_some() {
                (None, None, false)
            } else {
                (load_system_font(false), load_system_font(true), true)
            };
            Self {
                dwrite,
                regular,
                bold,
                ab_fonts_loaded,
                glyphs: HashMap::with_capacity(256),
                digit_advances: HashMap::with_capacity(16),
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let regular = load_system_font(false);
            let bold = load_system_font(true);
            Self {
                regular,
                bold,
                glyphs: HashMap::with_capacity(256),
                digit_advances: HashMap::with_capacity(16),
            }
        }
    }

    #[cfg(target_os = "windows")]
    fn ensure_ab_fonts_loaded(&mut self) {
        if !self.ab_fonts_loaded {
            self.regular = load_system_font(false);
            self.bold = load_system_font(true);
            self.ab_fonts_loaded = true;
        }
    }

    pub fn clear_glyphs(&mut self) {
        #[cfg(target_os = "windows")]
        if let Some(ref mut dw) = self.dwrite {
            dw.clear_cache();
        }
        self.glyphs.clear();
        self.digit_advances.clear();
    }

    pub fn measure_text(&mut self, text: &str, px: f32, bold: bool) -> f32 {
        self.measure_text_impl(text, px, bold, false)
    }

    pub fn measure_text_tabular(&mut self, text: &str, px: f32, bold: bool) -> f32 {
        self.measure_text_impl(text, px, bold, true)
    }

    fn measure_text_impl(&mut self, text: &str, px: f32, bold: bool, tabular: bool) -> f32 {
        #[cfg(target_os = "windows")]
        if let Some(ref mut dw) = self.dwrite
            && let Some(w) = dw.measure_text(text, px, bold, tabular)
        {
            return w;
        }
        self.measure_text_ab_glyph(text, px, bold, tabular)
    }

    fn measure_text_ab_glyph(&mut self, text: &str, px: f32, bold: bool, tabular: bool) -> f32 {
        #[cfg(target_os = "windows")]
        self.ensure_ab_fonts_loaded();
        let px_clamped = px.clamp(6.0, 200.0);
        let digit_adv = if tabular {
            Some(self.max_digit_advance(px_clamped, bold))
        } else {
            None
        };
        let mut width = 0.0f32;
        let mut prev_glyph_id: Option<GlyphId> = None;
        for ch in text.chars() {
            if let Some(d_adv) = digit_adv
                && ch.is_ascii_digit()
            {
                width += d_adv;
                prev_glyph_id = None;
                continue;
            }
            if !tabular {
                let (kern, cur_id) = self.kern_between(prev_glyph_id, ch, px_clamped, bold);
                width += kern;
                prev_glyph_id = cur_id;
            }
            width += self.get_or_rasterize(ch, px_clamped, bold, 0).advance;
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

        #[cfg(target_os = "windows")]
        if let Some(ref mut dw) = self.dwrite
            && dw.draw_text(pixmap, x, baseline_y, to_draw, px, bold, color, tabular)
        {
            return;
        }

        self.draw_text_ab_glyph(pixmap, x, baseline_y, to_draw, px, bold, color, tabular);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text_ab_glyph(
        &mut self,
        pixmap: &mut PixmapMut<'_>,
        x: f32,
        baseline_y: f32,
        to_draw: &str,
        px: f32,
        bold: bool,
        color: [u8; 4],
        tabular: bool,
    ) {
        #[cfg(target_os = "windows")]
        self.ensure_ab_fonts_loaded();
        let px_clamped = px.clamp(6.0, 200.0);
        let digit_adv = if tabular {
            Some(self.max_digit_advance(px_clamped, bold))
        } else {
            None
        };

        let mut cursor_x = x;
        let mut prev_glyph_id: Option<GlyphId> = None;
        for ch in to_draw.chars() {
            let cell_adv = if let Some(d_adv) = digit_adv
                && ch.is_ascii_digit()
            {
                prev_glyph_id = None;
                Some(d_adv)
            } else {
                if !tabular {
                    let (kern, cur_id) = self.kern_between(prev_glyph_id, ch, px_clamped, bold);
                    cursor_x += kern;
                    prev_glyph_id = cur_id;
                }
                None
            };

            let x_offset = match cell_adv {
                Some(d_adv) => {
                    let adv = self.get_or_rasterize(ch, px_clamped, bold, 0).advance;
                    ((d_adv - adv) * 0.5).max(0.0)
                }
                None => 0.0,
            };
            let draw_x = cursor_x + x_offset;
            let (int_x, sub_q) = quantize_subpixel_x(draw_x);
            let glyph = self.get_or_rasterize(ch, px_clamped, bold, sub_q);
            let gx = int_x + glyph.left;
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

    fn kern_between(
        &self,
        prev: Option<GlyphId>,
        ch: char,
        px: f32,
        bold: bool,
    ) -> (f32, Option<GlyphId>) {
        let font_opt = if bold {
            self.bold.as_ref().or(self.regular.as_ref())
        } else {
            self.regular.as_ref().or(self.bold.as_ref())
        };
        let Some(font) = font_opt else {
            return (0.0, None);
        };
        let cur_id = font.glyph_id(ch);
        let kern = if let Some(prev_id) = prev {
            let scaled = font.as_scaled(em_px_to_ab_scale(font, px));
            scaled.kern(prev_id, cur_id)
        } else {
            0.0
        };
        (kern, Some(cur_id))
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
        let mut out = String::new();
        for ch in text.chars() {
            let mut candidate = out.clone();
            candidate.push(ch);
            if self.measure_text_impl(&candidate, px, bold, tabular) + ell_w > max_width {
                break;
            }
            out = candidate;
        }
        while out.ends_with(' ') {
            out.pop();
        }
        out.push('\u{2026}');
        out
    }

    fn max_digit_advance(&mut self, px: f32, bold: bool) -> f32 {
        let px_clamped = px.clamp(6.0, 200.0);
        let key = (bold, (px_clamped * 10.0).round() as u16);
        if let Some(&adv) = self.digit_advances.get(&key) {
            return adv;
        }
        let mut max_adv = 0.0f32;
        for ch in '0'..='9' {
            let adv = self.get_or_rasterize(ch, px_clamped, bold, 0).advance;
            if adv > max_adv {
                max_adv = adv;
            }
        }
        self.digit_advances.insert(key, max_adv);
        max_adv
    }

    fn get_or_rasterize(&mut self, ch: char, px: f32, bold: bool, subpixel_x: u8) -> &CachedGlyph {
        let px_clamped = px.clamp(6.0, 200.0);
        let key = GlyphKey {
            bold,
            px_tenths: (px_clamped * 10.0).round() as u16,
            ch,
            subpixel_x: subpixel_x & 3,
        };
        if !self.glyphs.contains_key(&key) {
            if self.glyphs.len() >= MAX_CACHED_GLYPHS {
                self.glyphs.clear();
            }
            let glyph = self.rasterize_glyph(ch, px_clamped, bold, key.subpixel_x);
            self.glyphs.insert(key, glyph);
        }
        &self.glyphs[&key]
    }

    fn rasterize_glyph(&self, ch: char, px: f32, bold: bool, subpixel_x: u8) -> CachedGlyph {
        let font_opt = if bold {
            self.bold.as_ref().or(self.regular.as_ref())
        } else {
            self.regular.as_ref().or(self.bold.as_ref())
        };

        if let Some(font) = font_opt {
            let scale = em_px_to_ab_scale(font, px);
            let scaled = font.as_scaled(scale);
            let glyph_id = font.glyph_id(ch);
            let advance = scaled.h_advance(glyph_id);
            let phase = f32::from(subpixel_x) * 0.25;
            let positioned = glyph_id.with_scale_and_position(scale, ab_glyph::point(phase, 0.0));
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

#[inline]
fn mul_div_255(a: u32, b: u32) -> u32 {
    let t = a * b + 128;
    (t + (t >> 8)) >> 8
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
    let luts = SrgbLuts::get();

    let src_r_lin = luts.linear_of(color[0]);
    let src_g_lin = luts.linear_of(color[1]);
    let src_b_lin = luts.linear_of(color[2]);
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
            let eff_a = mul_div_255(cov, src_a);
            if eff_a == 0 {
                continue;
            }
            let idx = ((dy as usize) * (pw as usize) + (dx as usize)) * 4;
            if data[idx + 3] == 255 {
                let a = eff_a as f32 / 255.0;
                let inv = 1.0 - a;
                let out_r = src_r_lin * a + luts.linear_of(data[idx]) * inv;
                let out_g = src_g_lin * a + luts.linear_of(data[idx + 1]) * inv;
                let out_b = src_b_lin * a + luts.linear_of(data[idx + 2]) * inv;
                data[idx] = luts.srgb_of(out_r);
                data[idx + 1] = luts.srgb_of(out_g);
                data[idx + 2] = luts.srgb_of(out_b);
            } else {
                let inv_a = 255 - eff_a;
                let pr = mul_div_255(src_r, eff_a);
                let pg = mul_div_255(src_g, eff_a);
                let pb = mul_div_255(src_b, eff_a);

                data[idx] = (pr + mul_div_255(u32::from(data[idx]), inv_a)).min(255) as u8;
                data[idx + 1] = (pg + mul_div_255(u32::from(data[idx + 1]), inv_a)).min(255) as u8;
                data[idx + 2] = (pb + mul_div_255(u32::from(data[idx + 2]), inv_a)).min(255) as u8;
                data[idx + 3] =
                    (eff_a + mul_div_255(u32::from(data[idx + 3]), inv_a)).min(255) as u8;
            }
        }
    }
}

fn load_system_font(bold: bool) -> Option<FontVec> {
    #[cfg(not(target_os = "windows"))]
    {
        let query = if bold {
            "sans-serif:weight=semibold"
        } else {
            "sans-serif"
        };
        if let Some(font) = load_font_via_fc_match(query) {
            return Some(font);
        }
    }
    let candidates = if bold {
        bold_font_candidates()
    } else {
        regular_font_candidates()
    };
    load_first_font(candidates)
}

#[cfg(not(target_os = "windows"))]
fn load_font_via_fc_match(pattern: &str) -> Option<FontVec> {
    let output = std::process::Command::new("fc-match")
        .args(["-f", "%{file}", pattern])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let path = String::from_utf8(output.stdout).ok()?;
    let trimmed = path.trim();
    if trimmed.is_empty() || !Path::new(trimmed).is_file() {
        return None;
    }
    let bytes = std::fs::read(trimmed).ok()?;
    FontVec::try_from_vec(bytes).ok()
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
            "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
            "/usr/share/fonts/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/google-noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/liberation-sans/LiberationSans-Regular.ttf",
            "/usr/share/fonts/gnu-free/FreeSans.ttf",
            "/run/current-system/sw/share/X11/fonts/DejaVuSans.ttf",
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
            "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/noto/NotoSans-Bold.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
            "/usr/share/fonts/google-noto/NotoSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
            "/usr/share/fonts/liberation-sans/LiberationSans-Bold.ttf",
            "/usr/share/fonts/gnu-free/FreeSansBold.ttf",
            "/run/current-system/sw/share/X11/fonts/DejaVuSans-Bold.ttf",
        ]
    }
}

const MISSING_GLYPH_ROWS: [u8; 7] = [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F];

fn fallback_bitmap_rows(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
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
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '%' => [0x19, 0x19, 0x02, 0x04, 0x08, 0x13, 0x13],
        '-' | '\u{2014}' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        '\u{00B7}' => [0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00],
        ':' => [0x00, 0x04, 0x04, 0x00, 0x04, 0x04, 0x00],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x04, 0x04, 0x08],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        '?' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x00, 0x04],
        '/' => [0x01, 0x01, 0x02, 0x04, 0x08, 0x10, 0x10],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '\'' => [0x04, 0x04, 0x08, 0x00, 0x00, 0x00, 0x00],
        '\u{2026}' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x15],
        _ => MISSING_GLYPH_ROWS,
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

    let rows = fallback_bitmap_rows(ch);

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_bitmap_covers_all_ascii_letters_and_digits() {
        for ch in ('A'..='Z').chain('a'..='z').chain('0'..='9') {
            assert_ne!(
                fallback_bitmap_rows(ch),
                MISSING_GLYPH_ROWS,
                "character '{ch}' fell back to missing-glyph box"
            );
        }
    }

    #[test]
    fn fast_mul_div_255_is_exact_for_all_byte_pairs() {
        for a in 0..=255u32 {
            for b in 0..=255u32 {
                assert_eq!(mul_div_255(a, b), (a * b + 127) / 255);
            }
        }
    }

    #[test]
    fn srgb_luts_roundtrip_all_byte_values() {
        let luts = SrgbLuts::get();
        for v in 0..=255u8 {
            let back = luts.srgb_of(luts.linear_of(v));
            assert!(
                (i16::from(back) - i16::from(v)).abs() <= 1,
                "sRGB LUT roundtrip drifted for {v}: got {back}"
            );
        }
    }

    #[test]
    fn subpixel_quantization_wraps_cleanly() {
        assert_eq!(quantize_subpixel_x(10.0), (10, 0));
        assert_eq!(quantize_subpixel_x(10.24), (10, 1));
        assert_eq!(quantize_subpixel_x(10.50), (10, 2));
        assert_eq!(quantize_subpixel_x(10.74), (10, 3));
        assert_eq!(quantize_subpixel_x(10.95), (11, 0));
    }
}
