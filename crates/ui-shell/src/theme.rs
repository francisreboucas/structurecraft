//! Design tokens: every color, text size and spacing the app uses is decided here.
//!
//! Interface colors are *semantic* ([`Tokens`]): code asks for "the warning color", never for an
//! RGB value, and gets the right one for the light or the dark theme. Scene colors (members,
//! grids, diagrams, gizmo) live in [`scene`]; the viewport keeps a dark ground in both themes, as
//! most modeling tools do, so the model reads the same whatever the panels look like.
//!
//! The palette, the type (IBM Plex Sans, with a semibold weight for titles) and the widget
//! styles follow ConstructCraft's, so the two apps look like one family.
//!
//! A test in `app` fails if `Color32::from_rgb` (or `from_gray`/`from_rgba_*`) appears in any
//! other source file of the crate.

use std::sync::Arc;

use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow,
    Stroke, Style, TextStyle, Theme, ThemePreference, Ui,
};

/// Semantic interface colors for one theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tokens {
    /// Window ground, between panels.
    pub bg_app: Color32,
    /// Panels, ribbon and status bar.
    pub bg_panel: Color32,
    /// Text fields, dialog bodies, cards and table bodies.
    pub bg_input: Color32,
    /// Section headers, dialog footers, stripes in tables.
    pub bg_faint: Color32,
    /// Dividers and card borders.
    pub border: Color32,
    /// Borders of fields and secondary buttons.
    pub border_strong: Color32,
    pub text: Color32,
    /// Labels, units, hints.
    pub text_weak: Color32,
    /// Group captions, counts, placeholders.
    pub text_faint: Color32,
    /// Selection, focus, the active tab, the primary button.
    pub accent: Color32,
    /// Ground of a selected row.
    pub accent_soft: Color32,
    /// Text and links in the accent hue (readable on the panel).
    pub accent_text: Color32,
    /// Ground of a hovered row or button.
    pub hover: Color32,
    /// Ground of a pressed button.
    pub pressed: Color32,
    /// Check passes, results up to date.
    pub ok: Color32,
    /// Attention: ratio above 0.9, stale results, warnings.
    pub warn: Color32,
    /// Failures and validation errors.
    pub error: Color32,
    /// Agent proposals and the ghost preview (its own hue so it never reads as an error).
    pub agent: Color32,
    /// Live tool feedback (the active placement tool).
    pub tool: Color32,
}

pub const DARK: Tokens = Tokens {
    bg_app: Color32::from_rgb(0x17, 0x19, 0x1d),
    bg_panel: Color32::from_rgb(0x21, 0x24, 0x29),
    bg_input: Color32::from_rgb(0x1c, 0x1f, 0x23),
    bg_faint: Color32::from_rgb(0x2a, 0x2e, 0x34),
    border: Color32::from_rgb(0x38, 0x3d, 0x44),
    border_strong: Color32::from_rgb(0x4c, 0x53, 0x5c),
    text: Color32::from_rgb(0xe6, 0xe8, 0xeb),
    text_weak: Color32::from_rgb(0xae, 0xb4, 0xbc),
    text_faint: Color32::from_rgb(0x80, 0x87, 0x90),
    accent: Color32::from_rgb(0x4c, 0x8d, 0xf6),
    accent_soft: Color32::from_rgb(0x1f, 0x35, 0x57),
    accent_text: Color32::from_rgb(0x8c, 0xb8, 0xff),
    hover: Color32::from_rgb(0x2f, 0x33, 0x39),
    pressed: Color32::from_rgb(0x3a, 0x3f, 0x46),
    ok: Color32::from_rgb(0x4c, 0xc3, 0x8a),
    warn: Color32::from_rgb(0xe0, 0xa4, 0x3a),
    error: Color32::from_rgb(0xf0, 0x6a, 0x6a),
    agent: Color32::from_rgb(0xc0, 0x84, 0xfc),
    tool: Color32::from_rgb(0x50, 0xc8, 0xf0),
};

pub const LIGHT: Tokens = Tokens {
    bg_app: Color32::from_rgb(0xe9, 0xeb, 0xef),
    bg_panel: Color32::from_rgb(0xf7, 0xf8, 0xfa),
    bg_input: Color32::WHITE,
    bg_faint: Color32::from_rgb(0xef, 0xf1, 0xf4),
    border: Color32::from_rgb(0xd9, 0xdc, 0xe1),
    border_strong: Color32::from_rgb(0xb8, 0xbe, 0xc6),
    text: Color32::from_rgb(0x1f, 0x23, 0x28),
    text_weak: Color32::from_rgb(0x5b, 0x63, 0x6e),
    text_faint: Color32::from_rgb(0x8a, 0x92, 0x9c),
    accent: Color32::from_rgb(0x1f, 0x6f, 0xeb),
    accent_soft: Color32::from_rgb(0xdc, 0xe9, 0xfd),
    accent_text: Color32::from_rgb(0x12, 0x4f, 0xb8),
    hover: Color32::from_rgb(0xe6, 0xe9, 0xed),
    pressed: Color32::from_rgb(0xd6, 0xdb, 0xe1),
    ok: Color32::from_rgb(0x1e, 0x8a, 0x4c),
    warn: Color32::from_rgb(0xb2, 0x6b, 0x00),
    error: Color32::from_rgb(0xc9, 0x2a, 0x2a),
    agent: Color32::from_rgb(0x82, 0x50, 0xdf),
    tool: Color32::from_rgb(0x09, 0x69, 0xda),
};

/// Tokens of the theme `ui` is drawn with.
pub fn of(ui: &Ui) -> &'static Tokens {
    for_dark(ui.visuals().dark_mode)
}

/// Tokens of the theme the context currently uses.
pub fn of_ctx(ctx: &Context) -> &'static Tokens {
    for_dark(ctx.theme() == Theme::Dark)
}

pub fn for_dark(dark: bool) -> &'static Tokens {
    if dark { &DARK } else { &LIGHT }
}

/// Spacing grid (multiples of 4 px).
pub mod space {
    /// Inner margin of a panel.
    pub const PANEL: f32 = 8.0;
    /// Between groups of controls.
    pub const GROUP: f32 = 12.0;
    /// Height of a tree or table row.
    pub const ROW: f32 = 22.0;
    /// Height of a text field or button.
    pub const FIELD: f32 = 28.0;
    /// Corner radius of fields and buttons.
    pub const RADIUS: u8 = 5;
}

/// Text sizes.
pub mod text {
    pub const BODY: f32 = 13.5;
    pub const SMALL: f32 = 11.5;
    pub const HEADING: f32 = 16.0;
    pub const MONO: f32 = 12.5;
}

/// The semibold weight of the interface font, for titles, labels of form fields and emphasis.
pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

/// Installs the fonts and the light and dark styles on the context; call once at start-up.
pub fn install(ctx: &Context) {
    ctx.set_fonts(fonts());
    ctx.style_mut_of(Theme::Dark, |s| style(s, &DARK));
    ctx.style_mut_of(Theme::Light, |s| style(s, &LIGHT));
}

/// IBM Plex Sans (regular and semibold) and Plex Mono first; egui's bundled fonts stay as
/// fallbacks for symbols and emoji.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let font = |bytes: &'static [u8]| Arc::new(FontData::from_static(bytes));
    fonts.font_data.insert(
        "plex-sans".into(),
        font(include_bytes!(
            "../../../assets/fonts/IBMPlexSans-Regular.ttf"
        )),
    );
    fonts.font_data.insert(
        "plex-sans-semibold".into(),
        font(include_bytes!(
            "../../../assets/fonts/IBMPlexSans-SemiBold.ttf"
        )),
    );
    fonts.font_data.insert(
        "plex-mono".into(),
        font(include_bytes!(
            "../../../assets/fonts/IBMPlexMono-Regular.ttf"
        )),
    );
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "plex-mono".into());
    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    proportional.insert(0, "plex-sans".into());
    let mut semibold_family = vec!["plex-sans-semibold".to_string()];
    semibold_family.extend(proportional[1..].iter().cloned());
    fonts.families.insert(semibold(), semibold_family);
    fonts
}

fn style(s: &mut Style, t: &Tokens) {
    use FontFamily::{Monospace, Proportional};
    s.text_styles = [
        (TextStyle::Small, FontId::new(text::SMALL, Proportional)),
        (TextStyle::Body, FontId::new(text::BODY, Proportional)),
        (TextStyle::Button, FontId::new(text::BODY, Proportional)),
        (TextStyle::Heading, FontId::new(text::HEADING, semibold())),
        (TextStyle::Monospace, FontId::new(text::MONO, Monospace)),
    ]
    .into();
    let sp = &mut s.spacing;
    sp.item_spacing = egui::vec2(8.0, 6.0);
    sp.button_padding = egui::vec2(8.0, 4.0);
    sp.interact_size = egui::vec2(36.0, 24.0);
    sp.menu_margin = Margin::same(6);
    sp.window_margin = Margin::same(space::GROUP as i8);
    sp.indent = 16.0;
    sp.combo_height = 320.0;

    let v = &mut s.visuals;
    let r = CornerRadius::same(space::RADIUS);
    v.override_text_color = None;
    v.panel_fill = t.bg_panel;
    v.window_fill = t.bg_panel;
    v.window_stroke = Stroke::new(1.0, t.border);
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(6);
    v.window_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(36),
    };
    v.popup_shadow = Shadow {
        offset: [0, 3],
        blur: 10,
        spread: 0,
        color: Color32::from_black_alpha(30),
    };
    v.faint_bg_color = t.bg_faint;
    v.extreme_bg_color = t.bg_input;
    v.text_edit_bg_color = Some(t.bg_input);
    v.code_bg_color = t.bg_faint;
    v.hyperlink_color = t.accent_text;
    v.warn_fg_color = t.warn;
    v.error_fg_color = t.error;
    v.selection.bg_fill = t.accent_soft;
    v.selection.stroke = Stroke::new(1.0, t.accent_text);
    v.indent_has_left_vline = false;
    v.collapsing_header_frame = false;

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = t.bg_panel;
    w.noninteractive.weak_bg_fill = t.bg_panel;
    w.noninteractive.bg_stroke = Stroke::new(1.0, t.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, t.text);
    w.noninteractive.corner_radius = r;

    w.inactive.bg_fill = t.bg_input;
    w.inactive.weak_bg_fill = Color32::TRANSPARENT;
    w.inactive.bg_stroke = Stroke::new(1.0, t.border);
    w.inactive.fg_stroke = Stroke::new(1.0, t.text);
    w.inactive.corner_radius = r;

    for (st, fill) in [
        (&mut w.hovered, t.hover),
        (&mut w.active, t.pressed),
        (&mut w.open, t.hover),
    ] {
        st.bg_fill = fill;
        st.weak_bg_fill = fill;
        st.bg_stroke = Stroke::new(1.0, t.border_strong);
        st.fg_stroke = Stroke::new(1.0, t.text);
        st.corner_radius = r;
        st.expansion = 0.0;
    }
}

/// Fields of a form: a visible border, the accent on hover and while a list is open (the
/// panels draw their inputs quietly; a form shows what can be typed in).
pub fn framed(ui: &mut Ui) {
    let t = of(ui);
    let field = ui.visuals().extreme_bg_color;
    let w = &mut ui.visuals_mut().widgets;
    w.inactive.bg_stroke = Stroke::new(1.0, t.border_strong);
    w.inactive.weak_bg_fill = field;
    w.hovered.bg_stroke = Stroke::new(1.0, t.accent);
    w.hovered.weak_bg_fill = field;
    w.open.bg_stroke = Stroke::new(1.0, t.accent);
    w.open.weak_bg_fill = field;
}

/// The dock style (panel tabs) matching the theme.
pub fn dock_style(style: &Style) -> egui_dock::Style {
    let t = for_dark(style.visuals.dark_mode);
    let mut s = egui_dock::Style::from_egui(style);
    s.main_surface_border_stroke = Stroke::NONE;
    s.separator.width = 4.0;
    s.separator.color_idle = t.bg_app;
    s.separator.color_hovered = t.border_strong;
    s.separator.color_dragged = t.accent;
    s.tab_bar.bg_fill = t.bg_faint;
    s.tab_bar.height = 32.0;
    s.tab_bar.hline_color = t.border;
    s.tab_bar.corner_radius = CornerRadius::ZERO;
    s.tab.spacing = 2.0;
    s.tab.minimum_width = Some(90.0);
    s.tab.hline_below_active_tab_name = false;
    let radius = CornerRadius {
        nw: 5,
        ne: 5,
        sw: 0,
        se: 0,
    };
    let tab = |bg: Color32, text: Color32, outline: Color32| egui_dock::TabInteractionStyle {
        outline_color: outline,
        corner_radius: radius,
        bg_fill: bg,
        text_color: text,
    };
    s.tab.inactive = tab(t.bg_faint, t.text_weak, Color32::TRANSPARENT);
    s.tab.inactive_with_kb_focus = s.tab.inactive.clone();
    s.tab.hovered = tab(t.hover, t.text, Color32::TRANSPARENT);
    s.tab.active = tab(t.bg_panel, t.text, t.border);
    s.tab.active_with_kb_focus = s.tab.active.clone();
    s.tab.focused = tab(t.bg_panel, t.accent_text, t.border);
    s.tab.focused_with_kb_focus = s.tab.focused.clone();
    s.tab.tab_body.bg_fill = t.bg_panel;
    s.tab.tab_body.stroke = Stroke::new(1.0, t.border);
    s.tab.tab_body.corner_radius = CornerRadius::ZERO;
    s.tab.tab_body.inner_margin = Margin::ZERO;
    s.buttons.close_tab_color = t.text_faint;
    s.buttons.close_tab_active_color = t.text;
    s.buttons.close_tab_bg_fill = t.pressed;
    // a hidden tab bar is a vertical strip of tabs (see `app::workspace`): no triangle to bring
    // the bar back (the group's context menu does it); its top margin still drags the panel
    s.buttons.show_tab_bar_size = 0.0;
    s.buttons.show_tab_bar_hover_expand = 0.0;
    s.tab.tab_body.hidden_tab_bar_drag_height = Some(6.0);
    s.overlay.selection_color = t.accent.gamma_multiply(0.35);
    s
}

/// Overlay colors: dialog shadows and the backdrop behind modal dialogs.
pub mod overlay {
    use egui::Color32;

    pub const SHADOW: Color32 = Color32::from_black_alpha(90);
    pub const BACKDROP: Color32 = Color32::from_black_alpha(110);
}

/// Theme preference saved in the app storage.
pub fn parse_pref(s: &str) -> Option<ThemePreference> {
    match s {
        "dark" => Some(ThemePreference::Dark),
        "light" => Some(ThemePreference::Light),
        "system" => Some(ThemePreference::System),
        _ => None,
    }
}

pub fn pref_tag(p: ThemePreference) -> &'static str {
    match p {
        ThemePreference::Dark => "dark",
        ThemePreference::Light => "light",
        ThemePreference::System => "system",
    }
}

/// Colors of the model drawing (3D viewport and 2D views).
pub mod scene {
    use egui::Color32;

    pub const BG_3D: Color32 = Color32::from_rgb(38, 44, 54);
    pub const BG_2D: Color32 = Color32::from_rgb(34, 38, 46);
    /// A drawing sheet as it prints.
    pub const PAPER: Color32 = Color32::WHITE;
    pub const PAPER_INK: Color32 = Color32::BLACK;
    /// Text drawn on the scene ground.
    pub const INK: Color32 = Color32::WHITE;
    pub const INK_SOFT: Color32 = Color32::from_gray(220);
    /// Dark text on light chips (gizmo labels).
    pub const INK_DARK: Color32 = Color32::from_gray(20);
    pub const OUTLINE: Color32 = Color32::BLACK;
    pub const LABEL_BG: Color32 = Color32::from_black_alpha(150);
    pub const LEGEND_BG: Color32 = Color32::from_black_alpha(160);
    pub const GIZMO_IDLE: Color32 = Color32::from_rgba_premultiplied(10, 10, 10, 10);
    pub const GIZMO_HOVER: Color32 = Color32::from_rgba_premultiplied(28, 28, 28, 28);
    pub const GIZMO_BUTTON: Color32 = Color32::from_rgba_premultiplied(14, 14, 14, 14);
    pub const GIZMO_BUTTON_HOVER: Color32 = Color32::from_rgba_premultiplied(40, 40, 40, 40);

    pub const STEEL: Color32 = Color32::from_rgb(112, 146, 182);
    pub const CONCRETE: Color32 = Color32::from_rgb(178, 172, 162);
    pub const SELECTED: Color32 = Color32::from_rgb(255, 196, 0);
    pub const ERROR_EDGE: Color32 = Color32::from_rgb(235, 60, 50);
    pub const NOT_CHECKED: Color32 = Color32::from_gray(120);
    pub const NODE_FILL: Color32 = Color32::from_gray(30);
    pub const CONNECTION: Color32 = Color32::from_rgb(240, 150, 40);
    /// Thumbnail backgrounds (top and bottom of the gradient) in the dark and light themes.
    pub const THUMB_DARK: [Color32; 2] =
        [Color32::from_rgb(44, 50, 60), Color32::from_rgb(30, 34, 41)];
    pub const THUMB_LIGHT: [Color32; 2] = [
        Color32::from_rgb(250, 251, 253),
        Color32::from_rgb(222, 227, 234),
    ];

    /// Agent proposal preview: elements added or changed, and elements removed.
    pub const GHOST_NEW_EDGE: Color32 = Color32::from_rgb(255, 170, 60);
    pub const GHOST_DEL_EDGE: Color32 = Color32::from_rgb(230, 60, 60);

    pub const GROUND_GRID: Color32 = Color32::from_rgb(52, 60, 72);
    pub const GRID: Color32 = Color32::from_rgb(120, 150, 185);
    /// The grid repeated on the upper levels and the vertical guides at its crossings.
    pub const GRID_UPPER: Color32 = Color32::from_rgb(78, 98, 124);
    pub const GRID_VERTICAL: Color32 = Color32::from_rgb(58, 72, 92);
    pub const LEVEL_OUTLINE: Color32 = Color32::from_rgb(90, 120, 150);
    pub const LEVEL_LABEL: Color32 = Color32::from_rgb(140, 170, 200);
    pub const LEVEL_2D: Color32 = Color32::from_rgb(110, 170, 150);
    pub const SNAP: Color32 = Color32::from_rgb(80, 220, 255);
    /// Roofs (RFC 0015) in plans: their outline and mark.
    pub const ROOF_2D: Color32 = Color32::from_rgb(120, 170, 220);
    /// The target of a snapped grid crossing, apart from the ordinary snap.
    pub const NODE_TARGET: Color32 = Color32::from_rgb(255, 152, 0);
    /// Annotations of the 2D views (RFC 0016), and those that lost what they were on.
    pub const NOTE: Color32 = Color32::from_rgb(214, 208, 178);
    pub const NOTE_LOOSE: Color32 = Color32::from_rgb(240, 120, 60);
    /// Lines of a level's reference drawing (DXF/DWG) whose layer has no colour of its own.
    pub const UNDERLAY: Color32 = Color32::from_rgb(170, 176, 186);

    /// Utilization ratio bands: > 1.0, > 0.9, > 0.7, the rest.
    pub const UTIL_FAIL: Color32 = Color32::from_rgb(214, 50, 48);
    pub const UTIL_HIGH: Color32 = Color32::from_rgb(235, 130, 40);
    pub const UTIL_MID: Color32 = Color32::from_rgb(222, 200, 60);
    pub const UTIL_OK: Color32 = Color32::from_rgb(80, 175, 95);

    /// The wireframe: members as lines, its joints and supports.
    pub const STICK: Color32 = Color32::from_rgb(190, 204, 219);
    pub const JOINT: Color32 = Color32::from_rgb(132, 152, 172);
    pub const SUPPORT: Color32 = Color32::from_rgb(150, 170, 190);
    pub const SUPPORT_FILL: Color32 = Color32::from_rgb(70, 84, 98);
    /// The deformed shape.
    pub const DEFORMED: Color32 = Color32::from_rgb(64, 214, 200);

    /// Load arrows by case: dead (G), live (Q), others.
    pub const LOAD_DEAD: Color32 = Color32::from_rgb(200, 160, 110);
    pub const LOAD_LIVE: Color32 = Color32::from_rgb(110, 170, 240);
    pub const LOAD_OTHER: Color32 = Color32::from_rgb(120, 220, 180);

    pub const DIAGRAM_MOMENT: Color32 = Color32::from_rgb(240, 110, 90);
    pub const DIAGRAM_SHEAR: Color32 = Color32::from_rgb(110, 200, 140);
    pub const DIAGRAM_AXIAL: Color32 = Color32::from_rgb(200, 140, 240);

    pub const AXIS_X: Color32 = Color32::from_rgb(232, 76, 76);
    pub const AXIS_Y: Color32 = Color32::from_rgb(110, 200, 80);
    pub const AXIS_Z: Color32 = Color32::from_rgb(70, 140, 245);
    pub const GIZMO_INK: Color32 = Color32::from_gray(225);
    pub const GIZMO_TINT: Color32 = Color32::from_rgb(90, 150, 230);

    /// Utilization ratio color: green → yellow → orange → red.
    pub fn utilization(u: f64) -> Color32 {
        if u > 1.0 {
            UTIL_FAIL
        } else if u > 0.9 {
            UTIL_HIGH
        } else if u > 0.7 {
            UTIL_MID
        } else {
            UTIL_OK
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG relative luminance contrast ratio.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let lum = |c: Color32| {
            let ch = |v: u8| {
                let v = v as f32 / 255.0;
                if v <= 0.03928 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
        };
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn text_is_readable_in_both_themes() {
        for t in [&DARK, &LIGHT] {
            assert!(contrast(t.text, t.bg_panel) >= 7.0);
            assert!(contrast(t.text_weak, t.bg_panel) >= 4.5);
            for c in [t.ok, t.warn, t.error, t.accent, t.agent, t.tool] {
                assert!(contrast(c, t.bg_panel) >= 3.0, "{c:?}");
            }
        }
    }

    #[test]
    fn theme_pref_round_trips() {
        for p in [
            ThemePreference::Dark,
            ThemePreference::Light,
            ThemePreference::System,
        ] {
            assert_eq!(parse_pref(pref_tag(p)), Some(p));
        }
    }
}
