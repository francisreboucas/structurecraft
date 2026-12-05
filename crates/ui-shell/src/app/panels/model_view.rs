use super::*;

impl StructureApp {
    /// The model view: the 3D viewport or the current plan/elevation.
    pub(crate) fn viewport_panel(&mut self, ui: &mut Ui) {
        if self.session.is_none() {
            return;
        }
        self.refresh_visible_model();
        // the placement tool, as the 3D view needs it (computed before the model is borrowed)
        let place = match self.tool {
            Tool::Place(kind) if self.view_kind == ViewKind::ThreeD => Some(viewport::PlaceTool {
                kind,
                pending: self.pending,
                column_spans: if kind == MemberKind::Column {
                    self.column_spans()
                } else {
                    vec![]
                },
            }),
            _ => None,
        };
        let fmt = self.fmt();
        let s = self.session.as_ref().expect("checked");
        let model = self.visible.as_ref().map_or(s.model(), |v| &v.2);
        let legend = viewport::Legend {
            utilization: tr(self.locale, "ui.legend.utilization"),
            not_checked: tr(self.locale, "ui.legend.not_checked"),
            moment: tr(self.locale, "ui.legend.moment"),
            shear: tr(self.locale, "ui.legend.shear"),
            axial: tr(self.locale, "ui.legend.axial"),
        };
        if self.view_kind != ViewKind::ThreeD {
            let scene = view2d::Scene2D {
                model,
                kind: self.view_kind,
                selection: &self.multi,
                errors: &self.errors,
                utilization: &self.utilization,
                color: self.view.color,
                fmt: &fmt,
                tool: self.tool,
                pending: self.pending,
                diagram: self.view.diagram,
                results: self.results.as_deref(),
                legend: &legend,
            };
            let out = view2d::show(ui, &mut self.cam2d, &scene);
            if let Some(edits) = out.edit {
                self.apply_axes(edits);
            }
            self.hover = out.hover;
            if let Some(c) = out.clicked {
                let additive = ui.input(|i| i.modifiers.command || i.modifiers.shift);
                self.select(c, additive);
            }
            if let Some(p) = out.point {
                self.place_point(p);
            }
            if out.fit_requested {
                self.cam2d.fitted = None;
            }
            if let Some(hit) = out.context {
                if let Some(id) = hit
                    && !self.multi.contains(&id)
                {
                    self.select(Some(id), false);
                }
                self.menu_target = hit.filter(|id| self.multi.contains(id));
            }
            if let Some(r) = &out.response {
                r.context_menu(|ui| self.model_menu(ui));
            }
            return;
        }
        let scene = viewport::Scene {
            model,
            ghost: self.ghost_model.as_ref().map(|g| &g.2),
            utilization: &self.utilization,
            selection: &self.multi,
            errors: &self.errors,
            results: self.results.as_deref(),
            fmt: &fmt,
            legend: viewport::Legend {
                utilization: tr(self.locale, "ui.legend.utilization"),
                not_checked: tr(self.locale, "ui.legend.not_checked"),
                moment: tr(self.locale, "ui.legend.moment"),
                shear: tr(self.locale, "ui.legend.shear"),
                axial: tr(self.locale, "ui.legend.axial"),
            },
            place,
        };
        // the solids, drawn by render3d once the viewport has moved the camera
        let model_key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (model.revision, &self.hidden).hash(&mut h);
            h.finish()
        };
        let ghost_key = self.ghost_model.as_ref().map(|g| {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (&g.0, g.1).hash(&mut h);
            h.finish()
        });
        let mut live = crate::view3d::Live {
            view: &mut self.view3d,
            rs: self.render_state.as_ref(),
            frame: crate::view3d::Frame {
                model,
                model_key,
                ghost: self.ghost_model.as_ref().map(|g| &g.2).zip(ghost_key),
                selection: &self.multi,
                color: self.view.color,
                utilization: &self.utilization,
                errors: &self.errors,
                rebar: self.view.show_rebar,
            },
            pixels_per_point: ui.ctx().pixels_per_point(),
        };
        let out = viewport::show(
            ui,
            &mut self.cam,
            &self.view,
            &scene,
            &mut self.grip3d,
            &mut live,
        );
        // the snapped point shows in the status bar; a click places
        self.hover = out.hover;
        if let Some(p) = out.point {
            self.place_point(p);
        }
        if let Some(c) = out.clicked {
            let additive = ui.input(|i| i.modifiers.command || i.modifiers.shift);
            self.select(c, additive);
        }
        if out.fit_requested {
            self.fit();
        }
        if let Some(edits) = out.edit {
            self.apply_axes(edits);
        }
        if let Some(hit) = out.context {
            if let Some(id) = hit
                && !self.multi.contains(&id)
            {
                self.select(Some(id), false);
            }
            self.menu_target = hit.filter(|id| self.multi.contains(id));
        }
        if let Some(r) = &out.response {
            r.context_menu(|ui| self.model_menu(ui));
        }
    }
}
