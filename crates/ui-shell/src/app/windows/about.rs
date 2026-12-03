//! About window, laid out as ConstructCraft's: the logo, the name, the version and what the app
//! is, centered; a card of facts (authors, version, license, repository); the credits.
//!
//! ```text
//! ┌──────────────────────────────────────────────┐
//! │ About StructureCraft                      ×  │
//! ├──────────────────────────────────────────────┤
//! │                   [logo]                     │
//! │               StructureCraft                 │
//! │                 (v0.1.0)                     │
//! │   Modeling, analysis and design of …         │
//! │ ┌──────────────────────────────────────────┐ │
//! │ │ Authors     Francis Rebouças  @francis…  │ │  each author links to their GitHub
//! │ │             Sergio Santos de Assis  @…   │ │
//! │ │ Version     0.1.0 · Windows · x86_64  [⧉] │ │  copies the version for bug reports
//! │ │ License     GPL-3.0-or-later             │ │
//! │ │ Repository  github.com/…/structurecraft  │ │
//! │ └──────────────────────────────────────────┘ │
//! │ CREDITS                                      │
//! │ Built with Rust, egui and wgpu · IBM Plex    │
//! │ early-stage notice                           │
//! ├──────────────────────────────────────────────┤
//! │                                     [Close]  │
//! └──────────────────────────────────────────────┘
//! ```

use super::*;
use crate::app::dialog::{self, Choice, Footer, Spec};
use crate::theme::semibold;
use egui::{Color32, Sense, Stroke, vec2};

/// One author of StructureCraft.
struct Author {
    name: &'static str,
    /// GitHub user name.
    github: &'static str,
}

/// The authors, in the order they are shown.
const AUTHORS: [Author; 2] = [
    Author {
        name: "Francis Rebouças",
        github: "francisreboucas",
    },
    Author {
        name: "Sergio Santos de Assis",
        github: "ssdeassis",
    },
];

/// Side of the logo (points).
const LOGO: f32 = 84.0;
/// Width of the name column of the facts card.
const LABEL: f32 = 110.0;
/// Space at the left and right of the rows of the card.
const ROW_PAD: f32 = 12.0;
/// How long "Copied" stays after a copy (seconds).
const COPIED_FOR: f64 = 2.0;

impl StructureApp {
    pub(crate) fn about_window(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let logo = self.logo_texture(ctx);
        let version = env!("CARGO_PKG_VERSION");
        let repo = env!("CARGO_PKG_REPOSITORY");
        let license = env!("CARGO_PKG_LICENSE");
        let platform = format!("{} · {}", os_name(), std::env::consts::ARCH);
        let title = t("ui.cmd.about");
        let spec = Spec {
            id: "about-dialog",
            title: &title,
            subtitle: "",
            width: 500.0,
            modal: true,
        };
        let choice = dialog::show(ctx, &spec, |ui| {
            let tk = crate::theme::of(ui);

            // ---- the app: logo, name, version and what it is, centered
            ui.vertical_centered(|ui| {
                ui.add_space(4.0);
                ui.add(egui::Image::new(&logo).fit_to_exact_size(vec2(LOGO, LOGO)));
                ui.add_space(6.0);
                ui.label(
                    RichText::new("StructureCraft")
                        .family(semibold())
                        .size(24.0)
                        .color(tk.text),
                );
                badge(
                    ui,
                    &format!("{} {version}", t("ui.about.version")),
                    tk.accent_text,
                );
                ui.add_space(8.0);
                ui.label(
                    RichText::new(t("ui.welcome.tagline"))
                        .size(13.5)
                        .color(tk.text),
                );
            });
            ui.add_space(14.0);

            // ---- the facts
            card(ui, |ui| {
                card_row(ui, 30.0 + 22.0 * AUTHORS.len() as f32, false, |ui| {
                    cell_label(ui, &t("ui.about.authors"));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        for a in &AUTHORS {
                            author(ui, a);
                        }
                    });
                });
                card_row(ui, 40.0, false, |ui| {
                    cell_label(ui, &t("ui.about.version"));
                    ui.label(RichText::new(format!("{version} · {platform}")).color(tk.text));
                    copy_version(ui, &t("ui.about.copy"), &t("ui.about.copied"), || {
                        format!(
                            "StructureCraft {version}\n{platform}\n{} · {license}",
                            l.tag()
                        )
                    });
                });
                card_row(ui, 40.0, false, |ui| {
                    cell_label(ui, &t("ui.about.license"));
                    ui.hyperlink_to(license, "https://www.gnu.org/licenses/gpl-3.0.html");
                });
                card_row(ui, 40.0, true, |ui| {
                    cell_label(ui, &t("ui.about.repo"));
                    ui.hyperlink_to(repo.trim_start_matches("https://"), repo);
                });
            });

            // ---- credits
            dialog::section(ui, &t("ui.about.credits"));
            for line in [t("ui.about.built_with"), t("ui.about.font_credit")] {
                ui.label(RichText::new(line).size(12.0).color(tk.text_weak));
            }
            ui.add_space(10.0);
            ui.add(
                egui::Label::new(
                    RichText::new(t("ui.about.early"))
                        .size(11.5)
                        .color(tk.text_faint),
                )
                .wrap(),
            );
            Footer {
                primary: t("ui.close"),
                ready: Ok(()),
                note: None,
                cancel: None,
                danger: false,
            }
        });
        if choice != Choice::Stay {
            self.about_open = false;
        }
    }
}

/// A rounded tag in `color` (the version under the name).
fn badge(ui: &mut Ui, text: &str, color: Color32) {
    let font = egui::FontId::new(11.0, semibold());
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, color);
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(14.0, 6.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, rect.height() / 2.0, color.gamma_multiply(0.14));
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, color);
}

/// A bordered card holding rows of facts ([`card_row`]).
fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let tk = crate::theme::of(ui);
    egui::Frame::new()
        .fill(tk.bg_input)
        .stroke(Stroke::new(1.0, tk.border))
        .corner_radius(8)
        .inner_margin(egui::Margin::same(1))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui);
        });
}

/// A row of the card, `height` tall, its cells laid out left to right and centered; a divider
/// follows unless it is the `last`.
fn card_row(ui: &mut Ui, height: f32, last: bool, add: impl FnOnce(&mut Ui)) {
    let tk = crate::theme::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let inner = rect.shrink2(vec2(ROW_PAD, 0.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing.x = 10.0;
    add(&mut child);
    if !last {
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, tk.border),
        );
    }
}

/// The name cell of a card row.
fn cell_label(ui: &mut Ui, text: &str) {
    let tk = crate::theme::of(ui);
    let h = ui.available_height();
    ui.allocate_ui_with_layout(
        vec2(LABEL, h),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_width(LABEL);
            ui.label(RichText::new(text).color(tk.text_weak));
        },
    );
}

/// An author: the name as a link to the GitHub profile, the user name muted beside it.
fn author(ui: &mut Ui, a: &Author) {
    let tk = crate::theme::of(ui);
    let url = format!("https://github.com/{}", a.github);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.hyperlink_to(a.name, &url).on_hover_text(&url);
        ui.label(
            RichText::new(format!("@{}", a.github))
                .size(12.0)
                .color(tk.text_faint),
        );
    });
}

/// A small copy button at the end of the version row; "Copied" for a moment after a click.
fn copy_version(ui: &mut Ui, tip: &str, copied: &str, info: impl FnOnce() -> String) {
    let tk = crate::theme::of(ui);
    let id = egui::Id::new(("about-dialog", "copied"));
    let now = ui.input(|i| i.time);
    let at: Option<f64> = ui.data(|d| d.get_temp(id));
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let (rect, r) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
        let hot = r.hovered();
        if hot {
            ui.painter()
                .rect_filled(rect, crate::theme::space::RADIUS as f32, tk.hover);
        }
        // two overlapping sheets
        let ink = Stroke::new(1.2, if hot { tk.text } else { tk.text_weak });
        let back = egui::Rect::from_min_size(rect.center() + vec2(-5.5, -5.5), vec2(8.0, 9.0));
        let front = back.translate(vec2(3.5, 3.0));
        ui.painter()
            .rect_stroke(back, 1.5, ink, egui::StrokeKind::Inside);
        ui.painter().rect_filled(front, 1.5, tk.bg_input);
        ui.painter()
            .rect_stroke(front, 1.5, ink, egui::StrokeKind::Inside);
        let r = r
            .on_hover_text(tip)
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if r.clicked() {
            ui.ctx().copy_text(info());
            ui.data_mut(|d| d.insert_temp(id, now));
        }
        if let Some(at) = at.filter(|at| now - at < COPIED_FOR) {
            ui.label(RichText::new(copied).size(12.0).color(tk.ok));
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(COPIED_FOR - (now - at)));
        }
    });
}

/// The operating system, as people name it.
fn os_name() -> &'static str {
    match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        "linux" => "Linux",
        other => other,
    }
}
