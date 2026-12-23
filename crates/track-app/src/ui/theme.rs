//! Colours by meaning (`Palette`) plus helpers for project colours.
use gpui::{Hsla, Rgba, rgb};

pub fn hex(s: &str) -> Rgba {
    let s = s.trim_start_matches('#');
    let v = u32::from_str_radix(s, 16).unwrap_or(0x9ca3af);
    rgb(if s.len() == 3 {
        let (r, g, b) = ((v >> 8) & 0xf, (v >> 4) & 0xf, v & 0xf);
        (r * 17) << 16 | (g * 17) << 8 | (b * 17)
    } else {
        v
    })
}

/// Linear sRGB mix like CSS `color-mix(in srgb, a p%, b)`.
pub fn mix(a: impl Into<Rgba>, p: f32, b: impl Into<Rgba>) -> Rgba {
    let (a, b): (Rgba, Rgba) = (a.into(), b.into());
    Rgba { r: a.r * p + b.r * (1. - p), g: a.g * p + b.g * (1. - p), b: a.b * p + b.b * (1. - p), a: a.a * p + b.a * (1. - p) }
}

/// `#rrggbb` for a colour (alpha dropped), the form project and tag colours are stored in.
pub fn to_hex(c: impl Into<Rgba>) -> String {
    let c: Rgba = c.into();
    let b = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b))
}

pub fn with_alpha(c: impl Into<Rgba>, a: f32) -> Hsla {
    Rgba { a, ..c.into() }.into()
}

/// The lightness and chroma (OKLab) the heatmap's dots are drawn toward, whatever shades the
/// projects have, so a year of them reads as one set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tone {
    pub lightness: f32,
    pub chroma: f32,
}

/// How much of a colour's own distance from the tone's lightness is kept: orange and brown share a
/// hue, and would become the same colour without it.
const KEEP_LIGHTNESS: f32 = 1. / 3.;
/// The least chroma a mix keeps, as a share of its colours' own.
const MIN_MIX_CHROMA: f32 = 0.72;

/// sRGB to OKLab (`[L, a, b]`), where mixing and measuring colours follow the eye.
fn to_oklab(c: Rgba) -> [f32; 3] {
    let lin = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let (r, g, b) = (lin(c.r), lin(c.g), lin(c.b));
    let l = (0.41222146 * r + 0.53633255 * g + 0.051445995 * b).cbrt();
    let m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
    let s = (0.08830246 * r + 0.28171885 * g + 0.6299787 * b).cbrt();
    [
        0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
        1.9779985 * l - 2.4285922 * m + 0.4505937 * s,
        0.025904037 * l + 0.78277177 * m - 0.80867577 * s,
    ]
}

fn from_oklab([l, a, b]: [f32; 3]) -> Rgba {
    let x = (l + 0.39633778 * a + 0.21580376 * b).powi(3);
    let y = (l - 0.105561346 * a - 0.06385417 * b).powi(3);
    let z = (l - 0.08948418 * a - 1.2914855 * b).powi(3);
    let gamma = |v: f32| {
        let v = v.clamp(0., 1.);
        if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1. / 2.4) - 0.055 }
    };
    Rgba {
        r: gamma(4.0767417 * x - 3.3077116 * y + 0.23096994 * z),
        g: gamma(-1.268438 * x + 2.6097574 * y - 0.34131938 * z),
        b: gamma(-0.0041960863 * x - 0.7034186 * y + 1.7076147 * z),
        a: 1.,
    }
}

/// Scales `a` / `b` so the chroma is `to` (greys have no hue to scale and stay as they are).
fn with_chroma([l, a, b]: [f32; 3], to: f32) -> [f32; 3] {
    let c = a.hypot(b);
    if c < 1e-4 { [l, a, b] } else { [l, a / c * to, b / c * to] }
}

fn toned(c: Rgba, tone: Tone) -> [f32; 3] {
    let [l, a, b] = to_oklab(c);
    let l = tone.lightness + (l - tone.lightness) * KEEP_LIGHTNESS;
    with_chroma([l, a, b], a.hypot(b).min(tone.chroma))
}

/// One colour for a day: the first two of `parts` (colour and weight, most first) in the tone,
/// mixed by weight. More than two turn muddy, so the rest are left out. None without any weight.
pub fn blend(parts: &[(Rgba, i64)], tone: Tone) -> Option<Rgba> {
    let parts = &parts[..parts.len().min(2)];
    let total: i64 = parts.iter().map(|(_, w)| w).sum();
    if total <= 0 {
        return None;
    }
    let (mut mix, mut chroma) = ([0f32; 3], 0f32);
    for (c, w) in parts {
        let (c, w) = (toned(*c, tone), *w as f32 / total as f32);
        for (m, v) in mix.iter_mut().zip(c) {
            *m += v * w;
        }
        chroma += c[1].hypot(c[2]) * w;
    }
    let least = chroma * MIN_MIX_CHROMA;
    Some(from_oklab(if mix[1].hypot(mix[2]) < least { with_chroma(mix, least) } else { mix }))
}

pub const NO_PROJECT: &str = "#9ca3af";

/// Zed's title bar (also gpui-component's `TITLE_BAR_HEIGHT`), which the settings window follows.
pub const TITLE_BAR_HEIGHT: gpui::Pixels = gpui::px(34.);
/// Corner radii: RADIUS_SM for icon buttons and small badges, `rounded_md()` (6px) for buttons,
/// chips, rows and fields, `rounded_lg()` (8px) for popovers and panels, `rounded_full()` for dots.
pub const RADIUS_SM: gpui::Pixels = gpui::px(4.);
/// Where macOS draws the traffic lights so they sit centred in that bar, as in Zed.
pub fn traffic_light_position() -> gpui::Point<gpui::Pixels> {
    gpui::point(gpui::px(9.), (TITLE_BAR_HEIGHT - TRAFFIC_LIGHT_HEIGHT) / 2.)
}

/// The main window's header: as tall as the Tauri version's (44px).
pub const APP_HEADER_HEIGHT: gpui::Pixels = gpui::px(44.);
/// How tall macOS draws the traffic lights (Zed's 34px bar centres them at y = 9).
pub const TRAFFIC_LIGHT_HEIGHT: gpui::Pixels = gpui::px(16.);
/// The traffic lights of the main window, centred in `APP_HEADER_HEIGHT`.
pub fn app_traffic_light_position() -> gpui::Point<gpui::Pixels> {
    gpui::point(gpui::px(14.), (APP_HEADER_HEIGHT - TRAFFIC_LIGHT_HEIGHT) / 2.)
}

/// Numbers (durations, shares, clock times) use a fixed-width face, like Zed.
pub const MONO: &str = if cfg!(target_os = "macos") { "Menlo" } else { "Consolas" };
/// Interface text: the system face on macOS; on Windows the Japanese UI face (its Latin letters
/// match the Japanese ones better than Segoe UI with a fallback).
pub const UI_FONT: &str = if cfg!(target_os = "macos") { ".SystemUIFont" } else { "Yu Gothic UI" };

/// Colours by meaning. Screens read these instead of raw shades, so a dark palette is just
/// another set of values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    /// Body background.
    pub bg: Hsla,
    /// Title bar, status bar and toolbars.
    pub surface: Hsla,
    /// Popovers and dialogs.
    pub elevated: Hsla,
    pub border: Hsla,
    /// Table rows and grid lines.
    pub border_subtle: Hsla,
    pub text: Hsla,
    pub text_muted: Hsla,
    /// Hour labels and other quiet hints.
    pub text_faint: Hsla,
    pub hover: Hsla,
    /// The selected tab, button or row.
    pub selected: Hsla,
    /// Today, links, focus.
    pub accent: Hsla,
    pub accent_text: Hsla,
    pub danger: Hsla,
    pub danger_bg: Hsla,
    pub warning_bg: Hsla,
    pub now_line: Hsla,
    /// A candidate from an AI conversation: its dashed outline, its wash and its text.
    pub candidate_border: Hsla,
    pub candidate_bg: Hsla,
    pub candidate_text: Hsla,
    /// A candidate's title while it is still the conversation's own (no AI title yet): fainter.
    pub candidate_text_provisional: Hsla,
    /// Calendar inside working hours (outside is shaded by the calendar's off-hours gradient).
    pub work_hours: Hsla,
    /// The calendar's hour and half-hour lines over the working hours.
    pub grid_line: Hsla,
    /// Laid over the calendar outside working hours, more toward midnight. Darker than `bg` in
    /// both themes, so the working hours stay the lightest part.
    pub off_hours_shade: Hsla,
    /// Sunday / Saturday / holiday day names and numbers.
    pub sunday: Hsla,
    pub saturday: Hsla,
    pub holiday: Hsla,
    /// Drop shadows (used with `with_alpha`).
    pub shadow: Hsla,
    pub danger_border: Hsla,
    pub warning_text: Hsla,
    pub warning_border: Hsla,
    /// Success / ready (AI available, latest backup, weekly report).
    pub success: Hsla,
    /// The leave badge's green in the calendar's day menu, shaded by alpha.
    pub heat: Hsla,
    /// The tone of the activity heatmap's dots, the dot of a day without entries, and the band
    /// behind the report's period.
    pub heat_tone: Tone,
    pub heat_empty: Hsla,
    pub heat_band: Hsla,
    pub success_bg: Hsla,
    pub success_border: Hsla,
    pub success_hover: Hsla,
    /// Informational panels and the output button.
    pub info: Hsla,
    pub info_bg: Hsla,
    pub info_border: Hsla,
    pub info_hover: Hsla,
    /// AI-generated columns and formats.
    pub ai: Hsla,
    pub ai_bg: Hsla,
    /// Dark primary buttons and their hover.
    pub primary: Hsla,
    pub primary_hover: Hsla,
    /// Text on a saturated fill (primary buttons, tag and holiday chips).
    pub on_color: Hsla,
    /// Attention dot (pending AI change).
    pub warning: Hsla,
    /// The Windows close button under the pointer, and its pressed shade (white symbol on both).
    pub caption_close: Hsla,
    pub caption_close_active: Hsla,
    pub caption_close_text: Hsla,
}

impl gpui::Global for Palette {}

fn c(v: u32) -> Hsla {
    rgb(v).into()
}

impl Palette {
    /// Dark values in the spirit of Zed's One Dark.
    pub fn dark() -> Self {
        Palette {
            bg: c(0x24272e),
            surface: c(0x2b2f37),
            elevated: c(0x31353e),
            border: c(0x3d424d),
            border_subtle: c(0x31353e),
            text: c(0xdcdfe4),
            text_muted: c(0xa2a8b2),
            text_faint: c(0x6e7480),
            hover: c(0x353a44),
            selected: c(0x3f4552),
            accent: c(0x4cc9b8),
            accent_text: c(0x1b1e24),
            danger: c(0xe06c75),
            danger_bg: c(0x3a2a2e),
            warning_bg: c(0x3a3428),
            now_line: c(0xe06c75),
            candidate_border: c(0x7b8290),
            candidate_bg: c(0x262a32),
            candidate_text: c(0xb4bac6),
            candidate_text_provisional: c(0x878d99),
            work_hours: c(0x2c3039),
            grid_line: c(0x3a3f49),
            off_hours_shade: c(0x0c0d10),
            sunday: c(0xe06c75),
            saturday: c(0x74ade8),
            holiday: c(0xdfa35b),
            shadow: c(0x000000),
            danger_border: c(0x5c3a40),
            warning_text: c(0xe5c07b),
            warning_border: c(0x5a4b2c),
            success: c(0x98c379),
            heat: c(0x39d353),
            heat_tone: Tone { lightness: 0.79, chroma: 0.125 },
            heat_empty: c(0x4a505c),
            heat_band: c(0x343944),
            success_bg: c(0x2a3428),
            success_border: c(0x3f5236),
            success_hover: c(0x33402f),
            info: c(0x74ade8),
            info_bg: c(0x253041),
            info_border: c(0x34475f),
            info_hover: c(0x2d3a4f),
            ai: c(0xc678dd),
            ai_bg: c(0x372b3f),
            primary: c(0xdcdfe4),
            primary_hover: c(0xc4c9d1),
            on_color: c(0x1b1e24),
            warning: c(0xdfa35b),
            caption_close: c(0xc42b1c),
            caption_close_active: c(0xb22a1b),
            caption_close_text: c(0xffffff),
        }
    }

    /// Light values in the spirit of Zed's One Light.
    pub fn light() -> Self {
        Palette {
            bg: c(0xffffff),
            surface: c(0xf4f4f5),
            elevated: c(0xffffff),
            border: c(0xdedee1),
            border_subtle: c(0xececee),
            text: c(0x1f2328),
            text_muted: c(0x5f6368),
            text_faint: c(0x9a9da3),
            hover: c(0xebebed),
            selected: c(0xe2e4e8),
            accent: c(0x0f7f74),
            accent_text: c(0xffffff),
            danger: c(0xdc2626),
            danger_bg: c(0xfef2f2),
            warning_bg: c(0xfffbeb),
            now_line: c(0xef4444),
            candidate_border: c(0x9a9da3),
            candidate_bg: c(0xf6f6f7),
            candidate_text: c(0x55585e),
            candidate_text_provisional: c(0x8a8d93),
            work_hours: c(0xffffff),
            grid_line: c(0xececee),
            off_hours_shade: c(0xdedee1),
            sunday: c(0xdc2626),
            saturday: c(0x2563eb),
            holiday: c(0xd97706),
            shadow: c(0x000000),
            danger_border: c(0xfecaca),
            warning_text: c(0x92400e),
            warning_border: c(0xfde68a),
            success: c(0x047857),
            heat: c(0x216e39),
            heat_tone: Tone { lightness: 0.70, chroma: 0.145 },
            heat_empty: c(0xd4d6da),
            heat_band: c(0xeeeff2),
            success_bg: c(0xecfdf5),
            success_border: c(0xa7f3d0),
            success_hover: c(0xd1fae5),
            info: c(0x1d4ed8),
            info_bg: c(0xeff6ff),
            info_border: c(0xbfdbfe),
            info_hover: c(0xdbeafe),
            ai: c(0x6d28d9),
            ai_bg: c(0xede9fe),
            primary: c(0x1f2328),
            primary_hover: c(0x3a3f45),
            on_color: c(0xffffff),
            warning: c(0xd97706),
            caption_close: c(0xc42b1c),
            caption_close_active: c(0xc84031),
            caption_close_text: c(0xffffff),
        }
    }
}

/// The palette in use (light until a dark one exists).
pub fn palette(cx: &gpui::App) -> Palette {
    cx.try_global::<Palette>().copied().unwrap_or_else(Palette::light)
}

/// Dark or light: the `TRACK_GPUI_APPEARANCE` override (`light` / `dark`) first, then the
/// setting, and for `System` the macOS appearance.
pub fn resolve(setting: track_core::config::Appearance, system_dark: bool, env: Option<&str>) -> bool {
    use track_core::config::Appearance;
    match env {
        Some("dark") => return true,
        Some("light") => return false,
        _ => {}
    }
    match setting {
        Appearance::Dark => true,
        Appearance::Light => false,
        Appearance::System => system_dark,
    }
}

/// `TRACK_GPUI_APPEARANCE` (`light` / `dark`), the development override. Tests ignore the
/// developer's shell so they behave the same everywhere.
pub fn appearance_override() -> Option<String> {
    if cfg!(test) { None } else { std::env::var("TRACK_GPUI_APPEARANCE").ok().filter(|v| v == "light" || v == "dark") }
}

/// Applies the saved setting, resolving 自動 with the current macOS appearance.
pub fn apply_setting(setting: track_core::config::Appearance, system_dark: bool, cx: &mut gpui::App) {
    apply_theme(resolve(setting, system_dark, appearance_override().as_deref()), cx);
}

/// Whether the platform appearance is a dark one.
pub fn is_dark(a: gpui::WindowAppearance) -> bool {
    matches!(a, gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark)
}

/// Switches every window to the dark or light palette, with gpui-component's widgets following.
pub fn apply_theme(dark: bool, cx: &mut gpui::App) {
    let p = if dark { Palette::dark() } else { Palette::light() };
    cx.set_global(p);
    let mode = if dark { gpui_component::ThemeMode::Dark } else { gpui_component::ThemeMode::Light };
    gpui_component::Theme::change(mode, None, cx);
    gpui_component::Theme::update(cx, |t| {
        t.background = p.bg;
        t.foreground = p.text;
        t.border = p.border;
        t.input = p.border;
        t.muted = p.surface;
        t.muted_foreground = p.text_muted;
        t.popover = p.elevated;
        t.popover_foreground = p.text;
        t.accent = p.hover;
        t.accent_foreground = p.text;
        t.ring = p.accent;
        t.title_bar = p.surface;
        t.title_bar_border = p.border;
        t.status_bar = p.surface;
        t.status_bar_border = p.border;
        // Root sets these on every window (About, updates and the skills window included).
        t.font_family = UI_FONT.into();
        t.mono_font_family = MONO.into();
    });
    cx.refresh_windows();
}


#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: gpui::Hsla) -> f32 {
        let c = gpui::Rgba::from(c);
        let ch = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * ch(c.r) + 0.7152 * ch(c.g) + 0.0722 * ch(c.b)
    }

    fn contrast(a: gpui::Hsla, b: gpui::Hsla) -> f32 {
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn light_palette_is_readable() {
        let p = Palette::light();
        assert!(contrast(p.text, p.bg) >= 7.0, "text on bg");
        assert!(contrast(p.text_muted, p.bg) >= 4.5, "muted text on bg");
        assert!(contrast(p.text, p.surface) >= 7.0, "text on surface");
    }

    #[test]
    fn dark_palette_is_readable() {
        let p = Palette::dark();
        assert!(contrast(p.text, p.bg) >= 7.0, "text on bg");
        assert!(contrast(p.text_muted, p.bg) >= 4.5, "muted text on bg");
        assert!(contrast(p.text, p.surface) >= 7.0, "text on surface");
        assert!(contrast(p.on_color, p.primary) >= 7.0, "button text");
        assert_ne!(p, Palette::light());
    }

    /// The key colour is a green leaning to blue, readable as text on the background in both themes,
    /// and no longer the Saturday blue.
    #[test]
    fn accent_is_a_readable_blue_green() {
        for p in [Palette::light(), Palette::dark()] {
            assert!(contrast(p.accent, p.bg) >= 4.5, "accent text on bg: {:?}", p.accent);
            let h = p.accent.h * 360.;
            assert!((160. ..=185.).contains(&h), "a green leaning to blue, hue {h}");
            assert_ne!(p.accent, p.saturday, "Saturday keeps its blue");
        }
    }

    #[test]
    fn resolve_prefers_env_then_setting_then_system() {
        use track_core::config::Appearance::*;
        assert!(resolve(System, true, None));
        assert!(!resolve(System, false, None));
        assert!(!resolve(Light, true, None));
        assert!(resolve(Dark, false, None));
        assert!(resolve(Light, false, Some("dark")));
        assert!(!resolve(Dark, true, Some("light")));
        assert!(resolve(System, true, Some("bogus")), "an unknown override is ignored");
    }

    #[test]
    fn primary_button_has_a_hover_shade_and_readable_text() {
        let p = Palette::light();
        assert_ne!(p.primary, p.primary_hover);
        assert!(contrast(p.on_color, p.primary) >= 7.0);
    }

    fn distance(a: Rgba, b: Rgba) -> f32 {
        let (a, b) = (to_oklab(a), to_oklab(b));
        a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f32>().sqrt() * 100.
    }

    const TONE: Tone = Tone { lightness: 0.70, chroma: 0.145 };

    #[test]
    fn oklab_round_trips() {
        for c in ["#ef4444", "#3b82f6", "#78716c", "#ffffff", "#000000"] {
            assert_eq!(to_hex(from_oklab(to_oklab(hex(c)))), c);
        }
    }

    #[test]
    fn blend_mixes_two_colours_by_weight_and_ignores_the_third() {
        let (blue, orange, green) = (hex("#3b82f6"), hex("#f97316"), hex("#22c55e"));
        let one = |c| blend(&[(c, 60)], TONE).unwrap();
        assert_eq!(one(blue), blend(&[(blue, 480)], TONE).unwrap(), "the hours do not change the colour");
        let mostly_blue = blend(&[(blue, 180), (orange, 60)], TONE).unwrap();
        assert!(distance(mostly_blue, one(blue)) < distance(mostly_blue, one(orange)));
        assert_ne!(mostly_blue, one(blue));
        assert_eq!(mostly_blue, blend(&[(blue, 180), (orange, 60), (green, 60)], TONE).unwrap());
        assert_eq!(blend(&[], TONE), None);
    }

    #[test]
    fn blend_keeps_greys_grey() {
        let grey = to_oklab(blend(&[(hex(NO_PROJECT), 60)], TONE).unwrap());
        assert!(grey[1].hypot(grey[2]) < 0.03, "{grey:?}");
    }

    /// Bringing the project colours to one tone must not make two of them look the same.
    #[test]
    fn toned_project_colours_stay_apart() {
        for tone in [Palette::light().heat_tone, Palette::dark().heat_tone] {
            let all: Vec<_> = track_core::edit::PROJECT_COLORS.iter().map(|c| (c, blend(&[(hex(c), 1)], tone).unwrap())).collect();
            for (i, (a, x)) in all.iter().enumerate() {
                for (b, y) in &all[i + 1..] {
                    assert!(distance(*x, *y) > 1.5, "{a} and {b}: {}", distance(*x, *y));
                }
            }
        }
    }

    /// Every colour on screen comes from `Palette`, so a dark palette only needs new values.
    #[test]
    fn no_raw_hex_colours_outside_the_palette() {
        fn walk(dir: &std::path::Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let path = e.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|x| x == "rs") {
                    let name = path.to_string_lossy().to_string();
                    if path.ends_with("ui/theme.rs") || name.ends_with("_tests.rs") {
                        continue;
                    }
                    for (i, line) in std::fs::read_to_string(&path).unwrap().lines().enumerate() {
                        if line.contains("rgb(0x") || line.contains("rgba(0x") {
                            out.push(format!("{name}:{}", i + 1));
                        }
                    }
                }
            }
        }
        let mut found = Vec::new();
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut found);
        assert!(found.is_empty(), "raw colours outside Palette:\n{}", found.join("\n"));
    }

    /// Lines (outside theme.rs and tests) that contain `needle`, except ones marked `// keep`.
    fn source_lines_with(needle: &dyn Fn(&str) -> bool) -> Vec<String> {
        fn walk(dir: &std::path::Path, needle: &dyn Fn(&str) -> bool, out: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let path = e.path();
                if path.is_dir() {
                    walk(&path, needle, out);
                } else if path.extension().is_some_and(|x| x == "rs") {
                    let name = path.to_string_lossy().to_string();
                    if path.ends_with("ui/theme.rs") || name.ends_with("_tests.rs") {
                        continue;
                    }
                    for (i, line) in std::fs::read_to_string(&path).unwrap().lines().enumerate() {
                        if needle(line) && !line.contains("// keep") {
                            out.push(format!("{name}:{}", i + 1));
                        }
                    }
                }
            }
        }
        let mut found = Vec::new();
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), needle, &mut found);
        found
    }

    #[test]
    fn corners_use_the_three_radii() {
        // RADIUS_SM, rounded_md (6px) and rounded_lg (8px) (plus rounded_full for circles).
        let found = source_lines_with(&|l| l.contains(".rounded(px(") || l.contains(".rounded_sm()"));
        assert!(found.is_empty(), "radius outside the scale:\n{}", found.join("\n"));
    }

    #[test]
    fn icon_buttons_come_from_one_helper() {
        // controls::icon_button (which also gives every one a tooltip); no local copies.
        let found = source_lines_with(&|l| l.contains("fn nav_icon_button") || l.contains("let icon_button = |") || l.contains("let small = |id: String, icon"));
        assert!(found.is_empty(), "local icon buttons:\n{}", found.join("\n"));
    }

    #[test]
    fn errors_are_a_line_of_text_not_a_box() {
        let found = source_lines_with(&|l| l.contains(".bg(p.danger_bg)") || l.contains(".bg(p.warning_bg)"));
        assert!(found.is_empty(), "coloured boxes:\n{}", found.join("\n"));
    }

    #[test]
    fn rows_hover_with_the_hover_colour() {
        let found = source_lines_with(&|l| l.contains("s.bg(p.surface)") || l.contains("h.bg(p.surface)"));
        assert!(found.is_empty(), "hover with p.surface:\n{}", found.join("\n"));
    }

    #[test]
    fn to_hex_round_trips_hex() {
        assert_eq!(to_hex(hex("#123456")), "#123456");
        assert_eq!(to_hex(gpui::Hsla::from(rgb(0xf43f5e))), "#f43f5e");
    }

    #[test]
    fn hex_parses_short_and_long() {
        assert_eq!(hex("#fff"), rgb(0xffffff));
        assert_eq!(hex("#123456"), rgb(0x123456));
        assert_eq!(hex("bad!"), rgb(0x9ca3af));
    }

    #[test]
    fn mix_is_linear() {
        let m = mix(rgb(0xffffff), 0.5, rgb(0x000000));
        assert!((m.r - 0.5).abs() < 1e-6 && (m.a - 1.).abs() < 1e-6);
    }
}
