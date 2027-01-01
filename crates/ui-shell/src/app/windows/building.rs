//! The building window (RFC 0013): *New building* walks through its pages with Back and Next
//! and makes the building's settings, grid and levels in one step; *Edit building* shows the
//! same pages as a sidebar and changes the settings with one `set_building`.

use super::*;
use crate::app::settings::{self, Pane};
use app_api::building::{self, Storeys};
use app_api::core_bim::{BuildingSettings, DefaultJoint, Joining, Stability, SystemMaterial};

/// A page of the building window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    Project,
    System,
    Materials,
    Durability,
    Actions,
    Criteria,
    Fabrication,
    Layout,
}

impl Page {
    const ALL: [Page; 8] = [
        Page::Project,
        Page::System,
        Page::Materials,
        Page::Durability,
        Page::Actions,
        Page::Criteria,
        Page::Fabrication,
        Page::Layout,
    ];

    fn key(self) -> &'static str {
        match self {
            Page::Project => "project",
            Page::System => "system",
            Page::Materials => "materials",
            Page::Durability => "durability",
            Page::Actions => "actions",
            Page::Criteria => "criteria",
            Page::Fabrication => "fabrication",
            Page::Layout => "layout",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Page::Project => Icon::Info,
            Page::System => Icon::Building,
            Page::Materials => Icon::Material,
            Page::Durability => Icon::Validate,
            Page::Actions => Icon::Load,
            Page::Criteria => Icon::Utilization,
            Page::Fabrication => Icon::Beam,
            Page::Layout => Icon::Axes,
        }
    }
}

/// Width and height of the window's body.
const WIDTH: f32 = 900.0;
const HEIGHT: f32 = 540.0;

/// State of the open building window.
#[derive(Debug, Clone)]
pub(crate) struct BuildingDialog {
    /// *New building* (an assistant) rather than *Edit building*.
    new: bool,
    page: Page,
    name: String,
    settings: BuildingSettings,
    /// The assistant makes the grid from these spacings (when the model has none).
    make_grid: bool,
    grid_x: String,
    grid_y: String,
    /// The assistant makes the levels (when the model has none).
    make_levels: bool,
    storeys: Storeys,
}

impl BuildingDialog {
    /// The pages shown: fabrication only for steel.
    fn pages(&self) -> Vec<Page> {
        let steel = self.settings.material().has_steel();
        Page::ALL
            .into_iter()
            .filter(|p| *p != Page::Fabrication || steel)
            .collect()
    }
}

impl StructureApp {
    /// Open the building window: the assistant when the model has no building yet.
    pub(crate) fn open_building(&mut self) {
        let Some(s) = &self.session else { return };
        let m = s.model();
        let l = self.locale;
        let (new, settings) = match &m.building {
            Some(b) => (false, b.clone()),
            None => (true, building::suggested(s.workspace())),
        };
        self.building = Some(BuildingDialog {
            new,
            page: Page::Project,
            name: m.info.name.clone(),
            settings,
            make_grid: m.grids.is_empty(),
            grid_x: "0 3*6".into(),
            grid_y: "0 2*5".into(),
            make_levels: m.levels.is_empty(),
            storeys: Storeys {
                base: 0.0,
                first: 3.0,
                typical: 3,
                height: 3.0,
                names: [
                    tr(l, "ui.building.level_ground"),
                    tra(l, "ui.building.level_typical", &[("n", "{n}")]),
                    tr(l, "ui.building.level_roof"),
                ],
            },
        });
    }

    /// The commands the window gives, or why it cannot give them.
    fn building_commands(&self, d: &BuildingDialog) -> Result<Vec<Command>, String> {
        let l = self.locale;
        let Some(s) = &self.session else {
            return Ok(vec![]);
        };
        let m = s.model();
        if d.name.trim().is_empty() {
            return Err(tr(l, "ui.building.err.name"));
        }
        d.settings.validate()?;
        let mut cmds: Vec<Command> = building::set_building(m, &d.name, &d.settings)
            .into_iter()
            .collect();
        if d.new {
            if d.make_grid && m.grids.is_empty() {
                cmds.extend(app_api::grid_commands(&d.grid_x, &d.grid_y)?);
            }
            if d.make_levels && m.levels.is_empty() {
                cmds.extend(d.storeys.commands()?);
            }
        }
        Ok(cmds)
    }

    pub(crate) fn building_window(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.building.take() else {
            return;
        };
        if self.session.is_none() {
            return;
        }
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let tk = crate::theme::of_ctx(ctx);
        let frame = egui::Frame::new()
            .fill(tk.bg_panel)
            .stroke(egui::Stroke::new(1.0, tk.border))
            .corner_radius(10)
            .shadow(egui::epaint::Shadow {
                offset: [0, 8],
                blur: 28,
                spread: 0,
                color: crate::theme::overlay::SHADOW,
            });
        #[derive(PartialEq)]
        enum Out {
            Stay,
            Ok,
            Cancel,
        }
        let mut out = Out::Stay;
        let pages = d.pages();
        if !pages.contains(&d.page) {
            d.page = Page::Project;
        }
        let at = pages.iter().position(|p| *p == d.page).unwrap_or(0);
        let ready = self.building_commands(&d);
        let title = t(if d.new {
            "ui.building.new_title"
        } else {
            "ui.building.edit_title"
        });
        let id = egui::Id::new("building");
        let r = egui::Modal::new(id)
            .area(dialog::movable_area(ctx, id))
            .frame(frame)
            .backdrop_color(crate::theme::overlay::BACKDROP)
            .show(ctx, |ui| {
                ui.set_width(WIDTH);
                ui.spacing_mut().item_spacing.y = 0.0;
                settings::sidebar_layout(ui, id, &title, HEIGHT, |ui, pane| {
                    if pane == Pane::Sidebar {
                        for (i, p) in pages.iter().enumerate() {
                            let label = if d.new {
                                format!("{}. {}", i + 1, t(&format!("building.page.{}", p.key())))
                            } else {
                                t(&format!("building.page.{}", p.key()))
                            };
                            if settings::nav_item(ui, p.icon(), &label, d.page == *p).clicked() {
                                d.page = *p;
                            }
                        }
                        return;
                    }
                    let p = d.page;
                    settings::page(
                        ui,
                        p as u8,
                        &t(&format!("building.page.{}", p.key())),
                        &t(&format!("ui.building.{}_desc", p.key())),
                        |ui| self.building_page(ui, &mut d),
                    );
                });
                // footer: the problem (if any) on the left; Back, Next or Create, Cancel
                let rr = ui.min_rect();
                ui.painter().hline(
                    rr.x_range(),
                    ui.cursor().top(),
                    egui::Stroke::new(1.0, tk.border),
                );
                egui::Frame::new()
                    .fill(tk.bg_faint)
                    .corner_radius(egui::CornerRadius {
                        sw: 10,
                        se: 10,
                        ..Default::default()
                    })
                    .inner_margin(egui::Margin::symmetric(18, 12))
                    .show(ui, |ui| {
                        ui.set_width(WIDTH - 36.0);
                        ui.horizontal(|ui| {
                            if let Err(e) = &ready {
                                ui.label(RichText::new(e).color(tk.error).size(12.5));
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let last = at + 1 == pages.len();
                                    let primary = if !d.new {
                                        t("ui.ok")
                                    } else if last {
                                        t("ui.building.create")
                                    } else {
                                        t("ui.building.next")
                                    };
                                    let enabled = ready.is_ok() || (d.new && !last);
                                    if dialog::primary_button(ui, &primary, enabled).clicked() {
                                        if d.new && !last {
                                            d.page = pages[at + 1];
                                        } else {
                                            out = Out::Ok;
                                        }
                                    }
                                    if d.new
                                        && at > 0
                                        && ui
                                            .add(
                                                egui::Button::new(t("ui.building.back"))
                                                    .min_size(egui::vec2(84.0, 30.0)),
                                            )
                                            .clicked()
                                    {
                                        d.page = pages[at - 1];
                                    }
                                    if ui
                                        .add(
                                            egui::Button::new(t("ui.cancel"))
                                                .min_size(egui::vec2(84.0, 30.0)),
                                        )
                                        .clicked()
                                    {
                                        out = Out::Cancel;
                                    }
                                },
                            );
                        });
                    });
            });
        if out == Out::Stay && r.is_top_modal && ctx.input(|i| i.key_pressed(Key::Escape)) {
            out = Out::Cancel;
        }
        match out {
            Out::Stay => self.building = Some(d),
            Out::Cancel => {}
            Out::Ok => match self.building_commands(&d) {
                Ok(cmds) if cmds.is_empty() => {}
                Ok(cmds) => {
                    let intent = t(if d.new {
                        "ui.intent.new_building"
                    } else {
                        "ui.intent.edit_building"
                    });
                    if self.run(&intent, cmds) {
                        self.building_applied();
                    } else {
                        self.building = Some(d);
                    }
                }
                Err(e) => {
                    self.error(e);
                    self.building = Some(d);
                }
            },
        }
    }

    /// The placement tools and the foundation settings take the building's materials.
    pub(crate) fn building_applied(&mut self) {
        let Some(s) = &self.session else { return };
        let Some(b) = s.model().building.clone() else {
            return;
        };
        let ws = s.workspace();
        self.placing.apply_building(&b, ws);
        if let Some(c) = b.materials.concrete_foundations {
            self.found_settings
                .get_or_insert_with(|| crate::app::panels::FoundationSettings::new(ws))
                .grade = c;
        }
    }

    fn building_page(&mut self, ui: &mut Ui, d: &mut BuildingDialog) {
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let ws = self.ws();
        let (len_unit, len_k) = self.unit(Quantity::Length);
        let (force_unit, force_k) = self.unit(Quantity::Force);
        let material = d.settings.material();
        let b = &mut d.settings;
        ui.add_space(4.0);
        match d.page {
            Page::Project => {
                settings::group(ui, &t("ui.building.group.project"));
                settings::setting(ui, &t("building.name"), None, |ui| text(ui, &mut d.name));
                let i = &mut b.identification;
                for (k, v) in [
                    ("building.number", &mut i.number),
                    ("building.client", &mut i.client),
                    ("building.revision", &mut i.revision),
                ] {
                    settings::setting(ui, &t(k), None, |ui| text(ui, v));
                }
                settings::group(ui, &t("ui.building.group.site"));
                for (k, v) in [
                    ("building.address", &mut i.address),
                    ("building.city", &mut i.city),
                    ("building.region", &mut i.region),
                    ("building.country", &mut i.country),
                ] {
                    settings::setting(ui, &t(k), None, |ui| text(ui, v));
                }
                settings::group(ui, &t("ui.building.group.responsible"));
                for (k, v) in [
                    ("building.engineer", &mut i.engineer),
                    ("building.profession", &mut i.profession),
                    ("building.license", &mut i.license),
                    ("building.registration", &mut i.registration),
                    ("building.company", &mut i.company),
                    ("building.notes", &mut i.notes),
                ] {
                    settings::setting(ui, &t(k), None, |ui| text(ui, v));
                }
            }
            Page::System => {
                let sy = &mut b.system;
                settings::setting(
                    ui,
                    &t("building.material"),
                    Some(&t("ui.building.material_hint")),
                    |ui| {
                        // the material is always given: the pages depend on it
                        let mut m = Some(material);
                        choice(ui, "material", &mut m, &SystemMaterial::ALL, false, |v| {
                            t(&format!("building.material.{}", building::id_of(&v)))
                        });
                        sy.material = m;
                    },
                );
                // the choices are the environment's (RFC 0014 §7); a list it lacks hides the field
                if let Some(occ) = &ws.building.occupancies {
                    settings::setting(
                        ui,
                        &t("building.occupancy"),
                        Some(&t("ui.building.occupancy_hint")),
                        |ui| {
                            choice(ui, "occupancy", &mut sy.occupancy, occ, true, |v| {
                                t(&format!("building.occupancy.{}", building::id_of(&v)))
                            })
                        },
                    );
                }
                settings::group(ui, &t("ui.building.group.stability"));
                for (k, id, v) in [
                    ("building.stability_x", "stab-x", &mut sy.stability_x),
                    ("building.stability_y", "stab-y", &mut sy.stability_y),
                ] {
                    settings::setting(ui, &t(k), Some(&t("ui.building.stability_hint")), |ui| {
                        choice(ui, id, v, &Stability::ALL, true, |v| {
                            t(&format!("building.stability.{}", building::id_of(&v)))
                        })
                    });
                }
                settings::group(ui, &t("ui.building.group.codes"));
                settings::setting(ui, &t("ui.building.workspace"), None, |ui| {
                    ui.label(ws.title_in(l.tag()));
                });
                settings::setting(ui, &t("ui.building.codes"), None, |ui| {
                    ui.label(ws.codes.join(" · "));
                });
                settings::setting(ui, &t("ui.building.combinations"), None, |ui| {
                    ui.label(ws.combinations_name);
                });
                settings::note(ui, &t("ui.building.codes_note"));
            }
            Page::Materials => {
                let m = &mut b.materials;
                let classes: Vec<String> =
                    ws.concrete_classes.iter().map(|c| c.to_string()).collect();
                if material.has_concrete() {
                    settings::group(ui, &t("ui.building.group.concrete"));
                    for (k, id, v) in [
                        (
                            "building.concrete_columns",
                            "c-col",
                            &mut m.concrete_columns,
                        ),
                        ("building.concrete_beams", "c-beam", &mut m.concrete_beams),
                        ("building.concrete_slabs", "c-slab", &mut m.concrete_slabs),
                        ("building.concrete_walls", "c-wall", &mut m.concrete_walls),
                        (
                            "building.concrete_foundations",
                            "c-found",
                            &mut m.concrete_foundations,
                        ),
                    ] {
                        settings::setting(ui, &t(k), None, |ui| name_choice(ui, id, v, &classes));
                    }
                    let rebars: Vec<String> =
                        ws.rebar_grades.iter().map(|g| g.to_string()).collect();
                    settings::setting(ui, &t("building.rebar"), None, |ui| {
                        name_choice(ui, "rebar", &mut m.rebar, &rebars)
                    });
                }
                if material.has_steel() {
                    settings::group(ui, &t("ui.building.group.steel"));
                    let grades: Vec<String> =
                        ws.steel_grades.iter().map(|g| g.to_string()).collect();
                    for (k, id, v) in [
                        ("building.steel_shapes", "s-shapes", &mut m.steel_shapes),
                        ("building.steel_plates", "s-plates", &mut m.steel_plates),
                    ] {
                        settings::setting(ui, &t(k), None, |ui| name_choice(ui, id, v, &grades));
                    }
                    let electrodes: Vec<String> =
                        building::ELECTRODES.iter().map(|e| e.to_string()).collect();
                    settings::setting(ui, &t("building.electrode"), None, |ui| {
                        name_choice(ui, "electrode", &mut m.electrode, &electrodes)
                    });
                }
                settings::note(ui, &t("ui.building.materials_note"));
            }
            Page::Durability => {
                let du = &mut b.durability;
                if material.has_concrete()
                    && let Some(classes) = &ws.building.exposure_classes
                {
                    settings::setting(
                        ui,
                        &t("building.exposure_class"),
                        Some(&t("ui.building.exposure_hint")),
                        |ui| {
                            choice(ui, "caa", &mut du.exposure_class, classes, true, |v| {
                                tr(l, &format!("ui.building.caa{v}"))
                            })
                        },
                    );
                }
                if material.has_steel()
                    && let Some(corr) = &ws.building.corrosivity
                {
                    settings::setting(
                        ui,
                        &t("building.corrosivity"),
                        Some(&t("ui.building.corrosivity_hint")),
                        |ui| {
                            choice(ui, "corr", &mut du.corrosivity, corr, true, |v| {
                                tr(
                                    l,
                                    &format!(
                                        "ui.building.corrosivity.{}",
                                        format!("{v:?}").to_lowercase()
                                    ),
                                )
                            })
                        },
                    );
                }
                if material.has_steel()
                    && let Some(prot) = &ws.building.protection
                {
                    settings::setting(ui, &t("building.protection"), None, |ui| {
                        choice(ui, "prot", &mut du.protection, prot, true, |v| {
                            t(&format!("building.protection.{}", building::id_of(&v)))
                        })
                    });
                }
                if let Some(fire) = &ws.building.fire_resistance {
                    settings::setting(
                        ui,
                        &t("building.fire_resistance"),
                        Some(&t("ui.building.fire_hint")),
                        |ui| {
                            choice(ui, "trrf", &mut du.fire_resistance, fire, true, |v| {
                                format!("{v} min")
                            })
                        },
                    );
                }
            }
            Page::Actions => {
                let a = &mut b.actions;
                let w = &mut a.wind;
                // wind by terrain category and size class (NBR 6123), when the environment has it
                if let Some(terrain) = &ws.building.wind_terrain {
                    settings::group(ui, &t("ui.building.group.wind"));
                    settings::setting(
                        ui,
                        &t("building.wind_speed"),
                        Some(&t("ui.building.wind_speed_hint")),
                        |ui| opt_number(ui, "v0", &mut w.speed, "m/s", 1.0, l),
                    );
                    settings::setting(
                        ui,
                        &t("building.wind_terrain"),
                        Some(&t("ui.building.terrain_hint")),
                        |ui| {
                            choice(ui, "terrain", &mut w.terrain, terrain, true, |v| {
                                ["I", "II", "III", "IV", "V"][v as usize - 1].to_string()
                            })
                        },
                    );
                    if let Some(classes) = &ws.building.wind_classes {
                        settings::setting(
                            ui,
                            &t("building.wind_class"),
                            Some(&t("ui.building.wind_class_hint")),
                            |ui| {
                                choice(ui, "wclass", &mut w.class, classes, true, |v| {
                                    format!("{v:?}")
                                })
                            },
                        );
                    }
                    settings::setting(
                        ui,
                        &t("building.wind_s1"),
                        Some(&t("ui.building.s1_hint")),
                        |ui| opt_number(ui, "s1", &mut w.s1, "", 1.0, l),
                    );
                    settings::setting(
                        ui,
                        &t("building.wind_s3"),
                        Some(&t("ui.building.s3_hint")),
                        |ui| opt_number(ui, "s3", &mut w.s3, "", 1.0, l),
                    );
                }
                settings::group(ui, &t("ui.building.group.other_actions"));
                if let Some(zones) = &ws.building.seismic_zones {
                    settings::setting(
                        ui,
                        &t("building.seismic_zone"),
                        Some(&t("ui.building.seismic_hint")),
                        |ui| {
                            choice(ui, "seismic", &mut a.seismic_zone, zones, true, |v| {
                                v.to_string()
                            })
                        },
                    );
                }
                settings::setting(
                    ui,
                    &t("building.temperature"),
                    Some(&t("ui.building.temperature_hint")),
                    |ui| opt_number(ui, "dt", &mut a.temperature, "K", 1.0, l),
                );
                settings::note(ui, &t("ui.building.actions_note"));
            }
            Page::Criteria => {
                let c = &mut b.criteria;
                settings::group(ui, &t("ui.building.group.deflections"));
                for (k, hint, id, v) in [
                    (
                        "building.floor_deflection",
                        "ui.building.floor_deflection_hint",
                        "fdef",
                        &mut c.floor_deflection,
                    ),
                    (
                        "building.roof_deflection",
                        "ui.building.roof_deflection_hint",
                        "rdef",
                        &mut c.roof_deflection,
                    ),
                ] {
                    settings::setting(ui, &t(k), Some(&t(hint)), |ui| {
                        opt_number(ui, id, v, "", 1.0, l);
                        ui.label("L /");
                    });
                }
                settings::setting(
                    ui,
                    &t("building.drift"),
                    Some(&t("ui.building.drift_hint")),
                    |ui| {
                        opt_number(ui, "drift", &mut c.drift, "", 1.0, l);
                        ui.label("H /");
                    },
                );
                settings::group(ui, &t("ui.building.group.design"));
                settings::setting(
                    ui,
                    &t("building.floor_frequency"),
                    Some(&t("ui.building.frequency_hint")),
                    |ui| opt_number(ui, "freq", &mut c.floor_frequency, "Hz", 1.0, l),
                );
                settings::setting(
                    ui,
                    &t("building.target_utilization"),
                    Some(&t("ui.building.target_hint")),
                    |ui| opt_number(ui, "target", &mut c.target_utilization, "", 1.0, l),
                );
                if material.has_steel() {
                    settings::setting(
                        ui,
                        &t("building.steel_joints"),
                        Some(&t("ui.building.joints_hint")),
                        |ui| {
                            choice(
                                ui,
                                "joints",
                                &mut c.steel_joints,
                                &[DefaultJoint::Pinned, DefaultJoint::Rigid],
                                true,
                                |v| t(&format!("building.joint.{}", building::id_of(&v))),
                            )
                        },
                    );
                }
                settings::group(ui, &t("ui.building.group.foundations"));
                for (k, id, v) in [
                    ("building.uplift_safety", "fsup", &mut c.uplift_safety),
                    (
                        "building.overturning_safety",
                        "fsover",
                        &mut c.overturning_safety,
                    ),
                    ("building.sliding_safety", "fsslide", &mut c.sliding_safety),
                ] {
                    settings::setting(ui, &t(k), Some(&t("ui.building.safety_hint")), |ui| {
                        opt_number(ui, id, v, "", 1.0, l)
                    });
                }
            }
            Page::Fabrication => {
                let f = &mut b.fabrication;
                settings::setting(
                    ui,
                    &t("building.max_length"),
                    Some(&t("ui.building.max_length_hint")),
                    |ui| opt_number(ui, "maxlen", &mut f.max_length, len_unit, len_k, l),
                );
                settings::setting(
                    ui,
                    &t("building.max_weight"),
                    Some(&t("ui.building.max_weight_hint")),
                    |ui| opt_number(ui, "maxw", &mut f.max_weight, force_unit, force_k, l),
                );
                let joinings = [Joining::Welded, Joining::Bolted];
                for (k, id, v) in [
                    ("building.shop_joints", "shop", &mut f.shop_joints),
                    ("building.site_joints", "site", &mut f.site_joints),
                ] {
                    settings::setting(ui, &t(k), None, |ui| {
                        choice(ui, id, v, &joinings, true, |v| {
                            t(&format!("building.joining.{}", building::id_of(&v)))
                        })
                    });
                }
                settings::setting(
                    ui,
                    &t("building.max_sections"),
                    Some(&t("ui.building.max_sections_hint")),
                    |ui| {
                        let mut v = f.max_sections.map(f64::from);
                        opt_number(ui, "maxsec", &mut v, "", 1.0, l);
                        f.max_sections = v.map(|v| v.round().max(0.0) as u32);
                    },
                );
            }
            Page::Layout => self.building_layout_page(ui, d, len_unit, len_k),
        }
    }

    fn building_layout_page(
        &mut self,
        ui: &mut Ui,
        d: &mut BuildingDialog,
        len_unit: &str,
        len_k: f64,
    ) {
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let Some(s) = &self.session else { return };
        let m = s.model();
        let (grids, levels) = (m.grids.len(), m.levels.len());
        settings::group(ui, &t("ui.building.group.grid"));
        if !d.new || grids > 0 {
            settings::note(
                ui,
                &tra(l, "ui.building.grid_exists", &[("n", &grids.to_string())]),
            );
        } else {
            settings::switch_setting(
                ui,
                &t("ui.building.make_grid"),
                Some(&t("ui.building.make_grid_hint")),
                &mut d.make_grid,
            );
            if d.make_grid {
                for (k, v) in [("ui.grid.x", &mut d.grid_x), ("ui.grid.y", &mut d.grid_y)] {
                    settings::setting(ui, &t(k), None, |ui| {
                        let ok = app_api::parse_spacing(v).is_ok();
                        let tk = crate::theme::of(ui);
                        let mut field = egui::TextEdit::singleline(v).desired_width(220.0);
                        if !ok {
                            field = field.text_color(tk.error);
                        }
                        ui.add(field);
                    });
                }
            }
        }
        settings::group(ui, &t("ui.building.group.levels"));
        if !d.new || levels > 0 {
            settings::note(
                ui,
                &tra(l, "ui.building.levels_exist", &[("n", &levels.to_string())]),
            );
            return;
        }
        settings::switch_setting(
            ui,
            &t("ui.building.make_levels"),
            Some(&t("ui.building.make_levels_hint")),
            &mut d.make_levels,
        );
        if !d.make_levels {
            return;
        }
        let st = &mut d.storeys;
        settings::setting(ui, &t("ui.building.base"), None, |ui| {
            dialog::number(ui, &mut st.base, len_unit, len_k, 0.05, 110.0);
        });
        settings::setting(ui, &t("ui.building.first"), None, |ui| {
            dialog::number(ui, &mut st.first, len_unit, len_k, 0.05, 110.0);
        });
        settings::setting(ui, &t("ui.building.typical"), None, |ui| {
            let mut n = st.typical as u32;
            ui.add_sized(
                [110.0, crate::theme::space::FIELD],
                egui::DragValue::new(&mut n).range(0..=200),
            );
            st.typical = n as usize;
        });
        if st.typical > 0 {
            settings::setting(ui, &t("ui.building.height"), None, |ui| {
                dialog::number(ui, &mut st.height, len_unit, len_k, 0.05, 110.0);
            });
        }
        let f = self.fmt();
        match st.levels() {
            Ok(levels) => {
                let top = levels.last().map_or(0.0, |l| l.1);
                settings::note(
                    ui,
                    &tra(
                        l,
                        "ui.building.levels_preview",
                        &[
                            ("n", &levels.len().to_string()),
                            ("top", &f.quantity(Quantity::Length, top)),
                        ],
                    ),
                );
            }
            Err(e) => settings::note(ui, &e),
        }
    }
}

/// A one-line text field.
fn text(ui: &mut Ui, v: &mut String) {
    ui.add(egui::TextEdit::singleline(v).desired_width(300.0));
}

/// A drop-down of `options`; `optional` adds "—" (not given) first.
fn choice<T: PartialEq + Copy>(
    ui: &mut Ui,
    id: &str,
    v: &mut Option<T>,
    options: &[T],
    optional: bool,
    label: impl Fn(T) -> String,
) {
    let none = "—".to_string();
    egui::ComboBox::from_id_salt(("building", id))
        .width(220.0)
        .selected_text(v.map(&label).unwrap_or(none.clone()))
        .show_ui(ui, |ui| {
            if optional {
                ui.selectable_value(v, None, none);
            }
            for o in options {
                ui.selectable_value(v, Some(*o), label(*o));
            }
        });
}

/// A drop-down of material names; "—" leaves it to the workspace.
fn name_choice(ui: &mut Ui, id: &str, v: &mut Option<String>, options: &[String]) {
    let none = "—".to_string();
    egui::ComboBox::from_id_salt(("building", id))
        .width(220.0)
        .selected_text(v.clone().unwrap_or(none.clone()))
        .show_ui(ui, |ui| {
            ui.selectable_value(v, None, none);
            // a name the workspace does not list (set by a command) stays pickable
            if let Some(cur) = v.clone()
                && !options.contains(&cur)
            {
                ui.selectable_value(v, Some(cur.clone()), cur);
            }
            for o in options {
                ui.selectable_value(v, Some(o.clone()), o);
            }
        });
}

/// A number that may be left empty (not given), shown as `si · k` with `unit`.
fn opt_number(ui: &mut Ui, id: &str, v: &mut Option<f64>, unit: &str, k: f64, l: Locale) {
    let key = ui.id().with(("building-num", id));
    let shown = || {
        v.map(|x| {
            let s = format!("{}", (x * k * 1e6).round() / 1e6);
            if l.decimal_separator() == ',' {
                s.replace('.', ",")
            } else {
                s
            }
        })
        .unwrap_or_default()
    };
    let mut buf = ui.data(|d| d.get_temp::<String>(key)).unwrap_or_else(shown);
    // right to left: the unit, then the field
    if !unit.is_empty() {
        ui.label(unit);
    }
    let tk = crate::theme::of(ui);
    let parsed = |s: &str| -> Option<Option<f64>> {
        let s = s.trim().replace(',', ".");
        if s.is_empty() {
            return Some(None);
        }
        s.parse::<f64>().ok().filter(|x| x.is_finite()).map(Some)
    };
    let bad = parsed(&buf).is_none();
    let mut field = egui::TextEdit::singleline(&mut buf)
        .desired_width(90.0)
        .hint_text("—");
    if bad {
        field = field.text_color(tk.error);
    }
    let r = ui.add(field);
    if r.changed()
        && let Some(x) = parsed(&buf)
    {
        *v = x.map(|x| x / k);
    }
    if r.has_focus() {
        ui.data_mut(|d| d.insert_temp(key, buf));
    } else {
        ui.data_mut(|d| d.remove::<String>(key));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws `add` in a headless frame (no window).
    fn draw(mut add: impl FnMut(&mut Ui)) {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| add(ui));
            out.textures_delta.clear();
        }
    }

    #[test]
    fn optional_numbers_and_choices_draw() {
        let mut v = Some(350.0);
        let mut c: Option<Stability> = None;
        draw(|ui| {
            opt_number(ui, "x", &mut v, "", 1.0, Locale::PtBr);
            choice(ui, "c", &mut c, &Stability::ALL, true, |s| format!("{s:?}"));
        });
        assert_eq!(v, Some(350.0));
    }

    fn texts(app: &mut StructureApp, ctx: &egui::Context) -> Vec<String> {
        fn collect(s: &egui::Shape, out: &mut Vec<String>) {
            match s {
                egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
                _ => {}
            }
        }
        let mut out = vec![];
        for _ in 0..3 {
            let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
                app.building_window(ui.ctx());
            });
            out.clear();
            for c in &full.shapes {
                collect(&c.shape, &mut out);
            }
            full.textures_delta.clear();
        }
        out
    }

    /// The assistant opens on a model without a building, shows every page, and its commands
    /// set the building, the grid and the levels up in one step; afterwards the window edits.
    #[test]
    fn the_assistant_sets_the_building_up_and_then_edits_it() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = StructureApp::new(
            &cc,
            Args {
                file: None,
                lang: Some(Locale::PtBr),
            },
        );
        app.session = Some(Session::new_in("Torre", "pt-BR", "br-abnt"));
        app.open_building();
        let has = |t: &[String], x: &str| t.iter().any(|s| s.contains(x));
        let t = texts(&mut app, &ctx);
        assert!(has(&t, "Nova edificação") && has(&t, "Cliente"), "{t:?}");
        assert!(has(&t, "Avançar") && !has(&t, "8. Eixos"), "{t:?}");
        for page in Page::ALL {
            app.building.as_mut().unwrap().page = page;
            let t = texts(&mut app, &ctx);
            assert!(app.building.is_some(), "{page:?} closed the window");
            assert!(!t.is_empty(), "{page:?}");
        }
        let t = texts(&mut app, &ctx);
        assert!(
            has(&t, "Criar edificação") && has(&t, "pavimentos"),
            "{t:?}"
        );
        // steel: the fabrication page joins the list
        let d = app.building.as_mut().unwrap();
        d.settings.system.material = Some(SystemMaterial::Steel);
        d.settings.identification.client = "ACME".into();
        let t = texts(&mut app, &ctx);
        assert!(has(&t, "Fabricação"), "{t:?}");
        let cmds = app
            .building_commands(app.building.as_ref().unwrap())
            .unwrap();
        assert!(app.run("t", cmds));
        let m = app.session.as_ref().unwrap().model();
        assert_eq!(m.building.as_ref().unwrap().identification.client, "ACME");
        assert_eq!((m.grids.len(), m.levels.len()), (7, 5));
        assert_eq!(
            m.levels
                .values()
                .map(|l| l.name.as_str())
                .filter(|n| *n == "Pavimento 2")
                .count(),
            1
        );
        // the second time it edits: no grid or levels to make
        app.building = None;
        app.open_building();
        let t = texts(&mut app, &ctx);
        assert!(
            has(&t, "Edificação") && has(&t, "OK") && !has(&t, "Avançar"),
            "{t:?}"
        );
        let d = app.building.as_ref().unwrap();
        assert!(
            app.building_commands(d).unwrap().is_empty(),
            "nothing changed"
        );
    }

    #[test]
    fn steel_shows_the_fabrication_page() {
        let mut d = BuildingDialog {
            new: true,
            page: Page::Project,
            name: "t".into(),
            settings: BuildingSettings::default(),
            make_grid: true,
            grid_x: "0 6".into(),
            grid_y: "0 5".into(),
            make_levels: true,
            storeys: Storeys {
                base: 0.0,
                first: 3.0,
                typical: 1,
                height: 3.0,
                names: ["G".into(), "F{n}".into(), "R".into()],
            },
        };
        assert!(!d.pages().contains(&Page::Fabrication));
        d.settings.system.material = Some(SystemMaterial::Steel);
        assert!(d.pages().contains(&Page::Fabrication));
    }
}
