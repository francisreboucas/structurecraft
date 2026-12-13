//! The Home screen (`docs/home-ui-study.md`), after ConstructCraft's: the project commands and
//! a first-steps checklist down the left; on the right, the early-stage notice, the ways to
//! start (a blank project, the office templates, the examples) and the recent projects as cards
//! that carry their engineering state.
//!
//! It is shown when no project is open, and over an open project from the File page or
//! Ctrl+Shift+H (Esc goes back). It never reads a project file: what it shows comes from
//! [`store`], probed on a worker thread.

pub(crate) mod environments;
pub(crate) mod store;

use std::collections::HashMap;
use std::sync::mpsc::Receiver;

use serde::{Deserialize, Serialize};

use super::*;
use store::{Probe, Summary};

/// The bundled examples: id, name key and the command files that build them, in order (the
/// components are placed on the frame, as in the README).
pub(crate) const EXAMPLES: &[(&str, &str, &[&str])] = &[
    (
        "mixed-frame",
        "ui.home.ex.frame",
        &[include_str!("../../../../../examples/mixed-frame.json")],
    ),
    (
        "flat-slab",
        "ui.home.ex.flat_slab",
        &[include_str!("../../../../../examples/flat-slab.json")],
    ),
    (
        "slab-floor",
        "ui.home.ex.slab_floor",
        &[include_str!("../../../../../examples/slab-floor.json")],
    ),
    (
        "concrete-foundations",
        "ui.home.ex.foundations",
        &[include_str!(
            "../../../../../examples/concrete-foundations.json"
        )],
    ),
    (
        "components",
        "ui.home.ex.components",
        &[
            include_str!("../../../../../examples/mixed-frame.json"),
            include_str!("../../../../../examples/components.json"),
        ],
    ),
];

/// Where the Home settings are remembered.
pub(crate) const STORAGE_KEY: &str = "home.v1";

const SIDE_WIDTH: f32 = 240.0;
/// The main column stops growing past this, so the cards stay together on wide screens.
const MAX_WIDTH: f32 = 1240.0;
/// A recent project's card: thumbnail size (3:2) and the text under it.
const CARD: egui::Vec2 = egui::vec2(208.0, 139.0);
const CARD_TEXT: f32 = 70.0;
const GAP: f32 = 16.0;
/// How long a probe of the recent files stays fresh while Home is shown.
const PROBE_EVERY: Duration = Duration::from_secs(10);

/// The first steps a new user is walked through; each ticks itself when done.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Steps {
    pub example: bool,
    pub project: bool,
    pub report: bool,
    pub proposal: bool,
}

impl Steps {
    fn done(&self) -> usize {
        [self.example, self.project, self.report, self.proposal]
            .iter()
            .filter(|b| **b)
            .count()
    }
}

/// Home settings that last between runs.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct HomePrefs {
    /// Pinned projects, kept on top of the list and never pushed out of it.
    #[serde(default)]
    pub pins: Vec<PathBuf>,
    /// Recent projects as a list instead of cards.
    #[serde(default)]
    pub list: bool,
    /// At start-up, reopen the last project instead of showing Home.
    #[serde(default)]
    pub reopen_last: bool,
    /// Folder of the office templates (`.stcad` files whose settings a new project takes).
    #[serde(default)]
    pub templates_dir: Option<PathBuf>,
    #[serde(default)]
    pub steps: Steps,
    /// The first-steps checklist was dismissed.
    #[serde(default)]
    pub steps_hidden: bool,
}

/// The Home screen's state.
#[derive(Default)]
pub(crate) struct HomeState {
    /// Shown over the open project.
    pub open: bool,
    pub prefs: HomePrefs,
    query: String,
    /// Keyboard cursor in the shown list of recent projects.
    cursor: usize,
    /// Put the keyboard in the search field next frame.
    focus_search: bool,
    probes: HashMap<PathBuf, Probe>,
    thumbs: HashMap<PathBuf, (u64, egui::TextureHandle)>,
    probe_rx: Option<Receiver<Probe>>,
    probed: Option<(Instant, Vec<PathBuf>)>,
    templates: Vec<PathBuf>,
    templates_rx: Option<Receiver<Vec<PathBuf>>>,
    templates_at: Option<(Instant, Option<PathBuf>)>,
    /// Example thumbnails, rendered once each.
    example_thumbs: HashMap<usize, Option<egui::TextureHandle>>,
    /// What the last environment action did (a folder made, or why not).
    pub env_note: Option<(String, bool)>,
    /// The window of the standards and libraries is open.
    pub envs_open: bool,
}

impl HomeState {
    pub fn load(json: Option<String>) -> Self {
        Self {
            prefs: json
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default(),
            ..Default::default()
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(&self.prefs).unwrap_or_default()
    }

    /// The last probe found `path` missing (unknown paths count as present).
    pub fn missing(&self, path: &Path) -> bool {
        self.probes.get(path).is_some_and(|p| !p.exists)
    }

    pub fn is_pinned(&self, path: &Path) -> bool {
        self.prefs.pins.iter().any(|p| p == path)
    }

    /// Probe again on the next frame Home is shown (a project was saved or left).
    pub fn stale(&mut self) {
        self.probed = None;
    }
}

/// What a click on Home asks for, done once the screen is drawn.
enum Do {
    New(Option<PathBuf>),
    Open(PathBuf),
    Example(usize),
    Locate(PathBuf),
    Forget(PathBuf),
    Pin(PathBuf),
    Reveal(PathBuf),
    Back,
    Run(Action),
    PickTemplates,
    HideSteps,
    List(bool),
    /// Opens the window of the standards and libraries (environments).
    Environments,
}

impl StructureApp {
    /// Keep the probes of the recent projects and the template list fresh (Home or the File
    /// page is shown), and take in what the workers found.
    pub(crate) fn home_probe(&mut self, ctx: &egui::Context) {
        let h = &mut self.home;
        if let Some(rx) = &h.probe_rx {
            for p in rx.try_iter() {
                h.probes.insert(p.path.clone(), p);
            }
        }
        if let Some(rx) = &h.templates_rx
            && let Ok(v) = rx.try_recv()
        {
            h.templates = v;
            h.templates_rx = None;
        }
        // thumbnails become textures on this thread
        for p in h.probes.values_mut() {
            let (Some(img), Some(rev)) = (
                p.thumb.take(),
                p.summary.as_ref().and_then(|s| s.thumb_revision),
            ) else {
                continue;
            };
            let tex = ctx.load_texture(
                format!("home-{}", p.path.display()),
                img,
                egui::TextureOptions::LINEAR,
            );
            h.thumbs.insert(p.path.clone(), (rev, tex));
        }
        let due = h
            .probed
            .as_ref()
            .is_none_or(|(at, list)| at.elapsed() > PROBE_EVERY || *list != self.recent);
        if due {
            h.probe_rx = Some(store::probe(self.recent.clone(), ctx.clone()));
            h.probed = Some((Instant::now(), self.recent.clone()));
        }
        let dir = h.prefs.templates_dir.clone();
        let due = h
            .templates_at
            .as_ref()
            .is_none_or(|(at, d)| at.elapsed() > PROBE_EVERY || *d != dir);
        if due {
            h.templates_at = Some((Instant::now(), dir.clone()));
            match dir {
                Some(d) => h.templates_rx = Some(store::list_templates(d, ctx.clone())),
                None => h.templates.clear(),
            }
        }
    }

    /// Writes the engineering summary of the open project (after its checks are computed).
    pub(crate) fn home_summary(&mut self) {
        let Some(s) = &self.session else { return };
        let Some(path) = s.path().map(Path::to_path_buf) else {
            return;
        };
        let m = s.model();
        let worst = self
            .checks
            .iter()
            .filter(|c| c.status != CheckStatus::NotApplicable)
            .map(|c| c.utilization)
            .fold(None, |a: Option<f64>, u| Some(a.map_or(u, |a| a.max(u))));
        let failing: BTreeSet<Id> = self
            .checks
            .iter()
            .filter(|c| c.status == CheckStatus::Fail)
            .map(|c| c.element)
            .collect();
        let summary = Summary {
            file_mtime_ms: store::mtime_ms(&path).unwrap_or_else(store::now_ms),
            revision: m.revision,
            workspace: m.info.workspace.clone(),
            units: units_tag(self.units).into(),
            elements: m.elements.len(),
            worst,
            failing: failing.len(),
            thumb_revision: None,
        };
        store::write_summary(&path, summary);
    }

    /// Renders the open project's thumbnail if the stored one shows an older revision (the
    /// project is being left, or Home is opened over it).
    pub(crate) fn home_snapshot(&mut self) {
        let Some(path) = self
            .session
            .as_ref()
            .and_then(|s| s.path())
            .map(Path::to_path_buf)
        else {
            return;
        };
        // the checks (and with them the summary) of the revision being left
        self.sync_checks_now();
        // written again even at the same revision: the file's time may have moved (proposals)
        self.home_summary();
        let (Some(s), Some(rs)) = (&self.session, &self.render_state) else {
            return;
        };
        let rev = s.model().revision;
        if store::read_summary(&path).and_then(|x| x.thumb_revision) == Some(rev) {
            return;
        }
        let (yaw, pitch) = View::Iso.angles();
        if let Some(img) = crate::view3d::picture(rs, s.model(), yaw, pitch, false, store::THUMB_PX)
        {
            store::write_thumb(&path, rev, &img);
        }
        self.home.stale();
    }

    /// Opens Home over the open project (or closes it).
    pub(crate) fn toggle_home(&mut self) {
        if self.home.open || self.session.is_none() {
            self.home.open = false;
            return;
        }
        self.home_snapshot();
        self.home.open = true;
        self.home.cursor = 0;
        self.backstage = None;
    }

    /// The Home screen, in the central area.
    pub(crate) fn home(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.home_probe(&ctx);
        let t = crate::theme::of(ui);
        let mut todo: Option<Do> = None;
        egui::Panel::left("home-side")
            .resizable(false)
            .exact_size(SIDE_WIDTH)
            .frame(
                egui::Frame::new()
                    .fill(t.bg_faint)
                    .inner_margin(egui::Margin::symmetric(14, 18)),
            )
            .show(ui, |ui| {
                if let Some(d) = self.home_side(ui) {
                    todo = Some(d);
                }
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(t.bg_panel)
                    .inner_margin(egui::Margin::symmetric(28, 20)),
            )
            .show(ui, |ui| {
                if let Some(d) = self.home_main(ui) {
                    todo = Some(d);
                }
            });
        if let Some(d) = self.home_keys(&ctx) {
            todo = Some(d);
        }
        self.home_do(&ctx, todo);
    }

    fn home_do(&mut self, ctx: &egui::Context, todo: Option<Do>) {
        let Some(todo) = todo else { return };
        match todo {
            Do::New(template) => {
                self.new_form.template = template;
                self.new_form.open = true;
                self.new_form.focus = true;
            }
            Do::Open(p) => {
                self.home.open = false;
                self.open_path(&p);
            }
            Do::Example(i) => {
                self.home.open = false;
                self.action_example(i);
            }
            Do::Locate(old) => {
                let dir = old.parent().filter(|d| d.exists());
                let mut dialog = self.file_dialog();
                if let Some(d) = dir {
                    dialog = dialog.set_directory(d);
                }
                if let Some(new) = dialog.pick_file() {
                    for p in self
                        .recent
                        .iter_mut()
                        .chain(self.home.prefs.pins.iter_mut())
                    {
                        if *p == old {
                            *p = new.clone();
                        }
                    }
                    store::forget(&old);
                    self.home.stale();
                }
            }
            Do::Forget(p) => {
                self.recent.retain(|r| r != &p);
                self.home.prefs.pins.retain(|r| r != &p);
                store::forget(&p);
            }
            Do::Pin(p) => {
                let pins = &mut self.home.prefs.pins;
                if pins.contains(&p) {
                    pins.retain(|r| r != &p);
                } else {
                    pins.push(p);
                }
            }
            Do::Reveal(p) => reveal(&p),
            Do::Back => self.home.open = false,
            Do::Run(a) => self.dispatch(ctx, a),
            Do::PickTemplates => {
                if let Some(d) = rfd::FileDialog::new().pick_folder() {
                    self.home.prefs.templates_dir = Some(d);
                }
            }
            Do::HideSteps => self.home.prefs.steps_hidden = true,
            Do::Environments => self.home.envs_open = true,
            Do::List(on) => self.home.prefs.list = on,
        }
    }

    // ------------------------------------------------------------------ sidebar

    fn home_side(&mut self, ui: &mut Ui) -> Option<Do> {
        let l = self.locale;
        let t = crate::theme::of(ui);
        let mut todo = None;
        ui.spacing_mut().item_spacing.y = 8.0;
        if self.session.is_some() {
            let label = tr(l, "ui.home.back");
            if side_button(ui, None, &label, Some("Esc"), false).clicked() {
                todo = Some(Do::Back);
            }
            ui.add_space(14.0);
        }
        let short = |a: &Action| {
            commands::get(a)
                .and_then(|s| s.shortcut_text(ui.ctx()))
                .unwrap_or_default()
        };
        let (new_key, open_key) = (short(&Action::New), short(&Action::Open));
        // the one thing most people come here for, then the other way in
        if side_button(
            ui,
            Some(Icon::New),
            &tr(l, "ui.home.new"),
            Some(&new_key),
            true,
        )
        .clicked()
        {
            todo = Some(Do::New(None));
        }
        if side_button(
            ui,
            Some(Icon::Open),
            &tr(l, "ui.home.open"),
            Some(&open_key),
            false,
        )
        .clicked()
        {
            todo = Some(Do::Run(Action::Open));
        }
        if !self.home.prefs.steps_hidden {
            ui.add_space(22.0);
            let steps = self.home.prefs.steps;
            ui.horizontal(|ui| {
                caption(ui, &tr(l, "ui.home.steps"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(tra(
                            l,
                            "ui.home.steps_done",
                            &[("n", &steps.done().to_string()), ("total", "4")],
                        ))
                        .small()
                        .color(t.text_faint),
                    );
                });
            });
            for (done, key) in [
                (steps.example, "ui.home.step.example"),
                (steps.project, "ui.home.step.project"),
                (steps.report, "ui.home.step.report"),
                (steps.proposal, "ui.home.step.proposal"),
            ] {
                step_row(ui, done, &tr(l, key));
            }
            if ui
                .link(RichText::new(tr(l, "ui.home.steps_hide")).small())
                .clicked()
            {
                todo = Some(Do::HideSteps);
            }
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            for a in [Action::About, Action::Help, Action::Preferences] {
                let Some(spec) = commands::get(&a) else {
                    continue;
                };
                if nav_row(ui, spec.icon, &spec.title(l)).clicked() {
                    todo = Some(Do::Run(a));
                }
            }
            // the standards new projects can follow: looked after here, chosen in New project
            if nav_row(ui, Some(Icon::Material), &tr(l, "ui.envs.open"))
                .on_hover_text(tr(l, "ui.envs.open_tip"))
                .clicked()
            {
                todo = Some(Do::Environments);
            }
        });
        todo
    }

    // ------------------------------------------------------------------ main area

    fn home_main(&mut self, ui: &mut Ui) -> Option<Do> {
        let l = self.locale;
        let t = crate::theme::of(ui);
        let mut todo = None;
        egui::ScrollArea::vertical()
            .id_salt("home-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // one readable column, centred on wide screens
                let w = ui.available_width().min(MAX_WIDTH);
                let pad = ((ui.available_width() - w) / 2.0).max(0.0);
                ui.horizontal(|ui| {
                    ui.add_space(pad);
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        if let Some(d) = self.home_column(ui, t) {
                            todo = Some(d);
                        }
                    });
                });
            });
        let _ = l;
        todo
    }

    fn home_column(&mut self, ui: &mut Ui, t: &crate::theme::Tokens) -> Option<Do> {
        let l = self.locale;
        let mut todo = None;
        let first_time = self.recent.is_empty();
        if first_time {
            // nothing to come back to yet: say what this is and the two ways in
            ui.add_space(12.0);
            ui.label(
                RichText::new(tr(l, "ui.home.welcome"))
                    .size(26.0)
                    .strong()
                    .color(t.text),
            );
            ui.add_space(2.0);
            ui.label(
                RichText::new(tr(l, "ui.welcome.tagline"))
                    .size(14.5)
                    .color(t.text_weak),
            );
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if crate::app::dialog::primary_button(ui, &tr(l, "ui.home.new"), true).clicked() {
                    todo = Some(Do::New(None));
                }
                if crate::app::dialog::secondary_button(ui, &tr(l, "ui.home.open")).clicked() {
                    todo = Some(Do::Run(Action::Open));
                }
                ui.label(
                    RichText::new(tr(l, "ui.welcome.drop"))
                        .small()
                        .color(t.text_faint),
                );
            });
            ui.add_space(18.0);
        }
        // the early-stage notice, until the codes are complete
        egui::Frame::new()
            .fill(t.accent_soft)
            .corner_radius(6)
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(tr(l, "ui.about.early")).color(t.text));
            });
        ui.add_space(20.0);
        if !first_time {
            if let Some(d) = self.recent_section(ui) {
                todo = Some(d);
            }
            ui.add_space(26.0);
        }
        section_bar(
            ui,
            &tr(l, "ui.home.start"),
            Some(&tr(l, "ui.home.start_hint")),
        );
        if let Some(d) = self.start_row(ui) {
            todo = Some(d);
        }
        ui.add_space(26.0);
        section_bar(
            ui,
            &tr(l, "ui.home.examples"),
            Some(&tr(l, "ui.home.examples_hint")),
        );
        if let Some(d) = self.examples_row(ui) {
            todo = Some(d);
        }
        if !first_time {
            ui.add_space(18.0);
            ui.label(RichText::new(tr(l, "ui.welcome.drop")).color(t.text_faint));
        }
        ui.add_space(12.0);
        todo
    }

    /// A blank project and the office's templates as compact tiles; the templates folder as
    /// a quiet link at the end of the row.
    fn start_row(&mut self, ui: &mut Ui) -> Option<Do> {
        let l = self.locale;
        let t = crate::theme::of(ui);
        let mut todo = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(GAP, GAP);
            if start_tile(
                ui,
                Icon::New,
                &tr(l, "ui.home.blank"),
                &tr(l, "ui.home.blank_desc"),
                true,
            )
            .clicked()
            {
                todo = Some(Do::New(None));
            }
            for p in self.home.templates.clone() {
                let name = p
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if start_tile(
                    ui,
                    Icon::Report,
                    &name,
                    &tr(l, "ui.home.template_desc"),
                    false,
                )
                .on_hover_text(tr(l, "ui.home.template_tip"))
                .clicked()
                {
                    todo = Some(Do::New(Some(p)));
                }
            }
            // the office templates: set up once, then they show as tiles here
            ui.vertical(|ui| {
                ui.add_space(14.0);
                let key = if self.home.prefs.templates_dir.is_none() {
                    "ui.home.templates_pick"
                } else {
                    "ui.home.templates_change"
                };
                if ui
                    .link(RichText::new(tr(l, key)).small())
                    .on_hover_text(tr(l, "ui.home.templates_tip"))
                    .clicked()
                {
                    todo = Some(Do::PickTemplates);
                }
                if let Some(d) = &self.home.prefs.templates_dir {
                    ui.label(
                        RichText::new(d.display().to_string())
                            .small()
                            .color(t.text_faint),
                    );
                }
            });
        });
        todo
    }

    /// The examples, each with what it shows; they open unsaved.
    fn examples_row(&mut self, ui: &mut Ui) -> Option<Do> {
        let l = self.locale;
        let mut todo = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(GAP, GAP);
            for (i, (_, key, _)) in EXAMPLES.iter().enumerate() {
                let tex = self.example_thumb(ui.ctx(), i);
                let pic = tex.map_or(StartPic::Icon(Icon::Example), StartPic::Image);
                let desc = tr(l, &key.replace("ui.home.ex.", "ui.home.exd."));
                let r = home_card(ui, pic, &tr(l, key), &desc, None, false);
                if r.on_hover_text(tr(l, "ui.home.example_tip")).clicked() {
                    todo = Some(Do::Example(i));
                }
            }
        });
        todo
    }

    /// The thumbnail of example `i`, rendered once (one new one per frame).
    fn example_thumb(&mut self, ctx: &egui::Context, i: usize) -> Option<egui::TextureHandle> {
        if let Some(t) = self.home.example_thumbs.get(&i) {
            return t.clone();
        }
        let rs = self.render_state.clone()?;
        // one render per frame keeps the first frame of Home quick
        if self.home.example_thumbs.len() > ctx.cumulative_pass_nr() as usize {
            return None;
        }
        let tex = example_session(i, &self.new_workspace, self.locale)
            .and_then(|s| {
                let (yaw, pitch) = View::Iso.angles();
                crate::view3d::picture(&rs, s.model(), yaw, pitch, false, [264, 176])
            })
            .map(|img| ctx.load_texture(format!("home-ex-{i}"), img, Default::default()));
        self.home.example_thumbs.insert(i, tex.clone());
        tex
    }

    /// The recent projects: search, cards or list, pins first.
    fn recent_section(&mut self, ui: &mut Ui) -> Option<Do> {
        let l = self.locale;
        let t = crate::theme::of(ui);
        let mut todo = None;
        let list = self.home.prefs.list;
        // the section bar, with the search and the view toggle at its right
        let (bar, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 38.0), egui::Sense::hover());
        ui.painter().rect_filled(bar, 4.0, t.bg_faint);
        ui.painter().text(
            egui::pos2(bar.left() + 14.0, bar.center().y),
            egui::Align2::LEFT_CENTER,
            tr(l, "ui.home.continue").to_uppercase(),
            egui::FontId::proportional(12.5),
            t.text,
        );
        let mut right = egui::Rect::from_min_max(
            egui::pos2(bar.right() - 380.0, bar.top() + 5.0),
            egui::pos2(bar.right() - 8.0, bar.bottom() - 5.0),
        );
        right.set_left(right.left().max(bar.left() + 140.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(right), |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .selectable_label(list, tr(l, "ui.home.view_list"))
                    .clicked()
                {
                    todo = Some(Do::List(true));
                }
                if ui
                    .selectable_label(!list, tr(l, "ui.home.view_cards"))
                    .clicked()
                {
                    todo = Some(Do::List(false));
                }
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.home.query)
                        .id(egui::Id::new("home-search"))
                        .hint_text(tr(l, "ui.home.search"))
                        .desired_width(ui.available_width().min(220.0)),
                );
                if self.home.focus_search {
                    r.request_focus();
                    self.home.focus_search = false;
                }
            });
        });
        ui.add_space(14.0);
        let shown = self.shown_recent();
        if self.recent.is_empty() {
            ui.label(RichText::new(tr(l, "ui.home.recent_empty")).color(t.text_weak));
            return todo;
        }
        if shown.is_empty() {
            ui.label(RichText::new(tr(l, "ui.home.no_match")).color(t.text_weak));
            return todo;
        }
        self.home.cursor = self.home.cursor.min(shown.len() - 1);
        if list {
            for (i, p) in shown.iter().enumerate() {
                if let Some(d) = self.recent_row(ui, p, i == self.home.cursor) {
                    todo = Some(d);
                }
            }
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(GAP, GAP);
                for (i, p) in shown.iter().enumerate() {
                    if let Some(d) = self.recent_card(ui, p, i == self.home.cursor) {
                        todo = Some(d);
                    }
                }
            });
        }
        todo
    }

    /// The recent projects shown: those matching the search, pins first.
    fn shown_recent(&self) -> Vec<PathBuf> {
        let q = self.home.query.trim().to_lowercase();
        let pinned = self
            .home
            .prefs
            .pins
            .iter()
            .filter(|p| self.recent.contains(p));
        let rest = self.recent.iter().filter(|p| !self.home.is_pinned(p));
        pinned
            .chain(rest)
            .filter(|p| q.is_empty() || p.to_string_lossy().to_lowercase().contains(&q))
            .cloned()
            .collect()
    }

    /// Facts shown about a recent project: (text, tone) chips, and its accessible description.
    fn facts(&self, path: &Path) -> (Vec<(String, Tone)>, String) {
        let l = self.locale;
        let mut chips = vec![];
        let Some(p) = self.home.probes.get(path) else {
            return (chips, String::new());
        };
        if !p.exists {
            chips.push((tr(l, "ui.backstage.missing"), Tone::Warn));
        } else {
            if let Some(s) = &p.summary {
                let ws = app_api::workspace::workspace(&s.workspace);
                chips.push((
                    format!("{} · {}", ws.title_in(l.tag()), tr(l, units_key(&s.units))),
                    Tone::Plain,
                ));
                if p.changed_outside() {
                    chips.push((tr(l, "ui.home.changed"), Tone::Warn));
                } else if let Some(w) = s.worst {
                    let ratio = format_ratio(l, w);
                    if s.failing > 0 {
                        let key = if s.failing == 1 {
                            "ui.home.failing_one"
                        } else {
                            "ui.home.failing"
                        };
                        let n = s.failing.to_string();
                        chips.push((tra(l, key, &[("n", &n), ("ratio", &ratio)]), Tone::Bad));
                    } else {
                        chips.push((tra(l, "ui.home.passing", &[("ratio", &ratio)]), Tone::Good));
                    }
                } else if s.elements > 0 {
                    chips.push((tr(l, "ui.home.unchecked"), Tone::Plain));
                } else {
                    chips.push((tr(l, "ui.home.empty_model"), Tone::Plain));
                }
            }
            if p.proposals > 0 {
                let key = if p.proposals == 1 {
                    "ui.home.proposals_one"
                } else {
                    "ui.home.proposals"
                };
                chips.push((tra(l, key, &[("n", &p.proposals.to_string())]), Tone::Agent));
            }
            if let Some(m) = p.mtime_ms {
                chips.push((ago(l, m), Tone::Plain));
            }
        }
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut desc = name;
        for (c, _) in &chips {
            desc.push_str(", ");
            desc.push_str(c);
        }
        (chips, desc)
    }

    fn recent_card(&self, ui: &mut Ui, path: &Path, cursor: bool) -> Option<Do> {
        let t = crate::theme::of(ui);
        let missing = self.home.missing(path);
        let (chips, desc) = self.facts(path);
        let size = egui::vec2(CARD.x, CARD.y + CARD_TEXT);
        let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &desc));
        let painter = ui.painter();
        let pic = egui::Rect::from_min_size(rect.min, CARD);
        paint_backdrop(ui, pic, missing);
        match self.home.thumbs.get(path) {
            Some((_, tex)) => {
                let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                let tint = if missing {
                    egui::Color32::WHITE.gamma_multiply(0.35)
                } else {
                    egui::Color32::WHITE
                };
                painter.image(tex.id(), pic.shrink(1.0), uv, tint);
            }
            None => icons::paint(
                painter,
                pic.center(),
                Icon::ViewIso,
                icons::IconSize::Large,
                icons::Tones::of(ui.visuals(), false, false),
                None,
            ),
        }
        let hovered = r.hovered() || cursor;
        let stroke = if hovered {
            egui::Stroke::new(1.5, t.accent)
        } else {
            egui::Stroke::new(1.0, t.border_strong)
        };
        painter.rect_stroke(pic, 4.0, stroke, egui::StrokeKind::Inside);
        if self.home.is_pinned(path) {
            pin_badge(ui, pic, &tr(self.locale, "ui.home.pinned"));
        }
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let color = if missing { t.text_faint } else { t.text };
        let galley = painter.layout_no_wrap(name, egui::FontId::proportional(14.0), color);
        let name_rect = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 2.0, pic.bottom() + 6.0),
            egui::vec2(CARD.x - 4.0, 18.0),
        );
        painter
            .with_clip_rect(name_rect)
            .galley(name_rect.min, galley, color);
        let chip_area =
            egui::Rect::from_min_max(egui::pos2(rect.left(), name_rect.bottom() + 4.0), rect.max);
        paint_chips(ui, chip_area, &chips);
        self.card_menu(&r, path, missing)
    }

    fn recent_row(&self, ui: &mut Ui, path: &Path, cursor: bool) -> Option<Do> {
        let t = crate::theme::of(ui);
        let missing = self.home.missing(path);
        let (chips, desc) = self.facts(path);
        let (rect, r) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 52.0), egui::Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &desc));
        if r.hovered() || cursor {
            ui.painter().rect_filled(rect, 6.0, t.hover);
        }
        let pic = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 8.0, rect.top() + 6.0),
            egui::vec2(60.0, 40.0),
        );
        paint_backdrop(ui, pic, missing);
        if let Some((_, tex)) = self.home.thumbs.get(path) {
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            ui.painter()
                .image(tex.id(), pic.shrink(1.0), uv, egui::Color32::WHITE);
        }
        ui.painter().rect_stroke(
            pic,
            3.0,
            egui::Stroke::new(1.0, t.border),
            egui::StrokeKind::Inside,
        );
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let folder = path
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let left = pic.right() + 12.0;
        let pinned = if self.home.is_pinned(path) {
            "  •"
        } else {
            ""
        };
        ui.painter().text(
            egui::pos2(left, rect.top() + 16.0),
            egui::Align2::LEFT_CENTER,
            format!("{name}{pinned}"),
            egui::FontId::proportional(14.0),
            if missing { t.text_faint } else { t.text },
        );
        let folder_rect = egui::Rect::from_min_max(
            egui::pos2(left, rect.top() + 28.0),
            egui::pos2(rect.center().x - 8.0, rect.bottom()),
        );
        let g = ui
            .painter()
            .layout_no_wrap(folder, egui::FontId::proportional(11.5), t.text_weak);
        ui.painter()
            .with_clip_rect(folder_rect)
            .galley(folder_rect.min, g, t.text_weak);
        let chip_area = egui::Rect::from_min_max(
            egui::pos2(rect.center().x, rect.top() + 16.0),
            rect.max - egui::vec2(8.0, 0.0),
        );
        paint_chips(ui, chip_area, &chips);
        self.card_menu(&r, path, missing)
    }

    /// Click and context menu of a recent project.
    fn card_menu(&self, r: &egui::Response, path: &Path, missing: bool) -> Option<Do> {
        let l = self.locale;
        let mut todo = None;
        let r = r.clone().on_hover_cursor(egui::CursorIcon::PointingHand);
        let r = if missing {
            r.on_hover_text(tr(l, "ui.home.missing_tip"))
        } else {
            r.on_hover_text(path.display().to_string())
        };
        if r.clicked() {
            todo = Some(if missing {
                Do::Locate(path.to_path_buf())
            } else {
                Do::Open(path.to_path_buf())
            });
        }
        r.context_menu(|ui| {
            if missing {
                if ui.button(tr(l, "ui.home.locate")).clicked() {
                    todo = Some(Do::Locate(path.to_path_buf()));
                    ui.close();
                }
            } else {
                if ui.button(tr(l, "ui.action.open")).clicked() {
                    todo = Some(Do::Open(path.to_path_buf()));
                    ui.close();
                }
                if ui.button(tr(l, "ui.home.reveal")).clicked() {
                    todo = Some(Do::Reveal(path.to_path_buf()));
                    ui.close();
                }
            }
            let pin = if self.home.is_pinned(path) {
                "ui.home.unpin"
            } else {
                "ui.home.pin"
            };
            if ui.button(tr(l, pin)).clicked() {
                todo = Some(Do::Pin(path.to_path_buf()));
                ui.close();
            }
            ui.separator();
            if ui.button(tr(l, "ui.backstage.forget")).clicked() {
                todo = Some(Do::Forget(path.to_path_buf()));
                ui.close();
            }
        });
        todo
    }

    /// Arrows move the cursor, Enter opens, typing searches, Delete removes from the list, Esc
    /// clears the search or goes back to the project.
    fn home_keys(&mut self, ctx: &egui::Context) -> Option<Do> {
        if self.dialog_open()
            || self.prefs.is_some()
            || self.palette.open
            || self.backstage.is_some()
            || ctx.memory(|m| m.top_modal_layer()).is_some()
        {
            return None;
        }
        let search = egui::Id::new("home-search");
        let focused = ctx.memory(|m| m.focused());
        let in_search = focused == Some(search);
        if focused.is_some() && !in_search {
            return None;
        }
        let shown = self.shown_recent();
        let cols = if self.home.prefs.list {
            1
        } else {
            let width = ctx.content_rect().width() - SIDE_WIDTH - 56.0;
            (((width + GAP) / (CARD.x + GAP)).floor() as usize).max(1)
        };
        let missing: Vec<bool> = shown.iter().map(|p| self.home.missing(p)).collect();
        let mut cursor = self.home.cursor;
        let mut todo = None;
        ctx.input_mut(|i| {
            let n = shown.len();
            let c = &mut cursor;
            if n > 0 {
                if i.consume_key(Modifiers::NONE, Key::ArrowRight) && !in_search {
                    *c = (*c + 1).min(n - 1);
                }
                if i.consume_key(Modifiers::NONE, Key::ArrowLeft) && !in_search {
                    *c = c.saturating_sub(1);
                }
                if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                    *c = (*c + cols).min(n - 1);
                }
                if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                    *c = c.saturating_sub(cols);
                }
                if i.consume_key(Modifiers::NONE, Key::Enter)
                    && let Some(p) = shown.get(*c)
                {
                    todo = Some(if missing[*c] {
                        Do::Locate(p.clone())
                    } else {
                        Do::Open(p.clone())
                    });
                }
                if !in_search
                    && i.consume_key(Modifiers::NONE, Key::Delete)
                    && let Some(p) = shown.get(*c)
                {
                    todo = Some(Do::Forget(p.clone()));
                }
            }
            if i.consume_key(Modifiers::NONE, Key::Escape) {
                if !self.home.query.is_empty() {
                    self.home.query.clear();
                } else if self.session.is_some() {
                    todo = Some(Do::Back);
                }
            }
            // typing anywhere goes to the search field
            if !in_search {
                let typed: String = i
                    .events
                    .iter()
                    .filter_map(|e| match e {
                        egui::Event::Text(t) => Some(t.as_str()),
                        _ => None,
                    })
                    .collect();
                if !typed.trim().is_empty() {
                    self.home.query.push_str(&typed);
                    self.home.focus_search = true;
                    cursor = 0;
                }
            }
        });
        self.home.cursor = cursor;
        todo
    }
}

/// An example as an unsaved project: in `workspace` when it builds there, else in the
/// workspace it was written for.
/// Makes an environment of one's own based on `from` in the user's environments folder, under
/// the first free id `<from>-office`, `<from>-office-2`…: an independent copy to edit as text
/// (served from the next start).
pub(crate) fn based_on(from: &str) -> Result<PathBuf, String> {
    use app_api::environment::files;
    let src = files::find(from).ok_or_else(|| format!("unknown environment '{from}'"))?;
    let dir = files::user_dir().ok_or("no configuration folder found: set STCAD_HOME")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let id = (1..)
        .map(|n| {
            if n == 1 {
                format!("{}-office", src.spec.id)
            } else {
                format!("{}-office-{n}", src.spec.id)
            }
        })
        .find(|id| files::find(id).is_none() && !dir.join(id).exists())
        .expect("a free id");
    files::create(&dir, &id, src, &[]).map_err(|r| {
        r.iter()
            .map(|r| r.to_string())
            .collect::<Vec<_>>()
            .join("; ")
    })
}

pub(crate) fn example_session(i: usize, workspace: &str, locale: Locale) -> Option<Session> {
    let (_, key, files) = EXAMPLES.get(i)?;
    let mut cmds: Vec<Command> = vec![];
    for json in *files {
        cmds.extend(serde_json::from_str::<Vec<Command>>(json).ok()?);
    }
    let name = tr(locale, key);
    let ctx = ExecContext::local_human(Origin::Gui, tr(locale, "ui.example.intent"));
    for ws in [workspace, app_api::workspace::default_id()] {
        let mut s = Session::new_in(&name, locale.tag(), ws);
        if s.execute(&cmds, &ctx).is_ok() {
            return Some(s);
        }
    }
    None
}

/// Unit preset tag, as the app's storage writes it.
pub(crate) fn units_tag(u: UnitSystem) -> &'static str {
    match u {
        UnitSystem::SiKn => "si",
        UnitSystem::MksTf => "mks",
        UnitSystem::Imperial => "imperial",
    }
}

fn units_key(tag: &str) -> &'static str {
    match tag {
        "mks" => "ui.home.units.mks",
        "imperial" => "ui.home.units.imperial",
        _ => "ui.home.units.si",
    }
}

fn format_ratio(l: Locale, u: f64) -> String {
    let s = format!("{u:.2}");
    if l == Locale::PtBr {
        s.replace('.', ",")
    } else {
        s
    }
}

/// When a file was written, said the short way: "5 min ago", "yesterday", a date.
fn ago(l: Locale, ms: u64) -> String {
    let secs = store::now_ms().saturating_sub(ms) / 1000;
    let n = |v: u64| v.to_string();
    match secs {
        0..60 => tr(l, "ui.home.ago.now"),
        60..3600 => tra(l, "ui.home.ago.min", &[("n", &n(secs / 60))]),
        3600..86_400 => tra(l, "ui.home.ago.hours", &[("n", &n(secs / 3600))]),
        86_400..172_800 => tr(l, "ui.home.ago.yesterday"),
        172_800..2_592_000 => tra(l, "ui.home.ago.days", &[("n", &n(secs / 86_400))]),
        _ => {
            let (y, m, d) = civil(ms / 86_400_000);
            if l == Locale::PtBr {
                format!("{d:02}/{m:02}/{y}")
            } else {
                format!("{y}-{m:02}-{d:02}")
            }
        }
    }
}

/// Year, month and day of a day count since 1970-01-01 (Howard Hinnant's algorithm).
fn civil(days: u64) -> (i64, u32, u32) {
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Shows `path` in the system's file manager.
pub(crate) fn reveal(path: &Path) {
    #[cfg(target_os = "windows")]
    let r = std::process::Command::new("explorer")
        .arg(format!("/select,{}", path.display()))
        .spawn();
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn();
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let r = std::process::Command::new("xdg-open")
        .arg(path.parent().unwrap_or(path))
        .spawn();
    let _ = r;
}

// ------------------------------------------------------------------ drawing

#[derive(Clone, Copy)]
enum Tone {
    Plain,
    Good,
    Warn,
    Bad,
    Agent,
}

enum StartPic {
    Icon(Icon),
    Image(egui::TextureHandle),
}

fn caption(ui: &mut Ui, text: &str) {
    let t = crate::theme::of(ui);
    ui.label(
        RichText::new(text.to_uppercase())
            .size(11.0)
            .color(t.text_faint),
    );
}

/// A bordered button of the sidebar: icon, label and its shortcut at the right.
/// The `primary` one is filled with the accent colour: the screen's main action.
fn side_button(
    ui: &mut Ui,
    icon: Option<Icon>,
    label: &str,
    key: Option<&str>,
    primary: bool,
) -> egui::Response {
    let t = crate::theme::of(ui);
    let h = if primary { 40.0 } else { 34.0 };
    let (rect, r) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let p = ui.painter();
    let (fill, ink) = match (primary, r.hovered()) {
        (true, false) => (t.accent, egui::Color32::WHITE),
        (true, true) => (t.accent.gamma_multiply(0.88), egui::Color32::WHITE),
        (false, true) => (t.hover, t.text),
        (false, false) => (t.bg_panel, t.text),
    };
    p.rect_filled(rect, 6.0, fill);
    let border = if primary {
        fill
    } else if r.hovered() {
        t.border_strong
    } else {
        t.border
    };
    p.rect_stroke(
        rect,
        6.0,
        egui::Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    let c = egui::pos2(rect.left() + 18.0, rect.center().y);
    let mut tones = icons::Tones::of(ui.visuals(), true, false);
    if primary {
        tones.ink = ink;
        tones.tint = ink;
    }
    match icon {
        Some(icon) => icons::paint(p, c, icon, icons::IconSize::Small, tones, None),
        None => {
            // the back arrow
            let s = egui::Stroke::new(1.6, t.text);
            p.line_segment([c + egui::vec2(-6.0, 0.0), c + egui::vec2(6.0, 0.0)], s);
            p.line_segment([c + egui::vec2(-6.0, 0.0), c + egui::vec2(-1.5, -4.5)], s);
            p.line_segment([c + egui::vec2(-6.0, 0.0), c + egui::vec2(-1.5, 4.5)], s);
        }
    }
    p.text(
        egui::pos2(rect.left() + 36.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(if primary { 14.5 } else { 14.0 }),
        ink,
    );
    if let Some(k) = key.filter(|k| !k.is_empty()) {
        p.text(
            egui::pos2(rect.right() - 10.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            k,
            egui::FontId::proportional(11.0),
            if primary {
                ink.gamma_multiply(0.75)
            } else {
                t.text_faint
            },
        );
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A flat row at the foot of the sidebar.
fn nav_row(ui: &mut Ui, icon: Option<Icon>, label: &str) -> egui::Response {
    let t = crate::theme::of(ui);
    let (rect, r) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), egui::Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    if r.hovered() {
        ui.painter().rect_filled(rect, 6.0, t.hover);
    }
    if let Some(icon) = icon {
        icons::paint(
            ui.painter(),
            egui::pos2(rect.left() + 16.0, rect.center().y),
            icon,
            icons::IconSize::Small,
            icons::Tones::of(ui.visuals(), true, false),
            None,
        );
    }
    ui.painter().text(
        egui::pos2(rect.left() + 34.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.5),
        t.text,
    );
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// One step of the checklist: a ring, filled with a tick when done.
fn step_row(ui: &mut Ui, done: bool, label: &str) {
    let t = crate::theme::of(ui);
    let galley = ui.painter().layout(
        label.to_string(),
        egui::FontId::proportional(12.5),
        if done { t.text_weak } else { t.text },
        ui.available_width() - 26.0,
    );
    let h = galley.size().y.max(18.0);
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::hover());
    let c = egui::pos2(rect.left() + 8.0, rect.top() + 9.0);
    let p = ui.painter();
    if done {
        p.circle_filled(c, 7.0, t.ok);
        let s = egui::Stroke::new(1.6, t.bg_panel);
        p.line_segment([c + egui::vec2(-3.0, 0.0), c + egui::vec2(-0.5, 2.5)], s);
        p.line_segment([c + egui::vec2(-0.5, 2.5), c + egui::vec2(3.5, -2.5)], s);
    } else {
        p.circle_stroke(c, 6.5, egui::Stroke::new(1.3, t.border_strong));
    }
    p.galley(egui::pos2(rect.left() + 24.0, rect.top()), galley, t.text);
}

/// A section's title bar, with an optional hint at its right.
fn section_bar(ui: &mut Ui, title: &str, hint: Option<&str>) {
    let t = crate::theme::of(ui);
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 38.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 4.0, t.bg_faint);
    ui.painter().text(
        egui::pos2(rect.left() + 14.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        title.to_uppercase(),
        egui::FontId::proportional(12.5),
        t.text,
    );
    if let Some(h) = hint
        && rect.width() > 520.0
    {
        ui.painter().text(
            egui::pos2(rect.right() - 14.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            h,
            egui::FontId::proportional(12.0),
            t.text_faint,
        );
    }
    ui.add_space(12.0);
}

/// The soft gradient behind a thumbnail, as a 3D view's background.
fn paint_backdrop(ui: &Ui, rect: egui::Rect, faded: bool) {
    let [mut top, mut bottom] = if ui.visuals().dark_mode {
        crate::theme::scene::THUMB_DARK
    } else {
        crate::theme::scene::THUMB_LIGHT
    };
    if faded {
        top = top.gamma_multiply(0.6);
        bottom = bottom.gamma_multiply(0.6);
    }
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(egui::Shape::mesh(mesh));
}

fn pin_badge(ui: &Ui, pic: egui::Rect, label: &str) {
    let t = crate::theme::of(ui);
    let l = label.to_string();
    let font = egui::FontId::proportional(11.0);
    let g = ui.painter().layout_no_wrap(l, font, t.accent_text);
    let r = egui::Rect::from_min_size(
        egui::pos2(pic.right() - g.size().x - 14.0, pic.top() + 6.0),
        g.size() + egui::vec2(8.0, 4.0),
    );
    ui.painter().rect_filled(r, 4.0, t.bg_panel);
    ui.painter()
        .galley(r.min + egui::vec2(4.0, 2.0), g, t.accent_text);
}

/// Chips laid out left to right, wrapping inside `area`.
fn paint_chips(ui: &Ui, area: egui::Rect, chips: &[(String, Tone)]) {
    let t = crate::theme::of(ui);
    let font = egui::FontId::proportional(11.0);
    let mut at = area.min;
    for (text, tone) in chips {
        let color = match tone {
            Tone::Plain => t.text_weak,
            Tone::Good => t.ok,
            Tone::Warn => t.warn,
            Tone::Bad => t.error,
            Tone::Agent => t.agent,
        };
        let g = ui
            .painter()
            .layout_no_wrap(text.clone(), font.clone(), color);
        let size = g.size() + egui::vec2(10.0, 4.0);
        if at.x + size.x > area.right() && at.x > area.left() {
            at = egui::pos2(area.left(), at.y + size.y + 4.0);
        }
        if at.y + size.y > area.bottom() + 1.0 {
            break;
        }
        let r = egui::Rect::from_min_size(at, size);
        ui.painter().rect_filled(r, 3.0, t.bg_faint);
        ui.painter().galley(r.min + egui::vec2(5.0, 2.0), g, color);
        at.x = r.right() + 4.0;
    }
}

/// A compact way to start: an icon on the left, a name and one line on the right.
/// `primary`: drawn with the accent, as the first choice.
fn start_tile(ui: &mut Ui, icon: Icon, label: &str, desc: &str, primary: bool) -> egui::Response {
    let t = crate::theme::of(ui);
    let (rect, r) = ui.allocate_exact_size(egui::vec2(340.0, 64.0), egui::Sense::click());
    r.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{label}. {desc}"))
    });
    let hovered = r.hovered();
    let p = ui.painter();
    p.rect_filled(rect, 8.0, if hovered { t.accent_soft } else { t.bg_input });
    p.rect_stroke(
        rect,
        8.0,
        egui::Stroke::new(
            if hovered || primary { 1.5 } else { 1.0 },
            if hovered || primary {
                t.accent
            } else {
                t.border
            },
        ),
        egui::StrokeKind::Inside,
    );
    let badge = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 32.0, rect.center().y),
        egui::vec2(40.0, 40.0),
    );
    p.rect_filled(badge, 8.0, if primary { t.accent } else { t.bg_faint });
    let mut tones = icons::Tones::of(ui.visuals(), true, false);
    if primary {
        tones.ink = egui::Color32::WHITE;
        tones.tint = egui::Color32::WHITE;
    }
    icons::paint(
        p,
        badge.center(),
        icon,
        icons::IconSize::Medium,
        tones,
        None,
    );
    let x = badge.right() + 12.0;
    let clip = egui::Rect::from_min_max(
        egui::pos2(x, rect.top()),
        egui::pos2(rect.right() - 10.0, rect.bottom()),
    );
    let p = p.with_clip_rect(clip);
    p.text(
        egui::pos2(x, rect.top() + 14.0),
        egui::Align2::LEFT_TOP,
        label,
        egui::FontId::proportional(14.0),
        if hovered { t.accent } else { t.text },
    );
    let mut job = egui::text::LayoutJob::simple(
        desc.to_string(),
        egui::FontId::proportional(11.5),
        t.text_weak,
        clip.width(),
    );
    job.wrap.max_rows = 1;
    let g = p.layout_job(job);
    p.galley(egui::pos2(x, rect.top() + 34.0), g, t.text_weak);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A card to start from: a picture, its name, one line on what it is and a small tag.
/// `dashed`: a blank start (a dashed frame around an icon).
fn home_card(
    ui: &mut Ui,
    pic: StartPic,
    label: &str,
    desc: &str,
    tag: Option<&str>,
    dashed: bool,
) -> egui::Response {
    let t = crate::theme::of(ui);
    let size = egui::vec2(CARD.x, CARD.y + 62.0);
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    r.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{label}. {desc}"))
    });
    let pic_rect = egui::Rect::from_min_size(rect.min, CARD);
    let hovered = r.hovered();
    match pic {
        StartPic::Image(tex) => {
            paint_backdrop(ui, pic_rect, false);
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            ui.painter()
                .image(tex.id(), pic_rect.shrink(1.0), uv, egui::Color32::WHITE);
        }
        StartPic::Icon(icon) => {
            let fill = if hovered && dashed {
                t.accent_soft
            } else {
                t.bg_faint
            };
            ui.painter().rect_filled(pic_rect, 6.0, fill);
            icons::paint(
                ui.painter(),
                pic_rect.center(),
                icon,
                icons::IconSize::Large,
                icons::Tones::of(ui.visuals(), true, false),
                None,
            );
        }
    }
    let stroke = egui::Stroke::new(
        if hovered { 1.5 } else { 1.0 },
        if hovered {
            t.accent
        } else if dashed {
            t.border_strong
        } else {
            t.border
        },
    );
    if dashed && !hovered {
        let pts = [
            pic_rect.left_top(),
            pic_rect.right_top(),
            pic_rect.right_bottom(),
            pic_rect.left_bottom(),
            pic_rect.left_top(),
        ];
        ui.painter()
            .extend(egui::Shape::dashed_line(&pts, stroke, 5.0, 4.0));
    } else {
        ui.painter()
            .rect_stroke(pic_rect, 6.0, stroke, egui::StrokeKind::Inside);
    }
    // name, what it is (two lines at most), tag
    let text = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 2.0, pic_rect.bottom() + 6.0),
        egui::vec2(CARD.x - 4.0, 56.0),
    );
    let p = ui.painter().with_clip_rect(text);
    let name = p.layout_no_wrap(
        label.to_string(),
        egui::FontId::proportional(13.5),
        if hovered { t.accent } else { t.text },
    );
    let name_h = name.size().y;
    p.galley(text.min, name, t.text);
    let mut job = egui::text::LayoutJob::simple(
        desc.to_string(),
        egui::FontId::proportional(11.5),
        t.text_weak,
        text.width(),
    );
    job.wrap.max_rows = 2;
    let d = p.layout_job(job);
    let d_h = d.size().y;
    p.galley(text.min + egui::vec2(0.0, name_h + 2.0), d, t.text_weak);
    if let Some(tag) = tag {
        p.text(
            egui::pos2(text.left(), text.top() + name_h + d_h + 5.0),
            egui::Align2::LEFT_TOP,
            tag,
            egui::FontId::proportional(10.5),
            t.text_faint,
        );
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_example_builds() {
        for (i, (id, ..)) in EXAMPLES.iter().enumerate() {
            let s = example_session(i, "br-abnt", Locale::PtBr)
                .unwrap_or_else(|| panic!("example {id} does not build"));
            assert!(!s.model().elements.is_empty(), "{id} is empty");
        }
    }

    #[test]
    fn dates_from_day_counts() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_425), (2025, 12, 3));
        assert_eq!(civil(11_016), (2000, 2, 29));
    }

    #[test]
    fn ratios_follow_the_locale() {
        assert_eq!(format_ratio(Locale::PtBr, 0.856), "0,86");
        assert_eq!(format_ratio(Locale::EnUs, 1.124), "1.12");
    }

    #[test]
    fn prefs_round_trip_and_tolerate_old_json() {
        let mut h = HomeState::load(None);
        h.prefs.pins.push(PathBuf::from("a.stcad"));
        h.prefs.reopen_last = true;
        let back = HomeState::load(Some(h.to_json()));
        assert_eq!(back.prefs.pins, vec![PathBuf::from("a.stcad")]);
        assert!(back.prefs.reopen_last);
        assert!(!HomeState::load(Some("{}".into())).prefs.list);
    }
}
