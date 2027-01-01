//! The desktop program: a viewport, a timeline and playback.
//! `taffy [project folder, or plugin to import]`

// Without this, Windows also opens a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod brand;
mod brushes;
mod colors;
mod controls;
mod dock;
mod fields;
mod functions;
mod graph;
mod imports;
mod info;
mod layout;
mod library;
mod menu;
mod onion;
mod panels;
mod pen;
mod picker;
mod player;
mod plugins;
mod prefs;
mod presets;
mod render;
mod scenes;
mod search;
mod sounds;
mod speech;
mod start;
mod tags;
mod theme;
mod thumbs;
mod timeline;
mod tutorial;
mod viewport;
mod window;
mod workspace;

use eframe::egui;
use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup};
use std::path::PathBuf;
use std::sync::Arc;

fn main() -> eframe::Result {
    let dir = std::env::args_os().nth(1).map(PathBuf::from);
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1280.0, 860.0]).with_min_inner_size([480.0, 360.0]).with_app_id("taffy").with_icon(brand::icon()).with_decorations(!window::OWN_FRAME),
        ..Default::default()
    };
    let mut gpu = WgpuConfiguration::default();
    if let WgpuSetup::CreateNew(setup) = &mut gpu.wgpu_setup {
        setup.device_descriptor = Arc::new(studio_render::Renderer::device);
    }
    options.wgpu_options = gpu;
    let side = pen::Shared::default();
    pen::listen(&mut options, side.clone());
    eframe::run_native(brand::NAME, options, Box::new(|cc| Ok(Box::new(app::App::new(cc, dir, side)))))
}
