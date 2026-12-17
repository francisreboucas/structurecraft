//! The analysis model in the views: the bar at the bottom of the 3D view and of the plans and
//! elevations that turns the wireframe and the deformed shape on, with the scale of the
//! displacements and the combination they come from.

use super::*;
use crate::icons::{self, Icon, IconSize, Tones};
use crate::stick::{self, Deformed, DeformedView};

/// The deformed shape and what it was made from. The results are held, not only their address,
/// so that other results at the same address are not taken for them.
pub(crate) struct Cached {
    results: std::sync::Arc<app_api::AnalysisResults>,
    revision: u64,
    combination: Option<String>,
    shape: Option<Deformed>,
}

impl Cached {
    /// The shape to draw, at the scale chosen or the automatic one.
    pub(crate) fn view(&self, scale: Option<f64>) -> Option<DeformedView<'_>> {
        let shape = self.shape.as_ref()?;
        Some(DeformedView {
            shape,
            scale: shape.scale(scale),
        })
    }
}

impl StructureApp {
    /// Makes the deformed shape again when the results, the model or the combination changed.
    pub(crate) fn sync_deformed(&mut self) {
        let (Some(s), Some(res), true) = (&self.session, &self.results, self.view.deformed) else {
            self.deformed = None;
            return;
        };
        let revision = s.model().revision;
        let fresh = self.deformed.as_ref().is_some_and(|c| {
            std::sync::Arc::ptr_eq(&c.results, res)
                && c.revision == revision
                && c.combination == self.deformed_combo
        });
        if !fresh {
            self.deformed = Some(Cached {
                results: res.clone(),
                revision,
                combination: self.deformed_combo.clone(),
                shape: Deformed::new(s.model(), res, self.deformed_combo.as_deref()),
            });
        }
    }

    /// The deformed shape to draw, with its scale.
    fn deformed_view(&self) -> Option<DeformedView<'_>> {
        self.deformed.as_ref()?.view(self.view.deformed_scale)
    }

    /// The deformed shape's row of the legend; empty when it is not shown.
    pub(crate) fn deformed_legend(&self) -> String {
        let Some(d) = self.deformed_view() else {
            return String::new();
        };
        let fmt = self.fmt();
        tra(
            self.locale,
            "ui.legend.deformed",
            &[
                ("scale", &stick::scale_text(&fmt, d.scale)),
                ("max", &fmt.quantity(Quantity::Deflection, d.shape.max)),
            ],
        )
    }

    /// The bar at the bottom of a model view.
    pub(crate) fn analysis_bar(&mut self, ui: &mut Ui, rect: egui::Rect) {
        const H: f32 = 36.0;
        let l = self.locale;
        let t = crate::theme::of(ui);
        // centred with the width it had in the last frame
        let width_id = egui::Id::new("analysis-bar-width");
        let width: f32 = ui.data(|d| d.get_temp(width_id)).unwrap_or(80.0);
        let min = egui::pos2(
            (rect.center().x - width / 2.0).max(rect.left() + 8.0),
            rect.bottom() - H - 10.0,
        );
        let area = egui::Rect::from_min_size(min, egui::vec2(width.max(600.0), H));
        let has_shape = self.results.as_ref().is_some_and(|r| !r.nodes.is_empty());
        let mut action = None;
        let inner = ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            ui.set_clip_rect(rect.intersect(ui.clip_rect()));
            egui::Frame::NONE
                .fill(t.bg_panel)
                .stroke(egui::Stroke::new(1.0, t.border_strong))
                .corner_radius(6.0)
                .inner_margin(egui::Margin::same(4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (icon, on, enabled, a) in [
                            (
                                Icon::Wireframe,
                                self.view.wireframe,
                                true,
                                Action::ToggleWireframe,
                            ),
                            (
                                Icon::Deformed,
                                self.view.deformed,
                                has_shape || self.view.deformed,
                                Action::ToggleDeformed,
                            ),
                        ] {
                            let r = ui.add_enabled(
                                enabled,
                                egui::Button::selectable(on, "").min_size(egui::vec2(28.0, 28.0)),
                            );
                            icons::paint(
                                ui.painter(),
                                r.rect.center(),
                                icon,
                                IconSize::Small,
                                Tones::of(ui.visuals(), enabled, on),
                                None,
                            );
                            let name = commands::get(&a).map(|c| c.title(l)).unwrap_or_default();
                            let r = r
                                .on_hover_text(name)
                                .on_disabled_hover_text(tr(l, "ui.deformed.no_results"));
                            if r.clicked() {
                                action = Some(a);
                            }
                        }
                        if self.deformed_view().is_some() {
                            self.deformed_scale_menu(ui);
                            self.deformed_combination_menu(ui);
                        } else if self.view.deformed && self.results.is_some() {
                            ui.colored_label(t.warn, tr(l, "ui.deformed.no_results"));
                        }
                    });
                })
                .response
                .rect
                .width()
        });
        if (inner.inner - width).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(width_id, inner.inner));
            ui.ctx().request_repaint();
        }
        if let Some(a) = action {
            let ctx = ui.ctx().clone();
            self.dispatch(&ctx, a);
        }
    }

    /// The scale of the displacements: automatic, one of the usual ones, or any by the slider.
    fn deformed_scale_menu(&mut self, ui: &mut Ui) {
        let l = self.locale;
        let fmt = self.fmt();
        let Some(now) = self.deformed_view().map(|d| d.scale) else {
            return;
        };
        let r = drop_button(ui, &stick::scale_text(&fmt, now))
            .on_hover_text(tr(l, "ui.deformed.scale_tip"));
        egui::Popup::menu(&r)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_min_width(200.0);
                let chosen = &mut self.view.deformed_scale;
                if ui
                    .selectable_label(chosen.is_none(), tr(l, "ui.deformed.auto"))
                    .clicked()
                {
                    *chosen = None;
                    ui.close();
                }
                for k in stick::SCALES {
                    if ui
                        .selectable_label(*chosen == Some(k), stick::scale_text(&fmt, k))
                        .clicked()
                    {
                        *chosen = Some(k);
                        ui.close();
                    }
                }
                ui.separator();
                crate::theme::framed(ui);
                let mut v = now;
                let slider = egui::Slider::new(&mut v, stick::SCALE_RANGE)
                    .logarithmic(true)
                    .max_decimals(1)
                    .prefix("×");
                if ui.add(slider).changed() {
                    *chosen = Some(v);
                }
            });
    }

    /// The combination whose deformed shape is shown.
    fn deformed_combination_menu(&mut self, ui: &mut Ui) {
        let l = self.locale;
        let (Some(now), Some(res)) = (
            self.deformed_view().map(|d| d.shape.combination.clone()),
            self.results.clone(),
        ) else {
            return;
        };
        let r = drop_button(ui, &now).on_hover_text(tr(l, "ui.deformed.combination_tip"));
        egui::Popup::menu(&r).show(|ui| {
            ui.set_min_width(220.0);
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .show(ui, |ui| {
                    let chosen = &mut self.deformed_combo;
                    if ui
                        .selectable_label(chosen.is_none(), tr(l, "ui.deformed.governing"))
                        .clicked()
                    {
                        *chosen = None;
                        ui.close();
                    }
                    ui.separator();
                    for name in stick::combinations(&res) {
                        let on = chosen.as_deref() == Some(name.as_str());
                        if ui.selectable_label(on, &name).clicked() {
                            *chosen = Some(name);
                            ui.close();
                        }
                    }
                });
        });
    }
}

/// A button with a chevron that opens a menu.
fn drop_button(ui: &mut Ui, text: &str) -> egui::Response {
    let r = ui.add(egui::Button::new(format!("{text}      ")).min_size(egui::vec2(0.0, 28.0)));
    let at = egui::pos2(r.rect.right() - 13.0, r.rect.center().y);
    crate::ribbon::chevron(ui, at, crate::theme::of(ui).text);
    r
}
