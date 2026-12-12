//! Visual design: color tokens, typography and widget styling. The palette
//! follows GitHub's Primer design tokens (which Desktop's `_variables.scss`
//! and dark theme are based on); typography uses the platform UI font.

use egui::{Color32, CornerRadius, FontFamily, FontId, Shadow, Stroke, TextStyle, Visuals};

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    /// Main canvas.
    pub background: Color32,
    /// Sidebar canvas.
    pub sidebar: Color32,
    /// Headers, footers and other subtle surfaces.
    pub surface: Color32,
    pub border: Color32,
    pub border_muted: Color32,
    pub text: Color32,
    pub text_secondary: Color32,
    pub text_placeholder: Color32,
    pub hover: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub selection: Color32,
    pub selection_inactive: Color32,
    pub toolbar_bg: Color32,
    pub toolbar_text: Color32,
    pub toolbar_text_secondary: Color32,
    pub toolbar_hover: Color32,
    pub toolbar_border: Color32,
    pub diff_add_bg: Color32,
    pub diff_add_gutter: Color32,
    pub diff_add_gutter_selected: Color32,
    pub diff_del_bg: Color32,
    pub diff_del_gutter: Color32,
    pub diff_del_gutter_selected: Color32,
    pub diff_hunk_bg: Color32,
    pub diff_hunk_text: Color32,
    pub diff_gutter: Color32,
    pub status_new: Color32,
    pub status_modified: Color32,
    pub status_deleted: Color32,
    pub status_renamed: Color32,
    pub status_conflicted: Color32,
    pub error: Color32,
    pub warning_bg: Color32,
    pub warning_border: Color32,
    pub warning_text: Color32,
    pub success: Color32,
    pub tag_bg: Color32,
}

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

impl Palette {
    pub const LIGHT: Palette = Palette {
        dark: false,
        background: hex(0xffffff),
        sidebar: hex(0xffffff),
        surface: hex(0xf6f8fa),
        border: hex(0xd0d7de),
        border_muted: hex(0xe4e8ec),
        text: hex(0x1f2328),
        text_secondary: hex(0x59636e),
        text_placeholder: hex(0x8c959f),
        hover: hex(0xeff2f5),
        accent: hex(0x0969da),
        accent_hover: hex(0x0860ca),
        selection: hex(0x0969da),
        selection_inactive: hex(0xe6eaef),
        // A dark header in the light theme too, like GitHub Desktop's toolbar.
        toolbar_bg: hex(0x24292e),
        toolbar_text: hex(0xffffff),
        toolbar_text_secondary: hex(0xbabbbd),
        toolbar_hover: hex(0x2f363d),
        toolbar_border: hex(0x141414),
        diff_add_bg: hex(0xe6ffec),
        diff_add_gutter: hex(0xccffd8),
        diff_add_gutter_selected: hex(0x1f883d),
        diff_del_bg: hex(0xffebe9),
        diff_del_gutter: hex(0xffd7d5),
        diff_del_gutter_selected: hex(0xcf222e),
        diff_hunk_bg: hex(0xddf4ff),
        diff_hunk_text: hex(0x59636e),
        diff_gutter: hex(0xf6f8fa),
        status_new: hex(0x1a7f37),
        status_modified: hex(0x9a6700),
        status_deleted: hex(0xcf222e),
        status_renamed: hex(0x0969da),
        status_conflicted: hex(0xbc4c00),
        error: hex(0xcf222e),
        warning_bg: hex(0xfff8c5),
        warning_border: hex(0xd4a72c),
        warning_text: hex(0x7d4e00),
        success: hex(0x1a7f37),
        tag_bg: hex(0xddf4ff),
    };

    pub const DARK: Palette = Palette {
        dark: true,
        background: hex(0x0d1117),
        sidebar: hex(0x0d1117),
        surface: hex(0x161b22),
        border: hex(0x30363d),
        border_muted: hex(0x21262d),
        text: hex(0xe6edf3),
        text_secondary: hex(0x9198a1),
        text_placeholder: hex(0x6e7681),
        hover: hex(0x1c2128),
        accent: hex(0x4493f8),
        accent_hover: hex(0x58a6ff),
        selection: hex(0x1f6feb),
        selection_inactive: hex(0x262c36),
        toolbar_bg: hex(0x010409),
        toolbar_text: hex(0xf0f6fc),
        toolbar_text_secondary: hex(0x9198a1),
        toolbar_hover: hex(0x151b23),
        toolbar_border: hex(0x30363d),
        diff_add_bg: hex(0x12261e),
        diff_add_gutter: hex(0x1b4428),
        diff_add_gutter_selected: hex(0x238636),
        diff_del_bg: hex(0x25171c),
        diff_del_gutter: hex(0x4c1f24),
        diff_del_gutter_selected: hex(0xda3633),
        diff_hunk_bg: hex(0x121d2f),
        diff_hunk_text: hex(0x9198a1),
        diff_gutter: hex(0x161b22),
        status_new: hex(0x3fb950),
        status_modified: hex(0xd29922),
        status_deleted: hex(0xf85149),
        status_renamed: hex(0x58a6ff),
        status_conflicted: hex(0xdb6d28),
        error: hex(0xf85149),
        warning_bg: hex(0x272115),
        warning_border: hex(0x9e6a03),
        warning_text: hex(0xd29922),
        success: hex(0x3fb950),
        tag_bg: hex(0x121d2f),
    };

    pub fn current(ctx: &egui::Context) -> Palette {
        if ctx.theme() == egui::Theme::Dark {
            Self::DARK
        } else {
            Self::LIGHT
        }
    }
}

/// The semibold UI font (falls back to the regular face if the platform
/// has no semibold variant).
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

fn read_first(paths: &[String]) -> Option<Vec<u8>> {
    paths.iter().find_map(|p| std::fs::read(p).ok())
}

/// Inter (UI) and JetBrains Mono (code), embedded so the app looks the same
/// on every platform. Both are under the SIL Open Font License 1.1 and are
/// subset to Latin and Vietnamese; see `assets/fonts/README.md`.
const INTER_REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
const INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");
const JETBRAINS_MONO: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf");

/// Use the bundled Inter and JetBrains Mono, then the platform UI and
/// monospace fonts (Segoe UI, SF/Arial, Noto Sans/DejaVu; Cascadia Mono,
/// Menlo, DejaVu Sans Mono) for characters outside their subset, then egui's
/// own fonts.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let (regular, semibold_paths, mono_paths): (Vec<String>, Vec<String>, Vec<String>) = if cfg!(windows) {
        let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()) + "\\Fonts\\";
        (
            vec![format!("{dir}segoeui.ttf")],
            vec![format!("{dir}seguisb.ttf"), format!("{dir}segoeuib.ttf")],
            vec![format!("{dir}CascadiaMono.ttf"), format!("{dir}consola.ttf")],
        )
    } else if cfg!(target_os = "macos") {
        (
            vec!["/System/Library/Fonts/Supplemental/Arial.ttf".into(), "/Library/Fonts/Arial.ttf".into()],
            vec!["/System/Library/Fonts/Supplemental/Arial Bold.ttf".into(), "/Library/Fonts/Arial Bold.ttf".into()],
            vec!["/System/Library/Fonts/Menlo.ttc".into()],
        )
    } else {
        (
            vec![
                "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf".into(),
                "/usr/share/fonts/noto/NotoSans-Regular.ttf".into(),
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".into(),
                "/usr/share/fonts/TTF/DejaVuSans.ttf".into(),
            ],
            vec![
                "/usr/share/fonts/truetype/noto/NotoSans-SemiBold.ttf".into(),
                "/usr/share/fonts/noto/NotoSans-SemiBold.ttf".into(),
                "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf".into(),
                "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf".into(),
            ],
            vec![
                "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf".into(),
                "/usr/share/fonts/TTF/DejaVuSansMono.ttf".into(),
                "/usr/share/fonts/truetype/noto/NotoSansMono-Regular.ttf".into(),
            ],
        )
    };
    let font = |bytes: Vec<u8>| std::sync::Arc::new(egui::FontData::from_owned(bytes));
    let fallbacks: Vec<String> = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    fonts.font_data.insert("inter-regular".into(), std::sync::Arc::new(egui::FontData::from_static(INTER_REGULAR)));
    fonts.font_data.insert("inter-semibold".into(), std::sync::Arc::new(egui::FontData::from_static(INTER_SEMIBOLD)));
    let mut proportional = vec!["inter-regular".to_string()];
    let mut semi = vec!["inter-semibold".to_string()];
    if let Some(bytes) = read_first(&semibold_paths) {
        fonts.font_data.insert("ui-semibold".into(), font(bytes));
        semi.push("ui-semibold".to_string());
    }
    if let Some(bytes) = read_first(&regular) {
        fonts.font_data.insert("ui-regular".into(), font(bytes));
        proportional.push("ui-regular".to_string());
    }
    semi.extend(proportional.iter().cloned());
    semi.extend(fallbacks.iter().cloned());
    proportional.extend(fallbacks.iter().cloned());
    fonts.font_data.insert("jetbrains-mono".into(), std::sync::Arc::new(egui::FontData::from_static(JETBRAINS_MONO)));
    fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "jetbrains-mono".into());
    if let Some(bytes) = read_first(&mono_paths) {
        fonts.font_data.insert("ui-mono".into(), font(bytes));
        fonts.families.entry(FontFamily::Monospace).or_default().insert(1, "ui-mono".into());
    }
    fonts.families.insert(FontFamily::Proportional, proportional);
    fonts.families.insert(FontFamily::Name("semibold".into()), semi);
    ctx.set_fonts(fonts);
}

fn style_for(style: &mut egui::Style, p: &Palette) {
    use FontFamily::{Monospace, Proportional};
    style.text_styles = [
        (TextStyle::Small, FontId::new(11.5, Proportional)),
        (TextStyle::Body, FontId::new(13.0, Proportional)),
        (TextStyle::Button, FontId::new(13.0, Proportional)),
        (TextStyle::Heading, semibold(18.0)),
        (TextStyle::Monospace, FontId::new(12.5, Monospace)),
    ]
    .into();
    let s = &mut style.spacing;
    s.item_spacing = egui::vec2(8.0, 6.0);
    s.button_padding = egui::vec2(12.0, 4.0);
    s.interact_size = egui::vec2(36.0, 26.0);
    s.window_margin = egui::Margin::same(16);
    s.menu_margin = egui::Margin::same(6);
    s.combo_width = 180.0;
    s.icon_width = 15.0;
    s.icon_spacing = 6.0;

    let v: &mut Visuals = &mut style.visuals;
    *v = if p.dark { Visuals::dark() } else { Visuals::light() };
    v.panel_fill = p.background;
    v.window_fill = if p.dark { p.surface } else { p.background };
    v.extreme_bg_color = p.background;
    v.faint_bg_color = p.surface;
    v.code.bg_color = p.surface;
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = if p.dark { hex(0x1c3a63) } else { hex(0xddf4ff) };
    v.selection.stroke = Stroke::new(1.0f32, p.accent);
    v.text_cursor.stroke = Stroke::new(2.0f32, p.accent);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    v.window_stroke = Stroke::new(1.0f32, p.border);
    v.window_shadow = Shadow {
        offset: [0, 10],
        blur: 32,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { 140 } else { 45 }),
    };
    v.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { 120 } else { 35 }),
    };
    v.interact_cursor = Some(egui::CursorIcon::PointingHand);
    v.collapsing_header_frame = false;
    v.indent_has_left_vline = false;

    let button_bg = if p.dark { hex(0x21262d) } else { hex(0xf6f8fa) };
    let button_hover = if p.dark { hex(0x292e36) } else { hex(0xeef1f4) };
    let button_active = if p.dark { hex(0x31363e) } else { hex(0xe6eaef) };
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.background;
    w.noninteractive.weak_bg_fill = p.background;
    w.noninteractive.bg_stroke = Stroke::new(1.0f32, p.border_muted);
    w.noninteractive.fg_stroke = Stroke::new(1.0f32, p.text);
    w.noninteractive.corner_radius = CornerRadius::same(6);

    w.inactive.bg_fill = button_bg;
    w.inactive.weak_bg_fill = button_bg;
    w.inactive.bg_stroke = Stroke::new(1.0f32, p.border);
    w.inactive.fg_stroke = Stroke::new(1.0f32, p.text);
    w.inactive.corner_radius = CornerRadius::same(6);
    w.inactive.expansion = 0.0;

    w.hovered.bg_fill = button_hover;
    w.hovered.weak_bg_fill = button_hover;
    w.hovered.bg_stroke = Stroke::new(1.0f32, if p.dark { hex(0x8b949e) } else { hex(0xafb8c1) });
    w.hovered.fg_stroke = Stroke::new(1.0f32, p.text);
    w.hovered.corner_radius = CornerRadius::same(6);
    w.hovered.expansion = 0.0;

    w.active.bg_fill = button_active;
    w.active.weak_bg_fill = button_active;
    w.active.bg_stroke = Stroke::new(1.0f32, p.accent);
    w.active.fg_stroke = Stroke::new(1.0f32, p.text);
    w.active.corner_radius = CornerRadius::same(6);
    w.active.expansion = 0.0;

    w.open.bg_fill = button_hover;
    w.open.weak_bg_fill = button_hover;
    w.open.bg_stroke = Stroke::new(1.0f32, p.border);
    w.open.fg_stroke = Stroke::new(1.0f32, p.text);
    w.open.corner_radius = CornerRadius::same(6);
    w.open.expansion = 0.0;
}

/// Install light and dark styles and select the preferred theme.
pub fn apply(ctx: &egui::Context, theme: gd_models::ApplicationTheme, zoom: f32) {
    ctx.style_mut_of(egui::Theme::Light, |s| style_for(s, &Palette::LIGHT));
    ctx.style_mut_of(egui::Theme::Dark, |s| style_for(s, &Palette::DARK));
    ctx.set_theme(match theme {
        gd_models::ApplicationTheme::Light => egui::ThemePreference::Light,
        gd_models::ApplicationTheme::Dark => egui::ThemePreference::Dark,
        gd_models::ApplicationTheme::System => egui::ThemePreference::System,
    });
    if (ctx.zoom_factor() - zoom).abs() > f32::EPSILON {
        ctx.set_zoom_factor(zoom);
    }
}
