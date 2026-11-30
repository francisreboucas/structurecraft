//! `structurecraft` — the StructureCraft desktop app.
//!
//! `structurecraft [project.stcad] [--lang pt-BR|en-US]`

// No console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use ui_shell::app::{Args, StructureApp};

fn main() -> eframe::Result<()> {
    let args = Args::parse(std::env::args().skip(1));
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([900.0, 600.0])
        .with_title("StructureCraft")
        .with_drag_and_drop(true)
        .with_icon(ui_shell::app::app_icon());
    #[cfg(target_os = "linux")]
    let viewport = viewport.with_app_id("structurecraft");
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        // the 3D view's solids are drawn with a depth buffer (gpu3d)
        depth_buffer: 32,
        ..Default::default()
    };
    eframe::run_native(
        "StructureCraft",
        options,
        Box::new(|cc| Ok(Box::new(StructureApp::new(cc, args)))),
    )
}
