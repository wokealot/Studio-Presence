use studio_presence::config::{Accent, Appearance, Theme};
use studio_presence::platform;

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub background: u32,
    pub sidebar: u32,
    pub card: u32,
    pub raised: u32,
    pub hover: u32,
    pub field: u32,
    pub border: u32,
    pub text: u32,
    pub muted: u32,
    pub faint: u32,
    pub accent: u32,
    pub selected: u32,
    pub on_accent: u32,
    pub good: u32,
    pub warn: u32,
    pub bad: u32,
}

pub fn accent_color(accent: Accent) -> u32 {
    match accent {
        Accent::Blue => 0x009BFF,
        Accent::Violet => 0x8B5CF6,
        Accent::Teal => 0x14B8A6,
        Accent::Green => 0x22A55B,
        Accent::Amber => 0xD98A0B,
        Accent::Rose => 0xE8476B,
    }
}

impl Palette {
    pub fn from(appearance: &Appearance) -> Palette {
        let dark = match appearance.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::System => !platform::system_uses_light_theme(),
        };
        let accent = accent_color(appearance.accent);
        if dark {
            Palette {
                dark,
                background: 0x0D1117,
                sidebar: 0x11161F,
                card: 0x171D28,
                raised: 0x1C2432,
                hover: 0x243044,
                field: 0x0D1117,
                border: 0x2B3442,
                text: 0xF1F5F9,
                muted: 0xA9B4C4,
                faint: 0x758195,
                accent,
                selected: studio_presence::canvas::mix(0x11161F, accent, 0.46),
                on_accent: 0xFFFFFF,
                good: 0x22C55E,
                warn: 0xF59E0B,
                bad: 0xEF4444,
            }
        } else {
            Palette {
                dark,
                background: 0xF4F5F7,
                sidebar: 0xEBEDF0,
                card: 0xFFFFFF,
                raised: 0xEEF0F3,
                hover: 0xE2E6EB,
                field: 0xF7F8FA,
                border: 0xD9DCE1,
                text: 0x1B1F24,
                muted: 0x57606A,
                faint: 0x8B949E,
                accent,
                selected: studio_presence::canvas::mix(0xEBEDF0, accent, 0.22),
                on_accent: 0xFFFFFF,
                good: 0x1A7F37,
                warn: 0x9A6700,
                bad: 0xCF222E,
            }
        }
    }
}
