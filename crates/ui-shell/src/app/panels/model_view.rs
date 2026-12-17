use super::*;

impl StructureApp {
    /// The model view: the 3D viewport or the current plan/elevation.
    pub(crate) fn viewport_panel(&mut self, ui: &mut Ui) {
        if self.session.is_none() {
            return;
        }
        if let ViewKind::Sheet(id) = self.view_kind {
            return self.sheet_panel(ui, id);
        }
        self.refresh_visible_model();
        // any other tool turned on puts the annotation tool away
        if self.tool != Tool::Select
            || self.align.is_some()
            || self.grid_tool.is_some()
            || self.comp_tool.is_some()
            || self.found_tool.is_some()
        {
            self.note_tool = None;
        }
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
                brace: self.brace_preview(),
                roof: self.roof_preview(),
            }),
            _ => None,
        };
        let brace2d = match self.view_kind {
            ViewKind::ThreeD | ViewKind::Plan(_) => None,
            _ => self.brace_preview(),
        };
        let roof2d = self.roof_preview();
        let fmt = self.fmt();
        self.sync_deformed();
        let s = self.session.as_ref().expect("checked");
        let model = self.visible.as_ref().map_or(s.model(), |v| &v.2);
        let legend = viewport::Legend {
            utilization: tr(self.locale, "ui.legend.utilization"),
            not_checked: tr(self.locale, "ui.legend.not_checked"),
            moment: tr(self.locale, "ui.legend.moment"),
            shear: tr(self.locale, "ui.legend.shear"),
            axial: tr(self.locale, "ui.legend.axial"),
            deformed: self.deformed_legend(),
        };
        let deformed = self
            .deformed
            .as_ref()
            .and_then(|c| c.view(self.view.deformed_scale));
        let pinned = matches!(
            s.solver(),
            app_api::SolverKind::FramePinned | app_api::SolverKind::FramePinnedPDelta
        );
        if self.view_kind != ViewKind::ThreeD {
            let scene = view2d::Scene2D {
                model,
                full: s.model(),
                kind: self.view_kind,
                selection: &self.multi,
                errors: &self.errors,
                utilization: &self.utilization,
                color: self.view.color,
                fmt: &fmt,
                tool: self.tool,
                pending: self.pending,
                brace: brace2d.as_ref().map(|(p, pts)| (*p, pts.as_slice())),
                roof: roof2d.as_deref(),
                diagram: self.view.diagram,
                results: self.results.as_deref(),
                legend: &legend,
                underlay: match self.tree_node {
                    panels::TreeNode::Underlay(id) if self.multi.is_empty() => Some(id),
                    _ => None,
                },
                align: self.align.as_ref().map(|(id, pts)| (*id, pts.as_slice())),
                grid_tool: self.grid_tool.as_ref().map(|g| view2d::GridToolView {
                    tool: g.tool,
                    points: &g.points,
                    line: g.line,
                }),
                annotation: self.annotation_selected(),
                note: self
                    .note_tool
                    .as_ref()
                    .map(|t| crate::annot2d::NoteToolView {
                        tool: t.tool,
                        element: self.note_picks_element(),
                        points: &t.points,
                    }),
                wireframe: self.view.wireframe,
                loads: self.view.show_loads,
                deformed,
                pinned,
            };
            let out = view2d::show(ui, &mut self.cam2d, &scene);
            // the align tool: Enter applies the pairs picked so far, Esc leaves it
            if self.align.is_some() {
                let (enter, esc) = ui.input_mut(|i| {
                    (
                        i.consume_key(Modifiers::NONE, Key::Enter),
                        i.consume_key(Modifiers::NONE, Key::Escape),
                    )
                });
                if esc {
                    self.align = None;
                } else if enter {
                    self.finish_align();
                }
            }
            if let Some(p) = out.align_point {
                self.align_point(p);
            }
            // a grid tool: Esc steps back (the points, the base line), then leaves it
            if self.grid_tool.is_some()
                && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
            {
                if let Some(g) = self.grid_tool.as_mut()
                    && (!g.points.is_empty() || g.line.is_some())
                {
                    g.points.clear();
                    g.line = None;
                } else {
                    self.grid_tool = None;
                }
            }
            if let Some(p) = out.grid_pick {
                self.grid_pick(p);
            }
            if let Some(nodes) = out.grid_window {
                self.place_at_nodes(nodes);
            }
            if let Some(id) = out.grid_line {
                self.beams_on_grid_line(id);
            }
            if let Some((id, offset)) = out.underlay_moved {
                self.edit_underlay(
                    id,
                    underlays::Patch {
                        offset: Some(offset),
                        ..Default::default()
                    }
                    .cmd(id),
                );
            }
            if let Some(edits) = out.edit {
                self.apply_axes(edits);
            }
            if let Some(p) = out.note_pick {
                self.note_pick(p);
            }
            if let Some(id) = out.note_clicked {
                self.pick_annotation(id);
            }
            if let Some(cmd) = out.note_moved {
                self.edit_annotation(cmd);
            }
            if let Some(id) = out.note_edit {
                self.edit_note_text(id);
            }
            self.hover = out.hover;
            if let Some(c) = out.clicked {
                let additive = ui.input(|i| i.modifiers.command || i.modifiers.shift);
                self.select(c, additive);
                // empty space drops a picked drawing or annotation too
                if c.is_none()
                    && matches!(
                        self.tree_node,
                        panels::TreeNode::Underlay(_) | panels::TreeNode::Annotation(_)
                    )
                {
                    self.tree_node = panels::TreeNode::Project;
                }
            }
            if let Some(id) = out.underlay_clicked {
                self.pick_underlay(id);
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
            if out.context.is_some() {
                self.menu_note = out.note_context;
                if let Some(id) = out.note_context {
                    self.pick_annotation(id);
                }
            }
            if let Some(r) = &out.response {
                r.context_menu(|ui| self.model_menu(ui));
                let rect = r.rect;
                self.scale_selector(ui, rect);
                self.analysis_bar(ui, rect);
                self.note_text_field(ui, rect);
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
            legend,
            place,
            deformed,
            pinned,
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
                connections: self.view.show_connections,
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
        if let Some(ids) = out.window {
            // Ctrl/Shift adds what the window caught to the selection
            if ui.input(|i| i.modifiers.command || i.modifiers.shift) {
                let primary = self.selected;
                let mut all = self.multi.clone();
                all.extend(ids);
                self.select_many(all);
                self.selected = primary.or(self.selected);
            } else {
                self.select_many(ids);
            }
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
            self.menu_note = None;
            r.context_menu(|ui| self.model_menu(ui));
            let rect = r.rect;
            self.analysis_bar(ui, rect);
        }
    }
}
