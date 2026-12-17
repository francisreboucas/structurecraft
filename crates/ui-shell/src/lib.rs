//! `ui-shell`: the `structurecraft` desktop app (egui + eframe/wgpu) and toolkit-independent
//! view-models (testable without a GPU), such as the command registry and palette search
//! ([`commands`]) and the design tokens ([`theme`]).
//!
//! egui was chosen because it is immediate-mode, cross-platform and good for engineering panels,
//! and it is the same toolkit as ConstructCraft. Alternatives: Bevy (ECS is too heavy for CAD) or
//! Slint/Tauri (good for forms, weaker for viewports).
//!
//! Rule: the UI only produces `app_api::Command`s and consumes `Session` + `Event`s. No business
//! logic here — that is what keeps parity with the CLI and MCP.

pub mod annot2d;
pub mod app;
pub mod bracing;
pub mod commands;
pub mod gridgen;
pub mod gridstyle;
pub mod icons;
pub mod ribbon;
pub mod sheet_view;
pub mod stick;
pub mod theme;
pub mod title_bar;
pub mod truss;
pub mod view2d;
pub mod view3d;
pub mod viewport;
