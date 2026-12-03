//! Profile and material pickers (Tekla style), opened by the "…" beside a section or material
//! field. The profile picker shows the built-in catalogs as a tree — shape (I, rectangular and
//! circular hollow) → series (W, HP, CVS, IPE…) → profile — each marked as the manufacturer's
//! table, illustrative values or the user's own, with the section drawn to scale and its
//! properties beside it; the user can make a parametric section (welded I, hollow, bars) and keep
//! it in "My profiles". The material picker lists the grades with their strengths, and for steel
//! the lower yield strength of thick products.

use super::*;
use app_api::core_bim::{Fabrication, ParametricSection, ShapeClass};
use app_api::steel_domain::catalog;

/// A series of the profile tree: its name and its profiles with the file each comes from.
type Series<'a> = (String, Vec<(&'a catalog::CatalogFile, &'a str)>);

/// What a pick goes to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum PickFor {
    /// The settings of a placement tool.
    Place(MemberKind, MaterialFamily),
    /// The section of a model member.
    Element(Id),
}

/// A parametric family offered for new profiles: prefix, i18n key, parameter names.
const PARAM_FAMILIES: [(&str, &str, &[&str]); 5] = [
    ("PS", "ui.pick.param_welded_i", &["d", "bf", "tw", "tf"]),
    ("RHS", "ui.pick.param_rhs", &["h", "b", "t"]),
    ("CHS", "ui.pick.param_chs", &["d", "t"]),
    ("FB", "ui.pick.param_flat", &["b", "t"]),
    ("RB", "ui.pick.param_round", &["d"]),
];

/// State of the open profile picker.
#[derive(Debug, Clone)]
pub(crate) struct ProfilePicker {
    pub target: PickFor,
    /// The profile picked (a designation, catalog or parametric).
    pub chosen: String,
    pub filter: String,
    /// Every catalog, not only the workspace's series.
    pub show_all: bool,
    /// New parametric profile: family index and dimensions (mm).
    pub family: usize,
    pub dims: [f64; 4],
    /// The tree should open on the chosen profile (first frame).
    pub reveal: bool,
}

impl ProfilePicker {
    pub(crate) fn new(target: PickFor, chosen: &str) -> Self {
        Self {
            target,
            chosen: chosen.to_string(),
            filter: String::new(),
            show_all: false,
            family: 0,
            dims: [500.0, 250.0, 8.0, 16.0],
            reveal: true,
        }
    }

    /// The parametric section the draft describes, or why not.
    fn draft(&self) -> Result<ParametricSection, String> {
        let (prefix, _, params) = PARAM_FAMILIES[self.family];
        let dims: Vec<String> = self.dims[..params.len()]
            .iter()
            .map(|v| app_api::steel_domain::catalog::mm_text(v / 1000.0))
            .collect();
        let text = format!("{prefix} {}", dims.join("x"));
        let p = ParametricSection::parse(&text).ok_or_else(|| text.clone())?;
        p.validate()?;
        Ok(p)
    }
}

/// State of the open material picker.
#[derive(Debug, Clone)]
pub(crate) struct MaterialPicker {
    pub target: PickFor,
    pub family: MaterialFamily,
    pub chosen: String,
    pub filter: String,
    /// Every grade, not only the workspace's.
    pub show_all: bool,
}

/// Where a catalog's values come from, for its badge.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Origin {
    Manufacturer,
    Illustrative,
    User,
    /// A table of a plugin package (RFC 0009).
    Plugin,
}

impl Origin {
    fn of(c: &catalog::CatalogFile) -> Self {
        if c.plugin.is_some() {
            Origin::Plugin
        } else if c.user {
            Origin::User
        } else if c.status == "official" {
            Origin::Manufacturer
        } else {
            Origin::Illustrative
        }
    }
    fn key(self) -> &'static str {
        match self {
            Origin::Manufacturer => "ui.pick.origin_manufacturer",
            Origin::Illustrative => "ui.pick.origin_illustrative",
            Origin::User => "ui.pick.origin_user",
            Origin::Plugin => "ui.pick.origin_plugin",
        }
    }
    fn color(self, t: &crate::theme::Tokens) -> egui::Color32 {
        match self {
            Origin::Manufacturer => t.ok,
            Origin::Illustrative => t.warn,
            Origin::User | Origin::Plugin => t.accent,
        }
    }
}

/// A small colored dot telling where a profile's values come from.
fn origin_dot(ui: &mut Ui, o: Origin) {
    let t = crate::theme::of(ui);
    let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
    ui.painter().circle_filled(r.center(), 3.5, o.color(t));
}

fn shape_group_key(c: ShapeClass) -> &'static str {
    match c {
        ShapeClass::I => "ui.pick.group_i",
        ShapeClass::Rhs => "ui.pick.group_rhs",
        ShapeClass::Chs => "ui.pick.group_chs",
        ShapeClass::Solid => "ui.pick.group_solid",
    }
}

impl StructureApp {
    /// Opens the profile picker on `current`.
    pub(crate) fn pick_profile(&mut self, target: PickFor, current: &str) {
        self.profile_picker = Some(ProfilePicker::new(target, current));
    }

    /// Opens the material picker on `current`.
    pub(crate) fn pick_material(&mut self, target: PickFor, family: MaterialFamily, current: &str) {
        self.material_picker = Some(MaterialPicker {
            target,
            family,
            chosen: current.to_string(),
            filter: String::new(),
            show_all: false,
        });
    }

    /// Puts a picked profile where it was asked for.
    fn apply_profile(&mut self, target: PickFor, designation: &str) {
        match target {
            PickFor::Place(kind, family) => {
                let ws = self.ws();
                self.placing.settings(kind, family, ws).profile = designation.to_string();
            }
            PickFor::Element(id) => {
                let Some(e) = self
                    .session
                    .as_ref()
                    .and_then(|s| s.model().elements.get(&id))
                else {
                    return;
                };
                let intent = tra(
                    self.locale,
                    "ui.intent.section",
                    &[("element", &e.label()), ("section", designation)],
                );
                let cmd = Command::SetSection {
                    element: id.to_string(),
                    section: dialog::steel_section(designation),
                };
                self.run(&intent, vec![cmd]);
            }
        }
    }

    pub(crate) fn profile_picker_window(&mut self, ctx: &egui::Context) {
        let Some(mut pk) = self.profile_picker.take() else {
            return;
        };
        let ws = self.ws();
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let f_len = self.fmt();
        let tk = crate::theme::of_ctx(ctx);
        let all = catalog::shapes();
        let wanted = |d: &str| {
            pk.show_all
                || ws
                    .profile_prefixes
                    .iter()
                    .any(|p| catalog::series_of(d) == *p)
        };
        let q = pk.filter.trim().to_lowercase();
        // shape → series → profiles, in catalog order
        let mut tree: Vec<(ShapeClass, Vec<Series>)> = vec![];
        for (c, s) in &all {
            let d = s.designation.as_str();
            if !wanted(d) || (!q.is_empty() && !d.to_lowercase().contains(&q)) {
                continue;
            }
            let series = catalog::series_of(d);
            let gi = match tree.iter().position(|(k, _)| *k == c.shape_class) {
                Some(i) => i,
                None => {
                    tree.push((c.shape_class, vec![]));
                    tree.len() - 1
                }
            };
            let group = &mut tree[gi].1;
            let si = match group.iter().position(|(k, _)| *k == series) {
                Some(i) => i,
                None => {
                    group.push((series.clone(), vec![]));
                    group.len() - 1
                }
            };
            group[si].1.push((*c, d));
        }
        let mine: Vec<String> = self
            .user_profiles
            .iter()
            .filter(|d| q.is_empty() || d.to_lowercase().contains(&q))
            .cloned()
            .collect();
        let chosen_series = catalog::series_of(&pk.chosen);
        let entry = catalog::entry(&pk.chosen);

        let mut open = true;
        let mut choice = Choice::Stay;
        let mut apply = false;
        let mut keep: Option<String> = None;
        let mut forget: Option<String> = None;
        egui::Window::new(t("ui.pick.profile_title"))
            .id(egui::Id::new("profile-picker"))
            .open(&mut open)
            .default_size([820.0, 560.0])
            .collapsible(false)
            .resizable(true)
            .show(ctx, |ui| {
                // the buttons stay in view at the bottom, whatever the body holds
                egui::Panel::bottom("profile-picker-buttons").show(ui, |ui| {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let known = catalog::lookup(&pk.chosen).is_some()
                            || ParametricSection::parse(&pk.chosen)
                                .is_some_and(|p| p.validate().is_ok());
                        if ui
                            .add_enabled(known, egui::Button::new(t("ui.pick.ok")))
                            .clicked()
                        {
                            choice = Choice::Primary;
                        }
                        if ui
                            .add_enabled(known, egui::Button::new(t("ui.pick.apply")))
                            .clicked()
                        {
                            apply = true;
                        }
                        if ui.button(t("ui.cancel")).clicked() {
                            choice = Choice::Cancel;
                        }
                        if !known {
                            ui.label(RichText::new(t("ui.pick.unknown")).color(tk.warn));
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.label(t("ui.pick.profile_name"));
                    ui.add(egui::TextEdit::singleline(&mut pk.chosen).desired_width(220.0));
                });
                ui.separator();
                // the buttons are pinned below, so the body takes the rest of the window
                let body_h = (ui.available_height() - 8.0).max(240.0);
                ui.horizontal_top(|ui| {
                    // ---- the tree
                    ui.vertical(|ui| {
                        ui.set_width(300.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut pk.filter)
                                .hint_text(t("ui.pick.filter"))
                                .desired_width(f32::INFINITY),
                        );
                        egui::ScrollArea::vertical()
                            .id_salt("profile-tree")
                            .max_height(body_h - 60.0)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let filtering = !q.is_empty();
                                for (shape, series) in &tree {
                                    let has_chosen =
                                        series.iter().any(|(s, _)| *s == chosen_series);
                                    let h = egui::CollapsingHeader::new(
                                        RichText::new(t(shape_group_key(*shape))).strong(),
                                    )
                                    .id_salt(("pick-shape", *shape as u8))
                                    .default_open(true);
                                    let h = if filtering || (pk.reveal && has_chosen) {
                                        h.open(Some(true))
                                    } else {
                                        h
                                    };
                                    h.show(ui, |ui| {
                                        for (name, items) in series {
                                            let h = egui::CollapsingHeader::new(name)
                                                .id_salt(("pick-series", name));
                                            let h = if filtering
                                                || (pk.reveal && *name == chosen_series)
                                            {
                                                h.open(Some(true))
                                            } else {
                                                h
                                            };
                                            h.show(ui, |ui| {
                                                for (c, d) in items {
                                                    ui.horizontal(|ui| {
                                                        origin_dot(ui, Origin::of(c));
                                                        let r = ui
                                                            .selectable_label(pk.chosen == *d, *d);
                                                        if pk.reveal && pk.chosen == *d {
                                                            r.scroll_to_me(Some(
                                                                egui::Align::Center,
                                                            ));
                                                        }
                                                        if r.clicked() {
                                                            pk.chosen = d.to_string();
                                                        }
                                                        if r.double_clicked() {
                                                            pk.chosen = d.to_string();
                                                            choice = Choice::Primary;
                                                        }
                                                    });
                                                }
                                            });
                                        }
                                    });
                                }
                                // the user's parametric profiles
                                egui::CollapsingHeader::new(
                                    RichText::new(t("ui.pick.group_mine")).strong(),
                                )
                                .id_salt("pick-mine")
                                .default_open(true)
                                .show(ui, |ui| {
                                    if mine.is_empty() {
                                        ui.label(
                                            RichText::new(t("ui.pick.mine_empty")).small().weak(),
                                        );
                                    }
                                    for d in &mine {
                                        ui.horizontal(|ui| {
                                            origin_dot(ui, Origin::User);
                                            let r = ui.selectable_label(pk.chosen == *d, d);
                                            if r.clicked() {
                                                pk.chosen = d.clone();
                                            }
                                            if r.double_clicked() {
                                                pk.chosen = d.clone();
                                                choice = Choice::Primary;
                                            }
                                            r.context_menu(|ui| {
                                                if ui.button(t("ui.pick.forget")).clicked() {
                                                    forget = Some(d.clone());
                                                    ui.close();
                                                }
                                            });
                                        });
                                    }
                                });
                            });
                        ui.checkbox(&mut pk.show_all, t("ui.pick.show_all"));
                    });
                    ui.separator();
                    // ---- the chosen profile: kind, origin, drawing and properties
                    ui.vertical(|ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("profile-detail")
                            .max_height(body_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let section = dialog::steel_section(&pk.chosen);
                                let param = ParametricSection::parse(&pk.chosen);
                                let (kind, sub, origin, from) = match (entry, param) {
                                    (Some((c, _)), _) => (
                                        t(shape_group_key(c.shape_class)),
                                        t(match (c.fabrication, c.flange_slope > 0.0) {
                                            (_, true) => "ui.pick.sub_tapered",
                                            (Fabrication::Welded, _) => "ui.pick.sub_welded",
                                            (Fabrication::ColdFormed, _) => "ui.pick.sub_cold",
                                            (Fabrication::Rolled, _) => "ui.pick.sub_rolled",
                                        }),
                                        Some(Origin::of(c)),
                                        c.name.clone(),
                                    ),
                                    (None, Some(p)) => (
                                        t(PARAM_FAMILIES
                                            .iter()
                                            .find(|(pre, _, _)| *pre == p.prefix())
                                            .map_or("ui.pick.group_solid", |(_, k, _)| k)),
                                        t("ui.pick.sub_parametric"),
                                        Some(Origin::User),
                                        t("ui.pick.parametric_from"),
                                    ),
                                    (None, None) => {
                                        ("—".into(), "—".into(), None, t("ui.pick.unknown"))
                                    }
                                };
                                egui::Grid::new("profile-kind")
                                    .num_columns(2)
                                    .spacing([12.0, 4.0])
                                    .show(ui, |ui| {
                                        ui.label(RichText::new(t("ui.pick.kind")).weak());
                                        ui.label(kind);
                                        ui.end_row();
                                        ui.label(RichText::new(t("ui.pick.subkind")).weak());
                                        ui.label(sub);
                                        ui.end_row();
                                        ui.label(RichText::new(t("ui.pick.origin")).weak());
                                        ui.horizontal(|ui| {
                                            if let Some(o) = origin {
                                                origin_dot(ui, o);
                                                ui.label(
                                                    RichText::new(t(o.key())).color(o.color(tk)),
                                                );
                                            }
                                        });
                                        ui.end_row();
                                        ui.label(RichText::new(t("ui.pick.table")).weak());
                                        ui.add(egui::Label::new(from).wrap());
                                        ui.end_row();
                                    });
                                ui.add_space(8.0);
                                let w = ui.available_width();
                                crate::app::section_preview::section_card(ui, &section, &f_len, w);

                                // ---- a new parametric profile
                                ui.add_space(10.0);
                                egui::CollapsingHeader::new(
                                    RichText::new(t("ui.pick.new_param")).strong(),
                                )
                                .id_salt("pick-new-param")
                                .show(ui, |ui| {
                                    egui::ComboBox::from_id_salt("pick-param-family")
                                        .width(220.0)
                                        .selected_text(t(PARAM_FAMILIES[pk.family].1))
                                        .show_ui(ui, |ui| {
                                            for (i, (pre, key, _)) in
                                                PARAM_FAMILIES.iter().enumerate()
                                            {
                                                ui.selectable_value(
                                                    &mut pk.family,
                                                    i,
                                                    format!("{} ({pre})", t(key)),
                                                );
                                            }
                                        });
                                    ui.horizontal_wrapped(|ui| {
                                        let params = PARAM_FAMILIES[pk.family].2;
                                        for (i, name) in params.iter().enumerate() {
                                            ui.label(RichText::new(*name).weak());
                                            ui.add(
                                                egui::DragValue::new(&mut pk.dims[i])
                                                    .range(1.0..=5000.0)
                                                    .speed(0.5)
                                                    .max_decimals(1)
                                                    .suffix(" mm"),
                                            );
                                        }
                                    });
                                    match pk.draft() {
                                        Ok(p) => {
                                            let d = p.to_string();
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new(&d).strong());
                                                if ui.button(t("ui.pick.use")).clicked() {
                                                    pk.chosen = d.clone();
                                                }
                                                if ui.button(t("ui.pick.keep")).clicked() {
                                                    pk.chosen = d.clone();
                                                    keep = Some(d.clone());
                                                }
                                            });
                                        }
                                        Err(why) => {
                                            ui.label(RichText::new(why).color(tk.error));
                                        }
                                    }
                                });
                            });
                    });
                });
            });
        pk.reveal = false;
        if let Some(d) = keep
            && !self.user_profiles.contains(&d)
        {
            self.user_profiles.push(d);
        }
        if let Some(d) = forget {
            self.user_profiles.retain(|x| *x != d);
        }
        let target = pk.target;
        let chosen = pk.chosen.clone();
        if apply || choice == Choice::Primary {
            self.apply_profile(target, &chosen);
        }
        if open && choice == Choice::Stay {
            self.profile_picker = Some(pk);
        }
    }

    pub(crate) fn material_picker_window(&mut self, ctx: &egui::Context) {
        let Some(mut mp) = self.material_picker.take() else {
            return;
        };
        let ws = self.ws();
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let q = mp.filter.trim().to_lowercase();
        let names: Vec<String> = match (mp.family, mp.show_all) {
            (MaterialFamily::Steel, false) => {
                ws.steel_grades.iter().map(|g| g.to_string()).collect()
            }
            (MaterialFamily::Steel, true) => app_api::steel_domain::material::grade_names()
                .iter()
                .map(|g| g.to_string())
                .collect(),
            (MaterialFamily::Concrete, false) => {
                ws.concrete_classes.iter().map(|g| g.to_string()).collect()
            }
            (MaterialFamily::Concrete, true) => {
                let mut v: Vec<String> = vec![];
                for w in app_api::workspace::WORKSPACES {
                    for c in w.concrete_classes {
                        if !v.iter().any(|x| x == c) {
                            v.push(c.to_string());
                        }
                    }
                }
                v
            }
        };
        let names: Vec<String> = names
            .into_iter()
            .filter(|n| q.is_empty() || n.to_lowercase().contains(&q))
            .collect();
        let mut open = true;
        let mut choice = Choice::Stay;
        let mut apply = false;
        egui::Window::new(t("ui.pick.material_title"))
            .id(egui::Id::new("material-picker"))
            .open(&mut open)
            .default_size([560.0, 400.0])
            .collapsible(false)
            .resizable(true)
            .show(ctx, |ui| {
                // the buttons stay in view at the bottom, whatever the body holds
                egui::Panel::bottom("material-picker-buttons").show(ui, |ui| {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.button(t("ui.pick.ok")).clicked() {
                            choice = Choice::Primary;
                        }
                        if ui.button(t("ui.pick.apply")).clicked() {
                            apply = true;
                        }
                        if ui.button(t("ui.cancel")).clicked() {
                            choice = Choice::Cancel;
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.label(t("ui.pick.material_chosen"));
                    ui.label(RichText::new(&mp.chosen).strong());
                });
                ui.separator();
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(200.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut mp.filter)
                                .hint_text(t("ui.pick.filter"))
                                .desired_width(f32::INFINITY),
                        );
                        egui::ScrollArea::vertical()
                            .id_salt("material-list")
                            .max_height((ui.available_height() - 32.0).max(120.0))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for n in &names {
                                    let r = ui.selectable_label(mp.chosen == *n, n);
                                    if r.clicked() {
                                        mp.chosen = n.clone();
                                    }
                                    if r.double_clicked() {
                                        mp.chosen = n.clone();
                                        choice = Choice::Primary;
                                    }
                                }
                            });
                        ui.checkbox(&mut mp.show_all, t("ui.pick.show_all_grades"));
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        let mpa = |v: f64| format!("{:.0} MPa", v / 1e6);
                        let mut rows: Vec<(String, String)> = vec![];
                        match mp.family {
                            MaterialFamily::Steel => {
                                if let Some(g) = app_api::steel_domain::material::grade(&mp.chosen)
                                {
                                    rows.push(("fy".into(), mpa(g.fy)));
                                    rows.push(("fu".into(), mpa(g.fu)));
                                    rows.push(("E".into(), format!("{:.0} GPa", g.e / 1e9)));
                                    // the lower yield strength of thick products
                                    for (above, fy) in g.fy_thick {
                                        rows.push((
                                            format!(
                                                "fy  t > {} mm",
                                                app_api::steel_domain::catalog::mm_text(*above)
                                            ),
                                            mpa(*fy),
                                        ));
                                    }
                                }
                            }
                            MaterialFamily::Concrete => {
                                if let Some(g) =
                                    app_api::concrete_domain::material::grade(&mp.chosen)
                                {
                                    rows.push(("fck".into(), mpa(g.fck)));
                                    rows.push(("fcd".into(), mpa(g.fcd())));
                                    rows.push(("Ecs".into(), format!("{:.1} GPa", g.ecs() / 1e9)));
                                }
                            }
                        }
                        egui::Grid::new("material-props")
                            .num_columns(2)
                            .spacing([16.0, 4.0])
                            .striped(true)
                            .show(ui, |ui| {
                                for (k, v) in rows {
                                    ui.label(RichText::new(k).weak());
                                    ui.label(v);
                                    ui.end_row();
                                }
                            });
                    });
                });
            });
        if (apply || choice == Choice::Primary)
            && let PickFor::Place(kind, family) = mp.target
        {
            self.placing.settings(kind, family, ws).grade = mp.chosen.clone();
        }
        if open && choice == Choice::Stay {
            self.material_picker = Some(mp);
        }
    }
}
