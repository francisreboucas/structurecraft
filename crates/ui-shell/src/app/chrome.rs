use super::*;

impl StructureApp {
    /// The app icon as a texture (welcome screen and title bar), loaded once.
    pub(crate) fn logo_texture(&mut self, ctx: &egui::Context) -> egui::TextureHandle {
        self.logo
            .get_or_insert_with(|| {
                let icon = app_icon();
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [icon.width as usize, icon.height as usize],
                    &icon.rgba,
                );
                ctx.load_texture("app-logo", image, egui::TextureOptions::LINEAR)
            })
            .clone()
    }

    /// The logo for a mark `points` wide: the 512 px image halved with a box filter down to the
    /// screen's pixel size, since the GPU samples it without mipmaps and a straight 25:1
    /// reduction drops most of its pixels. Made again when the scale changes.
    pub(crate) fn logo_small(&mut self, ctx: &egui::Context, points: f32) -> egui::TextureHandle {
        let px = (points * ctx.pixels_per_point()).ceil().max(1.0) as u32;
        if let Some((at, tex)) = &self.logo_small
            && *at == px
        {
            return tex.clone();
        }
        let icon = app_icon();
        let mut image = egui::ColorImage::from_rgba_unmultiplied(
            [icon.width as usize, icon.height as usize],
            &icon.rgba,
        );
        while image.size[0] / 2 >= px as usize && image.size[1] / 2 >= 1 {
            image = halve(&image);
        }
        let tex = ctx.load_texture("app-logo-small", image, egui::TextureOptions::LINEAR);
        self.logo_small = Some((px, tex.clone()));
        tex
    }

    /// Status bar, in fixed zones: the last message (click for the log) · the active tool and
    /// its next step · the pointer coordinates — and on the right, clickable chips: revision,
    /// proposals, checks, hidden elements, units and the workspace.
    pub(crate) fn status_bar(&mut self, ui: &mut Ui) {
        let l = self.locale;
        let t = crate::theme::of(ui);
        let ctx = ui.ctx().clone();
        let mut act: Option<Action> = None;
        ui.horizontal(|ui| {
            ui.set_min_height(crate::theme::space::ROW);
            // message: info fades after 8 s, errors stay until the next message
            let shown = self
                .status
                .as_ref()
                .filter(|st| st.error || st.at.elapsed() < Duration::from_secs(8));
            let r = match shown {
                Some(st) => {
                    let col = if st.error { t.error } else { t.ok };
                    ui.add(
                        egui::Label::new(RichText::new(&st.text).color(col))
                            .truncate()
                            .sense(egui::Sense::click()),
                    )
                }
                None => ui.add(
                    egui::Label::new(RichText::new(tr(l, "ui.status.ready")).color(t.text_weak))
                        .sense(egui::Sense::click()),
                ),
            };
            let r = r.on_hover_text(tr(l, "ui.status.log_hint"));
            egui::Popup::menu(&r).show(|ui| {
                ui.set_min_width(360.0);
                if self.log.is_empty() {
                    ui.weak(tr(l, "ui.status.log_empty"));
                }
                for st in self.log.iter().rev() {
                    let col = if st.error { t.error } else { t.text };
                    ui.label(RichText::new(&st.text).color(col));
                }
            });
            if let Tool::Place(kind) = self.tool {
                let kind_key = match kind {
                    MemberKind::Beam => "ui.kind.beam",
                    MemberKind::Column => "ui.kind.column",
                    MemberKind::Brace => "ui.kind.brace",
                    MemberKind::Wall => "ui.kind.wall",
                };
                let step = if self.pending.is_some() {
                    "ui.status.second_point"
                } else {
                    "ui.status.first_point"
                };
                ui.separator();
                let text = match &self.roof_tool {
                    // the roof tool counts its corners
                    Some(r) => format!(
                        "{}: {}",
                        tr(l, "ui.roof.title"),
                        tra(
                            l,
                            "ui.status.roof",
                            &[("n", &(r.points.len() + 1).to_string())]
                        )
                    ),
                    None => format!("{}: {}", tr(l, kind_key), tr(l, step)),
                };
                ui.label(RichText::new(text).color(t.tool));
            }
            if let Some((tool, step)) = self.note_hint() {
                ui.separator();
                let text = format!("{}: {}", tr(l, tool), tr(l, step));
                ui.label(RichText::new(text).color(t.tool));
            }
            if let Some(hint) = self.sheet_hint() {
                ui.separator();
                ui.label(RichText::new(tr(l, hint)).color(t.tool));
            }
            if let Some(p) = self.hover {
                let f = self.fmt();
                ui.separator();
                ui.monospace(format!(
                    "x {}  y {}  z {}",
                    f.quantity(Quantity::Length, p[0]),
                    f.quantity(Quantity::Length, p[1]),
                    f.quantity(Quantity::Length, p[2])
                ));
            }
            if let Some(tok) = &self.ghost {
                ui.separator();
                ui.colored_label(t.agent, tra(l, "ui.status.previewing", &[("token", tok)]));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let Some(s) = &self.session else { return };
                ui.label(RichText::new(s.workspace().title_in(l.tag())).color(t.text_weak));
                let units = match self.units {
                    UnitSystem::SiKn => "SI",
                    UnitSystem::MksTf => "MKS",
                    UnitSystem::Imperial => "ft·kip",
                };
                let r = chip(ui, units, t.text).on_hover_text(tr(l, "ui.settings.units"));
                egui::Popup::menu(&r).show(|ui| {
                    for u in [UnitSystem::SiKn, UnitSystem::MksTf, UnitSystem::Imperial] {
                        let a = Action::Units(u);
                        let title = commands::get(&a).map(|c| c.title(l)).unwrap_or_default();
                        if ui.radio(self.units == u, title).clicked() {
                            act = Some(a);
                            ui.close();
                        }
                    }
                });
                if !self.hidden.is_empty() {
                    let n = self.hidden.len().to_string();
                    let text = tra(l, "ui.status.hidden", &[("n", &n)]);
                    let tip = commands::get(&Action::ShowAll)
                        .map(|c| c.title(l))
                        .unwrap_or_default();
                    if chip(ui, &text, t.warn).on_hover_text(tip).clicked() {
                        act = Some(Action::ShowAll);
                    }
                }
                if !self.checks.is_empty() {
                    let fails = self
                        .checks
                        .iter()
                        .filter(|c| c.status == CheckStatus::Fail)
                        .count();
                    let (text, col) = if fails > 0 {
                        let n = fails.to_string();
                        (tra(l, "ui.status.fails", &[("n", &n)]), t.error)
                    } else {
                        // checks that did not run (sections a code does not cover) are not OK
                        let unchecked = self
                            .checks
                            .iter()
                            .filter(|c| c.check == "check.not_covered")
                            .count();
                        let n = (self.checks.len() - unchecked).to_string();
                        if unchecked > 0 {
                            let u = unchecked.to_string();
                            (
                                tra(l, "ui.status.checks_ok_unchecked", &[("n", &n), ("u", &u)]),
                                t.warn,
                            )
                        } else {
                            (tra(l, "ui.status.checks_ok", &[("n", &n)]), t.ok)
                        }
                    };
                    if chip(ui, &text, col).clicked() {
                        act = Some(Action::ShowChecks(None));
                    }
                }
                if self.analysis_job.is_some() {
                    ui.spinner();
                    ui.label(
                        RichText::new(tr(l, "ui.status.analyzing"))
                            .small()
                            .color(t.text_weak),
                    );
                }
                let n = s.proposal_count();
                if n > 0 {
                    let text = tra(l, "ui.status.proposals", &[("n", &n.to_string())]);
                    if chip(ui, &text, t.agent).clicked() {
                        act = Some(Action::ShowProposals);
                    }
                }
                let file = s
                    .path()
                    .and_then(|p| p.file_name())
                    .map(|f| f.to_string_lossy().to_string())
                    .unwrap_or_else(|| tr(l, "ui.status.unsaved"));
                let full = s
                    .path()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                ui.label(
                    RichText::new(format!("{file} · rev {}", s.model().revision))
                        .color(t.text_weak),
                )
                .on_hover_text(full);
            });
        });
        if let Some(a) = act {
            self.dispatch(&ctx, a);
        }
    }
}

/// A small clickable label with a tinted ground (status bar).
fn chip(ui: &mut Ui, text: &str, color: egui::Color32) -> egui::Response {
    let t = crate::theme::of(ui);
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        egui::TextStyle::Small.resolve(ui.style()),
        color,
    );
    let size = galley.size() + egui::vec2(14.0, 6.0);
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    let fill = if r.hovered() { t.border } else { t.bg_faint };
    ui.painter().rect_filled(rect, 9.0, fill);
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, color);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Half the size, each pixel the mean of four (premultiplied, so edges do not darken).
fn halve(image: &egui::ColorImage) -> egui::ColorImage {
    let [w, h] = image.size;
    let (nw, nh) = (w / 2, h / 2);
    let mut pixels = Vec::with_capacity(nw * nh);
    for y in 0..nh {
        for x in 0..nw {
            let mut sum = [0u32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let c = image.pixels[(2 * y + dy) * w + 2 * x + dx].to_array();
                for (s, v) in sum.iter_mut().zip(c) {
                    *s += u32::from(v);
                }
            }
            let [r, g, b, a] = sum.map(|s| ((s + 2) / 4) as u8);
            pixels.push(egui::Color32::from_rgba_premultiplied(r, g, b, a));
        }
    }
    egui::ColorImage::new([nw, nh], pixels)
}

#[cfg(test)]
mod logo_tests {
    #[test]
    fn halving_keeps_the_mean_and_halves_the_size() {
        let mut img = egui::ColorImage::filled([4, 2], egui::Color32::BLACK);
        img.pixels[0] = egui::Color32::WHITE;
        img.pixels[1] = egui::Color32::WHITE;
        let half = super::halve(&img);
        assert_eq!(half.size, [2, 1]);
        assert_eq!(half.pixels[0].r(), 128);
        assert_eq!(half.pixels[1], egui::Color32::BLACK);
    }
}
