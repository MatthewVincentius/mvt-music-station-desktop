use gpui::{rgba, Rgba};

#[derive(Clone, Copy, Debug)]
pub struct ThemePalette {
    pub id: &'static str,
    pub name: &'static str,
    pub is_gradient: bool,
    pub c1: u32,
    pub c2: u32,
    pub c3: u32,
}

pub const GRADIENT_PALETTES: [ThemePalette; 16] = [
    ThemePalette {
        id: "grad_neon_mvt",
        name: "Neon MVT",
        is_gradient: true,
        c1: 0xf03098,
        c2: 0x9040c0,
        c3: 0x30c0e0,
    },
    ThemePalette {
        id: "grad_sunset",
        name: "Sunset Fire",
        is_gradient: true,
        c1: 0xff512f,
        c2: 0xdd2476,
        c3: 0xffb347,
    },
    ThemePalette {
        id: "grad_aurora",
        name: "Aurora Borealis",
        is_gradient: true,
        c1: 0x00f5a0,
        c2: 0x00d9f5,
        c3: 0x7c3aed,
    },
    ThemePalette {
        id: "grad_solar_gold",
        name: "Solar Gold",
        is_gradient: true,
        c1: 0xf7971e,
        c2: 0xffd200,
        c3: 0xff6a00,
    },
    ThemePalette {
        id: "grad_deep_ocean",
        name: "Deep Ocean",
        is_gradient: true,
        c1: 0x0072ff,
        c2: 0x00c6ff,
        c3: 0x0f766e,
    },
    ThemePalette {
        id: "grad_matcha_cream",
        name: "Matcha Mint",
        is_gradient: true,
        c1: 0x84cc16,
        c2: 0x10b981,
        c3: 0x065f46,
    },
    ThemePalette {
        id: "grad_sakura",
        name: "Sakura Blossom",
        is_gradient: true,
        c1: 0xff9a9e,
        c2: 0xfad0c4,
        c3: 0xf472b6,
    },
    ThemePalette {
        id: "grad_crimson_eclipse",
        name: "Crimson Eclipse",
        is_gradient: true,
        c1: 0xdc2626,
        c2: 0x7f1d1d,
        c3: 0xf97316,
    },
    ThemePalette {
        id: "grad_cyber_lime",
        name: "Cyber Lime",
        is_gradient: true,
        c1: 0xa3e635,
        c2: 0x22d3ee,
        c3: 0x3b82f6,
    },
    ThemePalette {
        id: "grad_royal_velvet",
        name: "Royal Velvet",
        is_gradient: true,
        c1: 0x4c1d95,
        c2: 0x9333ea,
        c3: 0xeab308,
    },
    ThemePalette {
        id: "grad_nordic_ice",
        name: "Nordic Ice",
        is_gradient: true,
        c1: 0xe0f2fe,
        c2: 0x7dd3fc,
        c3: 0x6366f1,
    },
    ThemePalette {
        id: "grad_coffee_bronze",
        name: "Coffee Bronze",
        is_gradient: true,
        c1: 0xd97706,
        c2: 0x78350f,
        c3: 0xfcd34d,
    },
    ThemePalette {
        id: "grad_synthwave",
        name: "Synthwave 84",
        is_gradient: true,
        c1: 0xff00cc,
        c2: 0x333399,
        c3: 0x00ffff,
    },
    ThemePalette {
        id: "grad_coral_reef",
        name: "Coral Reef",
        is_gradient: true,
        c1: 0xfb7185,
        c2: 0xf59e0b,
        c3: 0x14b8a6,
    },
    ThemePalette {
        id: "grad_graphite_pearl",
        name: "Graphite Pearl",
        is_gradient: true,
        c1: 0x94a3b8,
        c2: 0xe2e8f0,
        c3: 0x475569,
    },
    ThemePalette {
        id: "grad_forest_ember",
        name: "Forest Ember",
        is_gradient: true,
        c1: 0x15803d,
        c2: 0xca8a04,
        c3: 0xb91c1c,
    },
];

pub const SOLID_PALETTES: [ThemePalette; 16] = [
    ThemePalette {
        id: "solid_magenta",
        name: "Magenta",
        is_gradient: false,
        c1: 0xf03098,
        c2: 0xf03098,
        c3: 0xf03098,
    },
    ThemePalette {
        id: "solid_crimson",
        name: "Crimson Red",
        is_gradient: false,
        c1: 0xef4444,
        c2: 0xef4444,
        c3: 0xef4444,
    },
    ThemePalette {
        id: "solid_orange",
        name: "Tangerine",
        is_gradient: false,
        c1: 0xf97316,
        c2: 0xf97316,
        c3: 0xf97316,
    },
    ThemePalette {
        id: "solid_amber",
        name: "Amber Gold",
        is_gradient: false,
        c1: 0xf59e0b,
        c2: 0xf59e0b,
        c3: 0xf59e0b,
    },
    ThemePalette {
        id: "solid_yellow",
        name: "Sunbeam Yellow",
        is_gradient: false,
        c1: 0xfacc15,
        c2: 0xfacc15,
        c3: 0xfacc15,
    },
    ThemePalette {
        id: "solid_lime",
        name: "Acid Lime",
        is_gradient: false,
        c1: 0x84cc16,
        c2: 0x84cc16,
        c3: 0x84cc16,
    },
    ThemePalette {
        id: "solid_emerald",
        name: "Emerald Green",
        is_gradient: false,
        c1: 0x10b981,
        c2: 0x10b981,
        c3: 0x10b981,
    },
    ThemePalette {
        id: "solid_teal",
        name: "Deep Teal",
        is_gradient: false,
        c1: 0x14b8a6,
        c2: 0x14b8a6,
        c3: 0x14b8a6,
    },
    ThemePalette {
        id: "solid_cyan",
        name: "Electric Cyan",
        is_gradient: false,
        c1: 0x06b6d4,
        c2: 0x06b6d4,
        c3: 0x06b6d4,
    },
    ThemePalette {
        id: "solid_blue",
        name: "Cobalt Blue",
        is_gradient: false,
        c1: 0x3b82f6,
        c2: 0x3b82f6,
        c3: 0x3b82f6,
    },
    ThemePalette {
        id: "solid_indigo",
        name: "Indigo",
        is_gradient: false,
        c1: 0x6366f1,
        c2: 0x6366f1,
        c3: 0x6366f1,
    },
    ThemePalette {
        id: "solid_violet",
        name: "Royal Violet",
        is_gradient: false,
        c1: 0x8b5cf6,
        c2: 0x8b5cf6,
        c3: 0x8b5cf6,
    },
    ThemePalette {
        id: "solid_rose",
        name: "Coral Rose",
        is_gradient: false,
        c1: 0xf43f5e,
        c2: 0xf43f5e,
        c3: 0xf43f5e,
    },
    ThemePalette {
        id: "solid_copper",
        name: "Copper Bronze",
        is_gradient: false,
        c1: 0xb45309,
        c2: 0xb45309,
        c3: 0xb45309,
    },
    ThemePalette {
        id: "solid_silver",
        name: "Titanium Silver",
        is_gradient: false,
        c1: 0xcbd5e1,
        c2: 0xcbd5e1,
        c3: 0xcbd5e1,
    },
    ThemePalette {
        id: "solid_pearl",
        name: "Pure Pearl",
        is_gradient: false,
        c1: 0xf8fafc,
        c2: 0xf8fafc,
        c3: 0xf8fafc,
    },
];

pub fn palette_by_id(id: &str) -> ThemePalette {
    let trimmed = id.trim();
    for p in GRADIENT_PALETTES.iter().chain(SOLID_PALETTES.iter()) {
        if p.id == trimmed {
            return *p;
        }
    }
    GRADIENT_PALETTES[0]
}

pub fn rgb_with_alpha(c: u32, a: u32) -> Rgba {
    rgba(((c & 0x00ff_ffff) << 8) | (a & 0xff))
}

/// Menghitung warna komplementer / oposisi kontras tinggi dari warna tema aktif
/// agar tetap terang dan jelas terlihat di atas permukaan gelap Liquid Glass.
pub fn opposite_contrast_u32(c: u32) -> u32 {
    let r = 255 - ((c >> 16) & 0xff);
    let g = 255 - ((c >> 8) & 0xff);
    let b = 255 - (c & 0xff);
    // Pastikan cukup terang (minimal luminance ~165) agar kontras di UI gelap
    let max_c = r.max(g).max(b);
    let (r, g, b) = if max_c < 190 && max_c > 0 {
        let scale = 235.0 / (max_c as f32);
        (
            ((r as f32) * scale).round().min(255.0) as u32,
            ((g as f32) * scale).round().min(255.0) as u32,
            ((b as f32) * scale).round().min(255.0) as u32,
        )
    } else if max_c == 0 {
        (0x38, 0xbd, 0xf8)
    } else {
        (r, g, b)
    };
    (r << 16) | (g << 8) | b
}

pub fn lerp_rgb_u32(c0: u32, c1: u32, t: f32) -> (u32, u32, u32) {
    let t = t.clamp(0.0, 1.0);
    let r0 = ((c0 >> 16) & 0xff) as f32;
    let g0 = ((c0 >> 8) & 0xff) as f32;
    let b0 = (c0 & 0xff) as f32;
    let r1 = ((c1 >> 16) & 0xff) as f32;
    let g1 = ((c1 >> 8) & 0xff) as f32;
    let b1 = (c1 & 0xff) as f32;
    (
        (r0 + (r1 - r0) * t).round() as u32,
        (g0 + (g1 - g0) * t).round() as u32,
        (b0 + (b1 - b0) * t).round() as u32,
    )
}

impl ThemePalette {
    pub fn sample_rgb(&self, t: f32) -> (u32, u32, u32) {
        if !self.is_gradient {
            return (
                (self.c1 >> 16) & 0xff,
                (self.c1 >> 8) & 0xff,
                self.c1 & 0xff,
            );
        }
        let t = t.clamp(0.0, 1.0);
        if t < 0.5 {
            lerp_rgb_u32(self.c1, self.c2, t * 2.0)
        } else {
            lerp_rgb_u32(self.c2, self.c3, (t - 0.5) * 2.0)
        }
    }

    pub fn bar_5_colors_u32(&self) -> [u32; 5] {
        let mut out = [self.c1; 5];
        for (i, slot) in out.iter_mut().enumerate() {
            let t = i as f32 / 4.0;
            let (r, g, b) = self.sample_rgb(t);
            *slot = (r << 16) | (g << 8) | b;
        }
        out
    }
}

/// Palet warna dinamis dengan estetika iOS Liquid Glass (kaca buram transparan + specular border).
#[derive(Clone, Copy)]
pub struct Theme {
    pub bg_root: Rgba,
    pub bg_sidebar: Rgba,
    pub bg_topbar: Rgba,
    pub bg_player: Rgba,
    pub bg_card: Rgba,
    pub bg_card_hover: Rgba,
    pub bg_surface: Rgba,
    pub border: Rgba,
    pub border_strong: Rgba,
    pub text: Rgba,
    pub text_muted: Rgba,
    pub text_dim: Rgba,
    pub accent_rose: Rgba,
    pub accent_rose_soft: Rgba,
    pub accent_amber: Rgba,
    pub accent_teal: Rgba,
    pub accent_teal_soft: Rgba,
    pub accent_cyan: Rgba,
}

pub fn tint_dark(accent: u32, base: u32, amount: f32, alpha: u32) -> Rgba {
    let (r, g, b) = lerp_rgb_u32(base, accent, amount);
    let rgb24 = (r << 16) | (g << 8) | b;
    rgb_with_alpha(rgb24, alpha)
}

impl Theme {
    pub fn normal() -> Self {
        Self::normal_with_palette(GRADIENT_PALETTES[0])
    }

    pub fn lite() -> Self {
        Self::lite_with_palette(GRADIENT_PALETTES[0])
    }

    pub fn normal_with_palette(p: ThemePalette) -> Self {
        // iOS Liquid Glass: permukaan transparan berlapis dengan rim specular putih lembut
        Self {
            bg_root: tint_dark(p.c2, 0x05060c, 0.08, 0xff),
            bg_sidebar: tint_dark(p.c2, 0x101320, 0.14, 0x8f),
            bg_topbar: tint_dark(p.c2, 0x101320, 0.10, 0x80),
            bg_player: tint_dark(p.c1, 0x101320, 0.12, 0x9c),
            bg_card: rgba(0xffffff12),
            bg_card_hover: rgba(0xffffff22),
            bg_surface: tint_dark(p.c2, 0x141726, 0.10, 0x88),
            border: rgba(0xffffff26),
            border_strong: rgba(0xffffff38),
            text: rgba(0xf8f9fcff),
            text_muted: rgba(0xcbd5e1dd),
            text_dim: rgba(0x94a3b8b8),
            accent_rose: rgb_with_alpha(p.c1, 0xff),
            accent_rose_soft: rgb_with_alpha(p.c1, 0x2e),
            accent_amber: rgb_with_alpha(p.c2, 0xff),
            accent_teal: rgb_with_alpha(p.c3, 0xff),
            accent_teal_soft: rgb_with_alpha(p.c3, 0x2b),
            accent_cyan: rgb_with_alpha(p.c3, 0xff),
        }
    }

    pub fn lite_with_palette(p: ThemePalette) -> Self {
        Self {
            bg_root: rgba(0x090912ff),
            bg_sidebar: tint_dark(p.c2, 0x090912, 0.14, 0xff),
            bg_topbar: tint_dark(p.c2, 0x090912, 0.10, 0xff),
            bg_player: tint_dark(p.c1, 0x090912, 0.12, 0xff),
            bg_card: rgba(0x171624cc),
            bg_card_hover: rgb_with_alpha(p.c2, 0x28),
            bg_surface: tint_dark(p.c2, 0x12111e, 0.10, 0xff),
            border: rgba(0x2b2740ff),
            border_strong: rgb_with_alpha(p.c2, 0x55),
            text: rgba(0xf4f4f8ff),
            text_muted: rgba(0xa5a3b8ff),
            text_dim: rgba(0x716e87ff),
            accent_rose: rgb_with_alpha(p.c1, 0xff),
            accent_rose_soft: rgb_with_alpha(p.c1, 0x20),
            accent_amber: rgb_with_alpha(p.c2, 0xff),
            accent_teal: rgb_with_alpha(p.c3, 0xff),
            accent_teal_soft: rgb_with_alpha(p.c3, 0x1a),
            accent_cyan: rgb_with_alpha(p.c3, 0xff),
        }
    }
}
