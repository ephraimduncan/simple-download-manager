//! Haul color tokens, the SF Pro type scale, and elevation for controls, buttons and dialogs.

use std::sync::LazyLock;

use rune::{Color, El, Shadow};

/// Decodes an 8-bit sRGB channel into linear light (IEC 61966-2-1), matching `rune_core::color::hex`.
fn srgb_to_linear(u: u8) -> f32 {
    let s = u as f32 / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

/// Converts CSS sRGB `#rrggbbaa` bytes into Rune's linear sRGB `Color` with straight alpha.
pub fn srgba(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color {
        r: srgb_to_linear(r),
        g: srgb_to_linear(g),
        b: srgb_to_linear(b),
        a: a as f32 / 255.0,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color,
    pub side: Color,
    pub ink: Color,
    pub muted: Color,
    pub faint: Color,
    pub line: Color,
    pub hover: Color,
    pub selected: Color,
    pub track: Color,
    pub accent: Color,
    pub accent_fill: Color,
    pub accent_soft: Color,
    pub danger: Color,
    pub on_accent: Color,
    pub scrim: Color,
    pub control_bg: Color,
    pub raised: Color,
    pub switch_off: Color,
    pub check_ring: Color,
    pub panel_ring: Color,
    pub control_ring: Color,
    pub control_drop: Color,
    pub primary_inset: Color,
    pub primary_ring: Color,
    pub primary_drop: Color,
    pub dialog_ring: Color,
    pub dialog_drop_sm: Color,
    pub dialog_drop_lg: Color,
}

// Warm paper neutrals with a clay accent. Errors use crimson, kept apart from the clay hue.
static LIGHT_PALETTE: LazyLock<Palette> = LazyLock::new(|| Palette {
    dark: false,
    bg: srgba(0xFD, 0xFC, 0xFA, 0xFF),
    side: srgba(0xF4, 0xF2, 0xEE, 0xFF),
    ink: srgba(0x1C, 0x1A, 0x17, 0xFF),
    muted: srgba(0x68, 0x62, 0x5A, 0xFF),
    // Icons and placeholders only; text uses muted.
    faint: srgba(0x8C, 0x85, 0x7B, 0xFF),
    line: srgba(0x1C, 0x1A, 0x17, 0x1A),
    hover: srgba(0x1C, 0x1A, 0x17, 0x0A),
    selected: srgba(0x1C, 0x1A, 0x17, 0x12),
    track: srgba(0x1C, 0x1A, 0x17, 0x14),
    accent: srgba(0xA4, 0x4C, 0x26, 0xFF),
    accent_fill: srgba(0xA4, 0x4C, 0x26, 0xFF),
    accent_soft: srgba(0xA4, 0x4C, 0x26, 0x1F),
    danger: srgba(0xB8, 0x18, 0x2F, 0xFF),
    on_accent: srgba(0xFF, 0xFF, 0xFF, 0xFF),
    scrim: srgba(0x1C, 0x1A, 0x17, 0x2E),
    control_bg: srgba(0xFF, 0xFF, 0xFF, 0xFF),
    raised: srgba(0xFF, 0xFF, 0xFF, 0xFF),
    switch_off: srgba(0x1C, 0x1A, 0x17, 0x38),
    check_ring: srgba(0x1C, 0x1A, 0x17, 0x73),
    panel_ring: srgba(0x1C, 0x1A, 0x17, 0x0F),
    control_ring: srgba(0x1C, 0x1A, 0x17, 0x24),
    control_drop: srgba(0x1C, 0x1A, 0x17, 0x0F),
    primary_inset: srgba(0xFF, 0xFF, 0xFF, 0x29),
    primary_ring: srgba(0x8A, 0x3F, 0x1F, 0xFF),
    primary_drop: srgba(0x1C, 0x1A, 0x17, 0x33),
    dialog_ring: srgba(0x1C, 0x1A, 0x17, 0x1A),
    dialog_drop_sm: srgba(0x1C, 0x1A, 0x17, 0x14),
    dialog_drop_lg: srgba(0x1C, 0x1A, 0x17, 0x38),
});

static DARK_PALETTE: LazyLock<Palette> = LazyLock::new(|| Palette {
    dark: true,
    bg: srgba(0x15, 0x13, 0x11, 0xFF),
    side: srgba(0x1D, 0x1B, 0x18, 0xFF),
    ink: srgba(0xF2, 0xEF, 0xEA, 0xFF),
    muted: srgba(0xAB, 0xA4, 0x9A, 0xFF),
    // Icons and placeholders only; text uses muted.
    faint: srgba(0x8F, 0x88, 0x7E, 0xFF),
    line: srgba(0xF2, 0xEF, 0xEA, 0x1A),
    hover: srgba(0xF2, 0xEF, 0xEA, 0x0D),
    selected: srgba(0xF2, 0xEF, 0xEA, 0x14),
    track: srgba(0xF2, 0xEF, 0xEA, 0x17),
    accent: srgba(0xE5, 0x8A, 0x62, 0xFF),
    // Deeper than accent, so white text and the switch knob read on it.
    accent_fill: srgba(0xA4, 0x4C, 0x26, 0xFF),
    accent_soft: srgba(0xE5, 0x8A, 0x62, 0x26),
    danger: srgba(0xF2, 0x6B, 0x7A, 0xFF),
    on_accent: srgba(0xFF, 0xFF, 0xFF, 0xFF),
    scrim: srgba(0x00, 0x00, 0x00, 0x80),
    control_bg: srgba(0x2C, 0x29, 0x25, 0xFF),
    raised: srgba(0x23, 0x20, 0x1C, 0xFF),
    switch_off: srgba(0xF2, 0xEF, 0xEA, 0x2E),
    check_ring: srgba(0xF2, 0xEF, 0xEA, 0x66),
    panel_ring: srgba(0xF2, 0xEF, 0xEA, 0x12),
    control_ring: srgba(0xF2, 0xEF, 0xEA, 0x24),
    control_drop: srgba(0x00, 0x00, 0x00, 0x4D),
    primary_inset: srgba(0xFF, 0xFF, 0xFF, 0x2E),
    primary_ring: srgba(0xB9, 0x5A, 0x30, 0xFF),
    primary_drop: Color::TRANSPARENT,
    dialog_ring: srgba(0xF2, 0xEF, 0xEA, 0x1F),
    dialog_drop_sm: Color::TRANSPARENT,
    dialog_drop_lg: srgba(0x00, 0x00, 0x00, 0xB3),
});

impl Palette {
    pub fn of(dark: bool) -> Self {
        if dark { *DARK_PALETTE } else { *LIGHT_PALETTE }
    }
}

/// SF Pro type scale. Rune applies SF's own optical tracking per size, so none is added here.
/// `*_NUM` styles turn on tabular figures for numbers that line up or update in place.
pub mod ty {
    use rune::TextStyle;

    pub const TITLE: TextStyle = TextStyle::new(15.0, 600.0).lh(20.0);
    pub const BODY: TextStyle = TextStyle::new(13.0, 400.0).lh(18.0);
    pub const BODY_MED: TextStyle = TextStyle::new(13.0, 500.0).lh(18.0);
    pub const BODY_SEMI: TextStyle = TextStyle::new(13.0, 600.0).lh(18.0);
    pub const NUM: TextStyle = BODY.features("'tnum' 1");
    pub const NUM_SEMI: TextStyle = BODY_SEMI.features("'tnum' 1");
    pub const META: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);
    pub const META_MED: TextStyle = TextStyle::new(12.0, 500.0).lh(16.0);
    pub const META_SEMI: TextStyle = TextStyle::new(12.0, 600.0).lh(16.0);
    pub const META_NUM: TextStyle = META.features("'tnum' 1");
    pub const LABEL: TextStyle = TextStyle::new(11.0, 400.0).lh(14.0);
    pub const LABEL_MED: TextStyle = TextStyle::new(11.0, 500.0).lh(14.0);
    pub const LABEL_SEMI: TextStyle = TextStyle::new(11.0, 600.0).lh(14.0);
    pub const LABEL_NUM: TextStyle = LABEL.features("'tnum' 1");
}

pub fn apply_control_elevation(e: El, p: Palette) -> El {
    e.fill(p.control_bg)
        .border(0.5, p.control_ring)
        .box_shadow(Shadow {
            x: 0.0,
            y: 1.0,
            blur: if p.dark { 1.0 } else { 1.5 },
            spread: 0.0,
            color: p.control_drop,
            inset: false,
        })
}

pub fn apply_primary_elevation(e: El, p: Palette) -> El {
    let e = e
        .fill(p.accent_fill)
        .border(0.5, p.primary_ring)
        .box_shadow(Shadow {
            x: 0.0,
            y: 1.0,
            blur: 0.0,
            spread: 0.0,
            color: p.primary_inset,
            inset: true,
        });
    if p.dark {
        e
    } else {
        e.box_shadow(Shadow {
            x: 0.0,
            y: 1.0,
            blur: 2.0,
            spread: 0.0,
            color: p.primary_drop,
            inset: false,
        })
    }
}

pub fn apply_dialog_elevation(e: El, p: Palette) -> El {
    let e = e
        .fill(p.raised)
        .border(0.5, p.dialog_ring)
        .box_shadow(Shadow {
            x: 0.0,
            y: 24.0,
            blur: 48.0,
            spread: -12.0,
            color: p.dialog_drop_lg,
            inset: false,
        });
    if p.dark {
        e
    } else {
        e.box_shadow(Shadow {
            x: 0.0,
            y: 4.0,
            blur: 10.0,
            spread: -4.0,
            color: p.dialog_drop_sm,
            inset: false,
        })
    }
}
