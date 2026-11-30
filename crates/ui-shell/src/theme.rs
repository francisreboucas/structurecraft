//! Design tokens: every color, text size and spacing the app uses is decided here.
//!
//! Interface colors are *semantic* ([`Tokens`]): code asks for "the warning color", never for an
//! RGB value, and gets the right one for the light or the dark theme. Scene colors (members,
//! grids, diagrams, gizmo) live in [`scene`]; the viewport keeps a dark ground in both themes, as
//! most modeling tools do, so the model reads the same whatever the panels look like.
//!
//! A test in `app` fails if `Color32::from_rgb` (or `from_gray`/`from_rgba_*`) appears in any
//! other source file of the crate.

use egui::{
    Color32, Context, CornerRadius, FontFamily, FontId, Stroke, Style, TextStyle, Theme,
    ThemePreference, Ui,
};

/// Semantic interface colors for one theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tokens {
    /// Window ground, between panels.
    pub bg_app: Color32,
    /// Panels, ribbon and status bar.
    pub bg_panel: Color32,
    /// Text fields and table bodies.
    pub bg_input: Color32,
    /// Stripes in tables and hovered rows.
    pub bg_faint: Color32,
    /// Dividers and field borders.
    pub border: Color32,
    pub text: Color32,
    /// Labels, units, hints.
    pub text_weak: Color32,
    /// Selection, focus, the active tab.
    pub accent: Color32,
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
    bg_app: Color32::from_rgb(0x1e, 0x1f, 0x22),
    bg_panel: Color32::from_rgb(0x26, 0x28, 0x2c),
    bg_input: Color32::from_rgb(0x1a, 0x1b, 0x1e),
    bg_faint: Color32::from_rgb(0x2c, 0x2f, 0x34),
    border: Color32::from_rgb(0x3a, 0x3d, 0x43),
    text: Color32::from_rgb(0xe6, 0xe7, 0xe9),
    text_weak: Color32::from_rgb(0x9e, 0xa3, 0xaa),
    accent: Color32::from_rgb(0x3d, 0x8b, 0xfd),
    ok: Color32::from_rgb(0x4c, 0xb8, 0x72),
    warn: Color32::from_rgb(0xe3, 0xa3, 0x3b),
    error: Color32::from_rgb(0xe5, 0x53, 0x4b),
    agent: Color32::from_rgb(0xc0, 0x84, 0xfc),
    tool: Color32::from_rgb(0x50, 0xc8, 0xf0),
};

pub const LIGHT: Tokens = Tokens {
    bg_app: Color32::from_rgb(0xe9, 0xeb, 0xee),
    bg_panel: Color32::from_rgb(0xf6, 0xf7, 0xf9),
    bg_input: Color32::from_rgb(0xff, 0xff, 0xff),
    bg_faint: Color32::from_rgb(0xee, 0xf0, 0xf3),
    border: Color32::from_rgb(0xd3, 0xd7, 0xdd),
    text: Color32::from_rgb(0x1d, 0x20, 0x25),
    text_weak: Color32::from_rgb(0x5f, 0x66, 0x70),
    accent: Color32::from_rgb(0x1f, 0x6f, 0xeb),
    ok: Color32::from_rgb(0x1f, 0x88, 0x3d),
    warn: Color32::from_rgb(0x9a, 0x67, 0x00),
    error: Color32::from_rgb(0xcf, 0x22, 0x2e),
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
    pub const FIELD: f32 = 24.0;
    /// Corner radius of fields and buttons.
    pub const RADIUS: u8 = 4;
}

/// Text sizes.
pub mod text {
    pub const BODY: f32 = 13.0;
    pub const SMALL: f32 = 11.0;
    pub const HEADING: f32 = 15.0;
    pub const MONO: f32 = 12.5;
}

/// Installs the light and dark styles on the context; call once at start-up.
pub fn install(ctx: &Context) {
    ctx.style_mut_of(Theme::Dark, |s| style(s, &DARK));
    ctx.style_mut_of(Theme::Light, |s| style(s, &LIGHT));
}

fn style(s: &mut Style, t: &Tokens) {
    use FontFamily::{Monospace, Proportional};
    s.text_styles = [
        (TextStyle::Small, FontId::new(text::SMALL, Proportional)),
        (TextStyle::Body, FontId::new(text::BODY, Proportional)),
        (TextStyle::Button, FontId::new(text::BODY, Proportional)),
        (TextStyle::Heading, FontId::new(text::HEADING, Proportional)),
        (TextStyle::Monospace, FontId::new(text::MONO, Monospace)),
    ]
    .into();
    let sp = &mut s.spacing;
    sp.item_spacing = egui::vec2(6.0, 4.0);
    sp.button_padding = egui::vec2(8.0, 3.0);
    sp.interact_size.y = space::ROW;
    sp.menu_margin = egui::Margin::same(6);
    sp.window_margin = egui::Margin::same(space::GROUP as i8);
    sp.indent = 16.0;

    let v = &mut s.visuals;
    let radius = CornerRadius::same(space::RADIUS);
    v.panel_fill = t.bg_panel;
    v.window_fill = t.bg_panel;
    v.window_stroke = Stroke::new(1.0, t.border);
    v.window_corner_radius = CornerRadius::same(6);
    v.menu_corner_radius = CornerRadius::same(6);
    v.extreme_bg_color = t.bg_input;
    v.text_edit_bg_color = Some(t.bg_input);
    v.faint_bg_color = t.bg_faint;
    v.code_bg_color = t.bg_faint;
    v.hyperlink_color = t.accent;
    v.warn_fg_color = t.warn;
    v.error_fg_color = t.error;
    v.override_text_color = None;
    v.selection.bg_fill = t
        .accent
        .gamma_multiply(if v.dark_mode { 0.55 } else { 0.35 });
    v.selection.stroke = Stroke::new(1.0, t.text);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = t.bg_panel;
    w.noninteractive.weak_bg_fill = t.bg_panel;
    w.noninteractive.bg_stroke = Stroke::new(1.0, t.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, t.text);
    for (st, k) in [
        (&mut w.inactive, 0.0),
        (&mut w.hovered, 1.0),
        (&mut w.active, 2.0),
        (&mut w.open, 1.0),
    ] {
        st.corner_radius = radius;
        st.fg_stroke = Stroke::new(1.0, t.text);
        let lift = |c: Color32| {
            let d = (k * 10.0) as u8;
            if v.dark_mode {
                Color32::from_rgb(
                    c.r().saturating_add(d),
                    c.g().saturating_add(d),
                    c.b().saturating_add(d),
                )
            } else {
                Color32::from_rgb(
                    c.r().saturating_sub(d),
                    c.g().saturating_sub(d),
                    c.b().saturating_sub(d),
                )
            }
        };
        st.bg_fill = lift(t.bg_faint);
        st.weak_bg_fill = if k == 0.0 {
            t.bg_faint
        } else {
            lift(t.bg_faint)
        };
        st.bg_stroke = if k == 0.0 {
            Stroke::new(1.0, t.border)
        } else {
            Stroke::new(1.0, t.accent.gamma_multiply(0.8))
        };
    }
    v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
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
    /// Text drawn on the scene ground.
    pub const INK: Color32 = Color32::WHITE;
    pub const INK_SOFT: Color32 = Color32::from_gray(220);
    /// Dark text on light chips (gizmo labels).
    pub const INK_DARK: Color32 = Color32::from_gray(20);
    pub const OUTLINE: Color32 = Color32::BLACK;
    pub const LABEL_BG: Color32 = Color32::from_black_alpha(150);
    pub const LEGEND_BG: Color32 = Color32::from_black_alpha(160);
    /// Silhouette edges of shaded members.
    pub const EDGE_SHADE: Color32 = Color32::from_black_alpha(90);
    pub const GIZMO_IDLE: Color32 = Color32::from_rgba_premultiplied(10, 10, 10, 10);
    pub const GIZMO_HOVER: Color32 = Color32::from_rgba_premultiplied(28, 28, 28, 28);
    pub const GIZMO_BUTTON: Color32 = Color32::from_rgba_premultiplied(14, 14, 14, 14);
    pub const GIZMO_BUTTON_HOVER: Color32 = Color32::from_rgba_premultiplied(40, 40, 40, 40);

    pub const STEEL: Color32 = Color32::from_rgb(112, 146, 182);
    pub const CONCRETE: Color32 = Color32::from_rgb(178, 172, 162);
    pub const SELECTED: Color32 = Color32::from_rgb(255, 196, 0);
    pub const SELECTED_EDGE: Color32 = Color32::from_rgb(255, 230, 120);
    pub const ERROR_EDGE: Color32 = Color32::from_rgb(235, 60, 50);
    pub const NOT_CHECKED: Color32 = Color32::from_gray(120);
    pub const NODE_FILL: Color32 = Color32::from_gray(30);
    pub const CONNECTION: Color32 = Color32::from_rgb(240, 150, 40);
    /// Connection pieces: plates and angles, bolts and nuts, welds, anchor rods, and
    /// cladding panels.
    pub const PLATE: Color32 = Color32::from_rgb(176, 184, 196);
    pub const BOLT: Color32 = Color32::from_rgb(214, 140, 40);
    pub const WELD: Color32 = Color32::from_rgb(150, 70, 50);
    pub const ANCHOR: Color32 = Color32::from_rgb(95, 100, 110);
    pub const PANEL: Color32 = Color32::from_rgb(208, 214, 220);
    /// Edges of the depth-buffered solids.
    pub const SOLID_EDGE: Color32 = Color32::from_rgba_premultiplied(6, 8, 12, 150);
    /// Thumbnail backgrounds (top and bottom of the gradient) in the dark and light themes,
    /// and the thumbnails' edges.
    pub const THUMB_DARK: [Color32; 2] =
        [Color32::from_rgb(44, 50, 60), Color32::from_rgb(30, 34, 41)];
    pub const THUMB_LIGHT: [Color32; 2] = [
        Color32::from_rgb(250, 251, 253),
        Color32::from_rgb(222, 227, 234),
    ];
    pub const THUMB_EDGE: Color32 = Color32::from_black_alpha(110);

    /// Agent proposal preview: elements added or changed, and elements removed.
    pub const GHOST_NEW: Color32 = Color32::from_rgba_premultiplied(200, 110, 20, 150);
    pub const GHOST_NEW_EDGE: Color32 = Color32::from_rgb(255, 170, 60);
    pub const GHOST_DEL: Color32 = Color32::from_rgba_premultiplied(160, 20, 20, 120);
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

    /// Utilization ratio bands: > 1.0, > 0.9, > 0.7, the rest.
    pub const UTIL_FAIL: Color32 = Color32::from_rgb(214, 50, 48);
    pub const UTIL_HIGH: Color32 = Color32::from_rgb(235, 130, 40);
    pub const UTIL_MID: Color32 = Color32::from_rgb(222, 200, 60);
    pub const UTIL_OK: Color32 = Color32::from_rgb(80, 175, 95);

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
