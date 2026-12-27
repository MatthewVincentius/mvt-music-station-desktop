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

pub const GRADIENT_PALETTES: [ThemePalette; 10] = [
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
        c1: 0xff5e3a,
        c2: 0xff2a68,
        c3: 0xffb347,
    },
    ThemePalette {
        id: "grad_aurora",
        name: "Aurora Mint",
        is_gradient: true,
        c1: 0x00f5a0,
        c2: 0x00d9f5,
        c3: 0x6c5ce7,
    },
    ThemePalette {
        id: "grad_ocean",
        name: "Ocean Breeze",
        is_gradient: true,
        c1: 0x0093e9,
        c2: 0x4facfe,
        c3: 0x80d0c7,
    },
    ThemePalette {
        id: "grad_cyber_gold",
        name: "Cyber Gold",
        is_gradient: true,
        c1: 0xf7971e,
        c2: 0xffd200,
        c3: 0xff6a00,
    },
    ThemePalette {
        id: "grad_crimson",
        name: "Crimson Rose",
        is_gradient: true,
        c1: 0xff416c,
        c2: 0xe91e63,
        c3: 0xff4b2b,
    },
    ThemePalette {
        id: "grad_emerald",
        name: "Emerald Pulse",
        is_gradient: true,
        c1: 0x11998e,
        c2: 0x38ef7d,
        c3: 0x00c9a7,
    },
    ThemePalette {
        id: "grad_indigo",
        name: "Indigo Sky",
        is_gradient: true,
        c1: 0x5f72bd,
        c2: 0x9b23ea,
        c3: 0x48c6ef,
    },
    ThemePalette {
        id: "grad_peach",
        name: "Peach Glow",
        is_gradient: true,
        c1: 0xff9a8b,
        c2: 0xff6a88,
        c3: 0xffb199,
    },
    ThemePalette {
        id: "grad_violet_ice",
        name: "Violet Ice",
        is_gradient: true,
        c1: 0xb721ff,
        c2: 0x7c3aed,
        c3: 0x21d4fd,
    },
];

pub const SOLID_PALETTES: [ThemePalette; 10] = [
    ThemePalette {
        id: "solid_magenta",
        name: "Magenta",
        is_gradient: false,
        c1: 0xf03098,
        c2: 0xf03098,
        c3: 0xf03098,
    },
    ThemePalette {
        id: "solid_violet",
        name: "Violet",
        is_gradient: false,
        c1: 0x9040c0,
        c2: 0x9040c0,
        c3: 0x9040c0,
    },
    ThemePalette {
        id: "solid_cyan",
        name: "Cyan",
        is_gradient: false,
        c1: 0x30c0e0,
        c2: 0x30c0e0,
        c3: 0x30c0e0,
    },
    ThemePalette {
        id: "solid_blue",
        name: "Blue",
        is_gradient: false,
        c1: 0x3b82f6,
        c2: 0x3b82f6,
        c3: 0x3b82f6,
    },
    ThemePalette {
        id: "solid_emerald",
        name: "Emerald",
        is_gradient: false,
        c1: 0x10b981,
        c2: 0x10b981,
        c3: 0x10b981,
    },
    ThemePalette {
        id: "solid_amber",
        name: "Amber",
        is_gradient: false,
        c1: 0xf59e0b,
        c2: 0xf59e0b,
        c3: 0xf59e0b,
    },
    ThemePalette {
        id: "solid_rose",
        name: "Rose",
        is_gradient: false,
        c1: 0xf43f5e,
        c2: 0xf43f5e,
        c3: 0xf43f5e,
    },
    ThemePalette {
        id: "solid_orange",
        name: "Orange",
        is_gradient: false,
        c1: 0xf97316,
        c2: 0xf97316,
        c3: 0xf97316,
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
        id: "solid_silver",
        name: "Silver",
        is_gradient: false,
        c1: 0xcbd5e1,
        c2: 0xcbd5e1,
        c3: 0xcbd5e1,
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

/// Palet warna dinamis (10 kombinasi gradasi & 10 warna dasar solid)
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
        Self {
            bg_root: rgba(0x07070eff),
            bg_sidebar: tint_dark(p.c2, 0x0b0b18, 0.14, 0xd6),
            bg_topbar: tint_dark(p.c2, 0x0b0b18, 0.10, 0xd6),
            bg_player: tint_dark(p.c1, 0x0b0b18, 0.12, 0xea),
            bg_card: rgba(0xffffff0b),
            bg_card_hover: rgb_with_alpha(p.c2, 0x22),
            bg_surface: tint_dark(p.c2, 0x101022, 0.10, 0xe6),
            border: rgba(0xffffff14),
            border_strong: rgb_with_alpha(p.c2, 0x44),
            text: rgba(0xf4f4f8ff),
            text_muted: rgba(0xa5a3b8ff),
            text_dim: rgba(0x716e87ff),
            accent_rose: rgb_with_alpha(p.c1, 0xff),
            accent_rose_soft: rgb_with_alpha(p.c1, 0x26),
            accent_amber: rgb_with_alpha(p.c2, 0xff),
            accent_teal: rgb_with_alpha(p.c3, 0xff),
            accent_teal_soft: rgb_with_alpha(p.c3, 0x22),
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
