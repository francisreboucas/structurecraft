//! `structurecraft` — the StructureCraft desktop app.
//!
//! `structurecraft [project.stcad] [--lang pt-BR|en-US]`

// No console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use ui_shell::app::{Args, StructureApp};

fn main() -> eframe::Result<()> {
    let args = Args::parse(std::env::args().skip(1));
    // the plugins hand their catalogs over before anything looks a section up
    app_api::plugins::registry();
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([900.0, 600.0])
        .with_title("StructureCraft")
        .with_drag_and_drop(true)
        .with_icon(ui_shell::app::app_icon());
    // The app draws its own title bar (`title_bar.rs`): the window has no system one; on
    // macOS the system buttons stay, over the app's row.
    #[cfg(not(target_os = "macos"))]
    let viewport = viewport.with_decorations(false);
    #[cfg(target_os = "macos")]
    let viewport = viewport
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false);
    #[cfg(target_os = "linux")]
    let viewport = viewport.with_app_id("structurecraft");
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "StructureCraft",
        options,
        Box::new(|cc| Ok(Box::new(StructureApp::new(cc, args)))),
    )
}
