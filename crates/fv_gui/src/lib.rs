mod app;
mod filter_factory;
mod navigation;
mod selection;
mod slideshow;
mod zoom;

pub use app::{Command, ViewerApp};
use eframe::egui;
pub use filter_factory::{
    PLUGIN_DLL_NAMES, filter_factory_enabled, filter_factory_status, filter_factory_status_message,
    get_install_locations_display, is_filter_factory_available, is_msvcrt10_available,
    is_plugin_dll_32_available, is_plugin_dll_64_available, open_url, search_paths,
    show_filter_factory_warning,
};
use std::path::PathBuf;

#[derive(Debug, Clone, Default)]
pub struct GuiOptions {
    pub thumbnails: bool,
    pub slideshow: bool,
    pub slideshow_close: bool,
    pub fullscreen: bool,
    pub fullscreen_exit: bool,
    pub title: Option<String>,
    pub position: Option<(i32, i32)>,
    pub file_pattern: Option<String>,
    pub slide_times: Vec<Option<u64>>,
}

/// Starts the viewer and optionally opens a file or an explicitly supplied file list.
pub fn run(initial_files: Vec<PathBuf>) -> eframe::Result<()> {
    run_with_options(initial_files, GuiOptions::default())
}

pub fn run_with_options(initial_files: Vec<PathBuf>, options: GuiOptions) -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1100.0, 760.0])
        .with_min_inner_size([480.0, 320.0])
        .with_fullscreen(options.fullscreen);
    if let Some(title) = options.title.as_deref() {
        viewport = viewport.with_title(title);
    }
    if let Some((x, y)) = options.position {
        viewport = viewport.with_position([x as f32, y as f32]);
    }
    let native = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let app_name = options
        .title
        .clone()
        .unwrap_or_else(|| "FreeView".to_owned());
    eframe::run_native(
        &app_name,
        native,
        Box::new(move |cc| {
            Ok(Box::new(ViewerApp::new_with_options(
                cc,
                initial_files,
                options,
            )))
        }),
    )
}
