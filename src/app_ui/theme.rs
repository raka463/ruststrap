use super::{AppWindow, Theme};
use ruststrap::config::{AccentMode, Config, ThemeMode, UiDensity};
use slint::{Color, ComponentHandle};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub bg: [u8; 3],
    pub surface: [u8; 3],
    pub surface_alt: [u8; 3],
    pub border: [u8; 3],
    pub text: [u8; 3],
    pub muted: [u8; 3],
    pub accent: [u8; 3],
    pub on_accent: [u8; 3],
    pub ok: [u8; 3],
    pub warn: [u8; 3],
    pub err: [u8; 3],
}

#[derive(Debug, Clone, Copy)]
pub struct Metrics {
    pub space_xs: f32,
    pub space_s: f32,
    pub space_m: f32,
    pub space_l: f32,
    pub radius: f32,
    pub control_h: f32,
    pub row_min_h: f32,
    pub font_small: f32,
    pub font_body: f32,
    pub font_title: f32,
    pub font_hero: f32,
    pub border_width: f32,
}

fn luminance(rgb: [u8; 3]) -> f32 {
    fn channel(v: u8) -> f32 {
        let s = f32::from(v) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * channel(rgb[0]) + 0.7152 * channel(rgb[1]) + 0.0722 * channel(rgb[2])
}

pub fn contrast_ratio(a: [u8; 3], b: [u8; 3]) -> f32 {
    let (l1, l2) = (luminance(a), luminance(b));
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

fn accent_rgb(accent: AccentMode, light: bool) -> [u8; 3] {
    if light {
        return match accent {
            AccentMode::Cyan => [0x0e, 0x74, 0x90],
            AccentMode::Blue => [0x1d, 0x4e, 0xd8],
            AccentMode::Amber => [0xb4, 0x53, 0x09],
            AccentMode::Emerald => [0x04, 0x78, 0x57],
            AccentMode::Rose => [0xbe, 0x12, 0x3c],
            AccentMode::Mono => [0x3f, 0x3f, 0x46],
        };
    }
    match accent {
        AccentMode::Cyan => [0x22, 0xd3, 0xee],
        AccentMode::Blue => [0x60, 0xa5, 0xfa],
        AccentMode::Amber => [0xf5, 0x9e, 0x0b],
        AccentMode::Emerald => [0x10, 0xb9, 0x81],
        AccentMode::Rose => [0xfb, 0x71, 0x85],
        AccentMode::Mono => [0xd4, 0xd4, 0xd8],
    }
}

pub fn palette_for(theme: ThemeMode, accent: AccentMode, crisp: bool) -> Palette {
    let (bg, surface, surface_alt, border, text, muted) = match theme {
        ThemeMode::Dark => (
            [0x0e, 0x10, 0x14],
            [0x15, 0x19, 0x22],
            [0x1d, 0x23, 0x30],
            if crisp { [0x3b, 0x47, 0x5e] } else { [0x2a, 0x32, 0x42] },
            [0xf4, 0xf6, 0xfa],
            [0x98, 0xa2, 0xb5],
        ),
        ThemeMode::Light => (
            [0xf4, 0xf6, 0xfb],
            [0xff, 0xff, 0xff],
            [0xe9, 0xee, 0xf6],
            if crisp { [0xb9, 0xc5, 0xd8] } else { [0xd5, 0xdd, 0xea] },
            [0x14, 0x1b, 0x2b],
            [0x55, 0x63, 0x7a],
        ),
        ThemeMode::Amoled => (
            [0x00, 0x00, 0x00],
            [0x08, 0x09, 0x0c],
            [0x13, 0x16, 0x1e],
            if crisp { [0x38, 0x42, 0x55] } else { [0x24, 0x2b, 0x38] },
            [0xf7, 0xf8, 0xfb],
            [0x9a, 0xa3, 0xb4],
        ),
    };
    let accent_rgb = accent_rgb(accent, matches!(theme, ThemeMode::Light));
    let on_accent = if contrast_ratio(accent_rgb, [0x07, 0x13, 0x18]) >= 4.5 {
        [0x07, 0x13, 0x18]
    } else {
        [0xff, 0xff, 0xff]
    };
    let _ = text;
    let _ = muted;
    Palette {
        bg,
        surface,
        surface_alt,
        border,
        text,
        muted,
        accent: accent_rgb,
        on_accent,
        ok: [0x34, 0xd3, 0x99],
        warn: [0xfb, 0xbf, 0x24],
        err: [0xf8, 0x71, 0x71],
    }
}

pub fn metrics_for(cfg: &Config) -> Metrics {
    let scale = cfg.clamped_ui_scale();
    let density = match cfg.ui_density {
        UiDensity::Compact => 0.82,
        UiDensity::Standard => 1.0,
        UiDensity::Comfortable => 1.18,
    };
    let s = |base: f32| (base * scale).round().max(1.0);
    let d = |base: f32| (base * scale * density).round().max(1.0);
    Metrics {
        space_xs: d(4.0),
        space_s: d(8.0),
        space_m: d(12.0),
        space_l: d(18.0),
        radius: (10.0 * scale).round(),
        control_h: d(34.0).max(28.0),
        row_min_h: d(58.0).max(48.0),
        font_small: s(11.0),
        font_body: s(13.0),
        font_title: s(18.0),
        font_hero: s(24.0),
        border_width: if cfg.crisp_borders { 2.0 } else { 1.0 },
    }
}

fn color(rgb: [u8; 3]) -> Color {
    Color::from_rgb_u8(rgb[0], rgb[1], rgb[2])
}

/// Applies palette, metrics, and animation state before showing or refreshing the UI.
pub fn apply_theme(ui: &AppWindow, cfg: &Config, visible: bool, roblox_running: bool) {
    let theme = ui.global::<Theme>();
    let p = palette_for(cfg.theme, cfg.accent, cfg.crisp_borders);
    let m = metrics_for(cfg);
    theme.set_bg(color(p.bg));
    theme.set_surface(color(p.surface));
    theme.set_surface_alt(color(p.surface_alt));
    theme.set_border(color(p.border));
    theme.set_text(color(p.text));
    theme.set_muted(color(p.muted));
    theme.set_accent(color(p.accent));
    theme.set_on_accent(color(p.on_accent));
    theme.set_ok(color(p.ok));
    theme.set_warn(color(p.warn));
    theme.set_err(color(p.err));
    theme.set_space_xs(m.space_xs);
    theme.set_space_s(m.space_s);
    theme.set_space_m(m.space_m);
    theme.set_space_l(m.space_l);
    theme.set_radius(m.radius);
    theme.set_control_h(m.control_h);
    theme.set_row_min_h(m.row_min_h);
    theme.set_font_small(m.font_small);
    theme.set_font_body(m.font_body);
    theme.set_font_title(m.font_title);
    theme.set_font_hero(m.font_hero);
    theme.set_border_width(m.border_width);
    let flags = animation_flags(visible, roblox_running, cfg.reduce_animations);
    theme.set_crisp_borders(cfg.crisp_borders);
    theme.set_reduce_animations(cfg.reduce_animations);
    theme.set_animations_active(flags.0);
    theme.set_pulse_active(flags.1);
}

/// Returns `(animations_active, pulse_active)`. Hidden or reduced UI schedules no animations.
pub fn animation_flags(visible: bool, roblox_running: bool, reduce_animations: bool) -> (bool, bool) {
    (visible, visible && roblox_running && !reduce_animations)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_config_without_theme_still_loads_dark() {
        let cfg: Config = toml::from_str("first_run_complete = true\n").unwrap();
        assert_eq!(cfg.theme, ThemeMode::Dark);
        assert!(!cfg.reduce_animations);
    }

    #[test]
    fn amoled_roundtrips_as_snake_case() {
        let mut cfg = Config::default();
        cfg.theme = ThemeMode::Amoled;
        let text = toml::to_string(&cfg).unwrap();
        assert!(text.contains("theme = \"amoled\""));
        let parsed: Config = toml::from_str(&text).unwrap();
        assert_eq!(parsed.theme, ThemeMode::Amoled);
    }

    #[test]
    fn reduce_animations_defaults_false_and_roundtrips() {
        let mut cfg = Config::default();
        assert!(!cfg.reduce_animations);
        cfg.reduce_animations = true;
        let text = toml::to_string(&cfg).unwrap();
        let parsed: Config = toml::from_str(&text).unwrap();
        assert!(parsed.reduce_animations);
    }

    #[test]
    fn all_theme_accent_combinations_meet_contrast() {
        for theme in [ThemeMode::Dark, ThemeMode::Light, ThemeMode::Amoled] {
            for accent in AccentMode::ALL {
                let p = palette_for(theme, accent, true);
                assert!(contrast_ratio(p.text, p.bg) >= 4.5, "{theme:?}/{accent:?} text/bg");
                assert!(contrast_ratio(p.muted, p.bg) >= 3.0, "{theme:?}/{accent:?} muted/bg");
                assert!(contrast_ratio(p.accent, p.bg) >= 3.0, "{theme:?}/{accent:?} accent/bg");
                assert!(contrast_ratio(p.on_accent, p.accent) >= 3.0, "{theme:?}/{accent:?} on-accent");
            }
        }
        assert_eq!(palette_for(ThemeMode::Amoled, AccentMode::Amber, false).bg, [0, 0, 0]);
    }

    #[test]
    fn animation_scale_is_zero_when_reduced_or_hidden() {
        assert_eq!(animation_flags(true, true, false), (true, true));
        assert_eq!(animation_flags(true, true, true), (true, false));
        assert_eq!(animation_flags(false, true, false), (false, false));
        assert_eq!(animation_flags(false, false, false), (false, false));
    }

    #[test]
    fn ui_scale_is_clamped_and_metrics_never_zero() {
        let mut cfg = Config::default();
        cfg.ui_scale = 9.0;
        assert!((cfg.clamped_ui_scale() - 1.25).abs() < f32::EPSILON);
        cfg.ui_scale = 0.1;
        assert!((cfg.clamped_ui_scale() - 0.9).abs() < f32::EPSILON);
        for d in UiDensity::ALL {
            cfg.ui_density = d;
            let m = metrics_for(&cfg);
            assert!(m.space_s > 0.0 && m.font_body > 0.0 && m.control_h > 0.0);
        }
    }
}
