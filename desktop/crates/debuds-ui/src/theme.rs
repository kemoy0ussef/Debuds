use tiny_skia::Color;

#[derive(Debug, Clone, Copy)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

impl Rgba {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self(r, g, b, 255)
    }

    pub const fn with_alpha(self, a: u8) -> Self {
        Self(self.0, self.1, self.2, a)
    }

    pub fn to_color(self) -> Color {
        Color::from_rgba8(self.0, self.1, self.2, self.3)
    }

    pub const fn to_array(self) -> [u8; 4] {
        [self.0, self.1, self.2, self.3]
    }

    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let mix = |a: u8, b: u8| -> u8 {
            (f32::from(a) + (f32::from(b) - f32::from(a)) * t)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Self(
            mix(self.0, other.0),
            mix(self.1, other.1),
            mix(self.2, other.2),
            mix(self.3, other.3),
        )
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg: Rgba,
    pub surface: Rgba,
    pub surface_hover: Rgba,
    pub border: Rgba,
    pub fg: Rgba,
    pub muted: Rgba,
    pub primary: Rgba,
    pub on_primary: Rgba,
    pub track: Rgba,
    pub switch_off: Rgba,
    pub switch_thumb: Rgba,
    pub status_connected: Rgba,
    pub status_charging: Rgba,
    pub status_low: Rgba,
    pub status_disconnected_dot: Rgba,
}

pub const LIGHT: Palette = Palette {
    bg: Rgba::rgb(0xFF, 0xFF, 0xFF),
    surface: Rgba::rgb(0xF4, 0xF4, 0xF5),
    surface_hover: Rgba::rgb(0xE9, 0xE9, 0xEC),
    border: Rgba::rgb(0xE4, 0xE4, 0xE7),
    fg: Rgba::rgb(0x17, 0x17, 0x17),
    muted: Rgba::rgb(0x71, 0x71, 0x7A),
    primary: Rgba::rgb(0x18, 0x18, 0x1B),
    on_primary: Rgba::rgb(0xFA, 0xFA, 0xFA),
    track: Rgba::rgb(0xE4, 0xE4, 0xE7),
    switch_off: Rgba::rgb(0xD4, 0xD4, 0xD8),
    switch_thumb: Rgba::rgb(0xFF, 0xFF, 0xFF),
    status_connected: Rgba::rgb(0x16, 0xA3, 0x4A),
    status_charging: Rgba::rgb(0x25, 0x63, 0xEB),
    status_low: Rgba::rgb(0xDC, 0x26, 0x26),
    status_disconnected_dot: Rgba::rgb(0xA1, 0xA1, 0xAA),
};

pub const DARK: Palette = Palette {
    bg: Rgba::rgb(0x14, 0x14, 0x16),
    surface: Rgba::rgb(0x20, 0x20, 0x24),
    surface_hover: Rgba::rgb(0x2B, 0x2B, 0x31),
    border: Rgba::rgb(0x2E, 0x2E, 0x34),
    fg: Rgba::rgb(0xFA, 0xFA, 0xFA),
    muted: Rgba::rgb(0xA1, 0xA1, 0xAA),
    primary: Rgba::rgb(0xF4, 0xF4, 0xF5),
    on_primary: Rgba::rgb(0x14, 0x14, 0x16),
    track: Rgba::rgb(0x2E, 0x2E, 0x34),
    switch_off: Rgba::rgb(0x3F, 0x3F, 0x46),
    switch_thumb: Rgba::rgb(0x14, 0x14, 0x16),
    status_connected: Rgba::rgb(0x34, 0xD3, 0x99),
    status_charging: Rgba::rgb(0x60, 0xA5, 0xFA),
    status_low: Rgba::rgb(0xF8, 0x71, 0x71),
    status_disconnected_dot: Rgba::rgb(0x71, 0x71, 0x7A),
};

impl Palette {
    pub const fn for_dark(is_dark: bool) -> &'static Self {
        if is_dark { &DARK } else { &LIGHT }
    }
}
