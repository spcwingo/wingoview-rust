use crate::GuiOptions;
use crate::filter_factory::{
    filter_factory_status, filter_factory_status_message, get_install_locations_display,
    is_filter_factory_available, open_url,
};
use crate::navigation::Navigation;
use crate::selection::{PixelSelection, ScreenSelection};
use crate::slideshow::Slideshow;
use crate::zoom::Zoom;
use eframe::egui::{self, ColorImage, Context, TextureHandle, TextureOptions};
use fv_core::{Image, LoadOptions, ResizeFilter};
use fv_paint::TextStyle;
use fv_scan::ScanEnumerationState;
use rfd::FileDialog;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};
const IMAGE_EXTENSIONS: &[&str] = &[
    "avif", "bmp", "cin", "dcm", "dicom", "djv", "djvu", "dds", "dpx", "exr", "fits", "flif",
    "gem", "gif", "hdp", "hdr", "ico", "jpeg", "jpg", "jls", "jxr", "wdp", "jxl", "jp2", "j2k",
    "j2c", "jpc", "jpm", "mng", "pbm", "pcd", "pcds", "pdf", "pgm", "png", "pnm", "ppm", "pcx",
    "ps", "eps", "psd", "qoi", "ras", "sgi", "sun", "svg", "tga", "tif", "tiff", "wbmp", "webp",
    "wpg", "wsq", "xbm", "xcf", "xpm", "3gp", "avi", "flv", "m2ts", "m4v", "mkv", "mov", "mp4",
    "mpeg", "mpg", "ts", "webm", "wmv", "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf",
    "sr2", "orf", "rw2", "raf", "pef", "mrw", "erf", "kdc", "dcs", "mef", "srw", "ari", "iiq",
    "3fr", "mos", "dxf",
];
const THUMBNAIL_SIZE: f32 = 58.0;
const THUMBNAIL_ROW_HEIGHT: f32 = 70.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaintTool {
    Brush,
    Line,
    Eraser,
    Rectangle,
    Ellipse,
    FloodFill,
    ColorPicker,
    Text,
}

impl PaintTool {
    fn label(self) -> &'static str {
        match self {
            Self::Brush => "Brush",
            Self::Line => "Line",
            Self::Eraser => "Eraser",
            Self::Rectangle => "Rectangle",
            Self::Ellipse => "Ellipse",
            Self::FloodFill => "Flood Fill",
            Self::ColorPicker => "Color Picker",
            Self::Text => "Text",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FtpOperation {
    Upload,
    Download,
}

impl FtpOperation {
    fn label(self) -> &'static str {
        match self {
            Self::Upload => "Upload",
            Self::Download => "Download",
        }
    }
}

#[derive(Clone, Copy)]
pub enum Command {
    Open,
    SaveAs,
    Print,
    Scan,
    Burn,
    Exit,
    Undo,
    Redo,
    Crop,
    ClearSelection,
    RotateClockwise,
    RotateCounterClockwise,
    FlipHorizontal,
    FlipVertical,
    Invert,
    Grayscale,
    Adjustments,
    AutoContrast,
    Effect(fv_effects::Effect),
    EightBfFilter,
    SwapColors(fv_effects::SwapColors),
    PreviousPage,
    NextPage,
    Previous,
    Next,
    ZoomIn,
    ZoomOut,
    OriginalSize,
    FitToWindow,
    ToggleFullscreen,
    ToggleThumbnails,
    ToggleSlideshow,
    ToggleAnimation,
    About,
    Ocr,
    TogglePaint,
    ApplyFilmLut,
    ApplyIcc,
    PlayVideo,
    ExportVideo,
    FtpUpload,
    FtpDownload,
    EmailImage,
    IptcMetadata,
    OptimizePng,
}

struct ThumbnailCache {
    thumbnails: HashMap<PathBuf, TextureHandle>,
    failed: HashSet<PathBuf>,
}

impl ThumbnailCache {
    fn new() -> Self {
        Self {
            thumbnails: HashMap::new(),
            failed: HashSet::new(),
        }
    }

    fn get(&mut self, ctx: &Context, path: &Path) -> Option<TextureHandle> {
        if self.failed.contains(path) {
            return None;
        }
        if let Some(handle) = self.thumbnails.get(path) {
            return Some(handle.clone());
        }
        match fv_host::load(path) {
            Ok(image) => {
                let max_dim = THUMBNAIL_SIZE.max(THUMBNAIL_ROW_HEIGHT) as u32;
                let scale = (max_dim as f32 / image.width().max(image.height()) as f32).min(1.0);
                let thumb_size = [
                    (image.width() as f32 * scale) as u32,
                    (image.height() as f32 * scale) as u32,
                ];
                let thumb = match image.resize(
                    thumb_size[0],
                    thumb_size[1],
                    true,
                    ResizeFilter::Lanczos3,
                ) {
                    Ok(thumb) => thumb,
                    Err(_) => {
                        self.failed.insert(path.to_path_buf());
                        return None;
                    }
                };
                let color = ColorImage::from_rgba_unmultiplied(
                    [thumb.width() as usize, thumb.height() as usize],
                    thumb.as_rgba(),
                );
                let handle = ctx.load_texture(
                    path.to_string_lossy().to_string(),
                    color,
                    TextureOptions::LINEAR,
                );
                self.thumbnails.insert(path.to_path_buf(), handle.clone());
                Some(handle)
            }
            Err(_) => {
                self.failed.insert(path.to_path_buf());
                None
            }
        }
    }

    fn invalidate(&mut self, path: &Path) {
        self.thumbnails.remove(path);
        self.failed.remove(path);
    }
}

pub struct ViewerApp {
    navigation: Navigation,
    image: Option<Image>,
    texture: Option<TextureHandle>,
    thumbnails: ThumbnailCache,
    loaded_path: Option<PathBuf>,
    loaded_page: usize,
    loaded_file_bytes: Option<u64>,
    modified: bool,
    zoom: Zoom,
    display_scale: f32,
    selection: Option<PixelSelection>,
    selection_drag: Option<ScreenSelection>,
    last_image_rect: Option<egui::Rect>,
    thumbnails_visible: bool,
    slideshow: Slideshow,
    animation_capable: bool,
    animation_playing: bool,
    animation_interval: Duration,
    animation_deadline: Option<Instant>,
    slideshow_close: bool,
    slide_times: Vec<Option<u64>>,
    fullscreen: bool,
    fullscreen_exit: bool,
    show_about: bool,
    show_adjustments: bool,
    adjust_brightness: i16,
    adjust_contrast: i16,
    adjust_gamma: f64,
    film_intensity: u8,
    paint_mode: bool,
    paint_tool: PaintTool,
    paint_color: [u8; 4],
    paint_size: u32,
    paint_tolerance: u8,
    paint_start: Option<(i32, i32)>,
    paint_last: Option<(i32, i32)>,
    paint_text: String,
    paint_text_position: Option<(i32, i32)>,
    paint_text_style: TextStyle,
    ftp_dialog: Option<FtpOperation>,
    ftp_url: String,
    ftp_username: String,
    ftp_password: String,
    ftp_tls: bool,
    show_email: bool,
    email_server: String,
    email_from: String,
    email_to: String,
    email_subject: String,
    email_username: String,
    email_password: String,
    email_tls: bool,
    show_iptc: bool,
    iptc_caption: String,
    iptc_author: String,
    iptc_copyright: String,
    iptc_keywords: String,
    show_print: bool,
    print_destination: String,
    print_printers: Option<Vec<String>>,
    print_enumeration_state: ScanEnumerationState,
    print_enumeration_rx: Option<mpsc::Receiver<ScanEnumerationState>>,
    show_scan: bool,
    scan_destination: String,
    scan_devices: Option<Vec<fv_scan::ScanDevice>>,
    scan_enumeration_state: ScanEnumerationState,
    scan_enumeration_rx: Option<mpsc::Receiver<ScanEnumerationState>>,
    show_burn: bool,
    burn_destination: String,
    burn_to_iso: bool,
    burn_sources: Vec<PathBuf>,
    error: Option<String>,
    status: String,
    history: Vec<Image>,
    history_index: usize,
    adjustment_original: Option<Image>,
    show_ocr_result: bool,
    ocr_result_text: String,
    ocr_language: String,
    ocr_languages: Option<Vec<String>>,
    show_8bf_warning: bool,
}

impl ViewerApp {
    pub fn new_with_options(
        cc: &eframe::CreationContext<'_>,
        initial_files: Vec<PathBuf>,
        options: GuiOptions,
    ) -> Self {
        let mut app = Self {
            navigation: Navigation::new(initial_files.clone(), None),
            thumbnails_visible: options.thumbnails,
            fullscreen: options.fullscreen,
            fullscreen_exit: options.fullscreen_exit,
            slideshow_close: options.slideshow_close,
            slide_times: options.slide_times,
            ..Default::default()
        };
        if options.slideshow {
            app.slideshow.toggle(Instant::now());
        }
        app.load_files(&cc.egui_ctx, &initial_files);
        app
    }

    fn load_files(&mut self, ctx: &Context, files: &[PathBuf]) {
        self.navigation.set_files(files.to_vec());
        if let Some(path) = files.first() {
            self.load_file(ctx, path);
        }
    }

    fn load_file(&mut self, ctx: &Context, path: &Path) {
        self.loaded_path = Some(path.to_path_buf());
        self.loaded_page = 0;
        self.status = format!("Loading {}", path.display());
        ctx.request_repaint();
        match fv_host::load(path) {
            Ok(image) => {
                self.loaded_file_bytes = std::fs::metadata(path).ok().map(|m| m.len());
                self.set_image(ctx, image);
                ctx.request_repaint();
                self.modified = false;
                // Initialize history with the loaded image
                self.history.clear();
                self.history.push(self.image.as_ref().unwrap().clone());
                self.history_index = 0;
                // Add to navigation if not already present
                if !self.navigation.entries().iter().any(|e| e == path) {
                    let mut entries = self.navigation.entries().to_vec();
                    entries.push(path.to_path_buf());
                    self.navigation.set_files(entries);
                }
                let interval = self
                    .navigation
                    .current_index()
                    .and_then(|index| self.slide_times.get(index))
                    .and_then(|seconds| *seconds)
                    .unwrap_or(3);
                self.slideshow.set_interval(Duration::from_secs(interval));
                self.slideshow.reset(Instant::now());
                self.status = format!(
                    "Loaded {} ({}x{}) tex:{}",
                    path.display(),
                    self.image.as_ref().unwrap().width(),
                    self.image.as_ref().unwrap().height(),
                    self.texture.is_some()
                );
            }
            Err(error) => {
                self.error = Some(format!("Could not load '{}': {error}", path.display()));
                self.status = format!("Unable to load {}", path.display());
            }
        }
        self.thumbnails.invalidate(path);
    }

    fn set_image(&mut self, ctx: &Context, image: Image) {
        let color = ColorImage::from_rgba_unmultiplied(
            [image.width() as usize, image.height() as usize],
            image.as_rgba(),
        );
        if let Some(texture) = self.texture.as_mut() {
            texture.set(color, TextureOptions::LINEAR);
        } else {
            self.texture = Some(ctx.load_texture("current-image", color, TextureOptions::LINEAR));
        }
        self.image = Some(image);
        self.selection = None;
        self.selection_drag = None;
        self.paint_start = None;
        self.paint_last = None;
        self.paint_text_position = None;
    }

    fn transform(
        &mut self,
        ctx: &Context,
        description: &str,
        operation: impl FnOnce(&Image) -> Image,
    ) {
        self.try_transform(ctx, description, |image| Ok(operation(image)));
    }

    fn try_transform(
        &mut self,
        ctx: &Context,
        description: &str,
        operation: impl FnOnce(&Image) -> fv_core::Result<Image>,
    ) {
        if let Some(image) = &self.image {
            match operation(image) {
                Ok(new_image) => {
                    self.set_image(ctx, new_image);
                    self.modified = true;
                    self.status = description.to_owned();
                    self.push_history(ctx);
                }
                Err(error) => {
                    self.error = Some(format!("{description}: {error}"));
                    self.status = "Operation failed".to_owned();
                }
            }
        }
    }

    fn save_file(&mut self, path: &Path) {
        let Some(image) = &self.image else { return };
        match fv_host::save(path, image) {
            Ok(()) => {
                self.status = format!("Saved to '{}'", path.display());
                self.error = None;
            }
            Err(error) => {
                self.error = Some(format!("Could not save '{}': {error}", path.display()));
                self.status = format!("Unable to save {}", path.display());
            }
        }
    }

    fn push_history(&mut self, _ctx: &Context) {
        if let Some(image) = &self.image {
            if self.history_index + 1 < self.history.len() {
                self.history.truncate(self.history_index + 1);
            }
            self.history.push(image.clone());
            if self.history.len() > 50 {
                self.history.remove(0);
                if self.history_index >= self.history.len() {
                    self.history_index = self.history.len() - 1;
                }
            } else {
                self.history_index = self.history.len() - 1;
            }
        }
    }

    fn undo(&mut self, ctx: &Context) {
        if self.history_index > 0 {
            self.history_index -= 1;
            if let Some(image) = self.history.get(self.history_index) {
                self.set_image(ctx, image.clone());
                self.modified = true;
                self.status = "Undo".to_owned();
            }
        } else {
            self.status = "Nothing to undo".to_owned();
        }
    }

    fn redo(&mut self, ctx: &Context) {
        if self.history_index + 1 < self.history.len() {
            self.history_index += 1;
            if let Some(image) = self.history.get(self.history_index) {
                self.set_image(ctx, image.clone());
                self.modified = true;
                self.status = "Redo".to_owned();
            }
        } else {
            self.status = "Nothing to redo".to_owned();
        }
    }

    fn crop_selection(&mut self, ctx: &Context) {
        if let Some(selection) = &self.selection
            && let Some(image) = &self.image
            && let Ok(cropped) = image.crop(
                selection.left as i32,
                selection.top as i32,
                selection.width(),
                selection.height(),
            )
        {
            self.set_image(ctx, cropped);
            self.selection = None;
            self.modified = true;
            self.status = "Cropped".to_owned();
            self.push_history(ctx);
        }
    }

    fn previous_page(&mut self, ctx: &Context) {
        if self.loaded_page > 0 {
            self.loaded_page -= 1;
            if let Some(path) = self.loaded_path.clone()
                && let Ok(image) = fv_host::load_with_options(
                    &path,
                    &LoadOptions {
                        page: self.loaded_page,
                        ..Default::default()
                    },
                )
            {
                self.set_image(ctx, image);
                self.loaded_file_bytes = std::fs::metadata(&path).ok().map(|m| m.len());
            }
        }
    }
    fn next_page(&mut self, ctx: &Context) {
        if let Some(path) = self.loaded_path.clone()
            && let Ok(image) = fv_host::load_with_options(
                &path,
                &LoadOptions {
                    page: self.loaded_page + 1,
                    ..Default::default()
                },
            )
        {
            self.loaded_page += 1;
            self.set_image(ctx, image);
        }
    }

    fn navigate_previous(&mut self, ctx: &Context) {
        let path = self.navigation.previous().map(|p| p.to_path_buf());
        if let Some(path) = path {
            self.load_file(ctx, &path);
        }
    }

    fn navigate_next(&mut self, ctx: &Context) {
        let path = self.navigation.next().map(|p| p.to_path_buf());
        if let Some(path) = path {
            self.load_file(ctx, &path);
        }
    }

    fn apply_film_lut(&mut self, ctx: &Context) {
        let Some(image) = &self.image else { return };
        let Some(path) = FileDialog::new()
            .add_filter("Cube LUT", &["cube"])
            .add_filter("All files", &["*"])
            .pick_file()
        else {
            return;
        };
        let lut = match fv_filmsim::load_cube(&path) {
            Ok(lut) => lut,
            Err(error) => {
                self.error = Some(format!(
                    "Could not load film LUT '{}': {error}",
                    path.display()
                ));
                return;
            }
        };
        match lut.apply(image, self.film_intensity as f32 / 255.0) {
            Ok(new_image) => {
                self.set_image(ctx, new_image);
                self.modified = true;
                self.status = "Film LUT applied".to_owned();
                self.push_history(ctx);
            }
            Err(error) => {
                self.error = Some(format!("Could not apply film LUT: {error}"));
            }
        }
    }

    fn apply_icc_profile(&mut self, ctx: &Context) {
        let Some(image) = &self.image else { return };
        let Some(path) = FileDialog::new()
            .add_filter("ICC profiles", &["icc", "icm"])
            .add_filter("All files", &["*"])
            .pick_file()
        else {
            return;
        };
        match fv_lcms::transform_image(image, &path) {
            Ok(new_image) => {
                self.set_image(ctx, new_image);
                self.modified = true;
                self.status = "ICC profile applied".to_owned();
                self.push_history(ctx);
            }
            Err(error) => {
                self.error = Some(format!(
                    "Could not apply ICC profile '{}': {error}",
                    path.display()
                ));
            }
        }
    }

    fn optimize_png(&mut self, _ctx: &Context) {
        if let Some(path) = &self.loaded_path {
            match fv_optipng::optimize(path) {
                Ok(()) => self.status = "PNG optimized".to_owned(),
                Err(e) => {
                    self.error = Some(e.to_string());
                    self.status = "PNG optimization failed".to_owned();
                }
            }
        }
    }

    fn play_video(&mut self, _ctx: &Context) {
        if let Some(path) = &self.loaded_path {
            match fv_video::play(path) {
                Ok(_) => self.status = "Video playback started".to_owned(),
                Err(e) => {
                    self.error = Some(format!("Could not play video: {e}"));
                    self.status = "Video playback failed".to_owned();
                }
            }
        }
    }

    fn export_video(&mut self, _ctx: &Context) {
        if let Some(path) = &self.loaded_path
            && let Some(output) = FileDialog::new()
                .add_filter("MP4", &["mp4"])
                .add_filter("All files", &["*"])
                .save_file()
        {
            let options = fv_video::ExportOptions::default();
            match fv_video::export(path, &output, &options) {
                Ok(()) => self.status = "Video exported".to_owned(),
                Err(e) => {
                    self.error = Some(format!("Could not export video: {e}"));
                    self.status = "Video export failed".to_owned();
                }
            }
        }
    }

    fn apply_8bf(&mut self, ctx: &Context) {
        if !is_filter_factory_available() {
            self.error = Some(filter_factory_status_message());
            return;
        }
        let Some(image) = &self.image else {
            self.error = Some("No image loaded".to_owned());
            return;
        };
        if self.loaded_path.is_none() {
            self.error = Some("No source file path".to_owned());
            return;
        }

        // Save current image as BMP to temp file
        let temp_dir = std::env::temp_dir();
        let input_bmp = temp_dir.join("freeview-8bf-input.bmp");
        let output_bmp = temp_dir.join("freeview-8bf-output.bmp");

        let bmp_image = match fv_8bf::BmpImage::from_rgba(
            image.width(),
            image.height(),
            image.as_rgba().to_vec(),
        ) {
            Ok(bmp) => bmp,
            Err(e) => {
                self.error = Some(format!("Failed to create BMP: {e}"));
                return;
            }
        };

        if let Err(e) = fv_8bf::write_bmp(&input_bmp, &bmp_image) {
            self.error = Some(format!("Failed to write temp BMP: {e}"));
            return;
        }

        // Find host and filter
        let status = filter_factory_status();
        let host_path = match status {
            crate::filter_factory::FilterFactoryStatus::Available => {
                // Find pspiHost.dll
                let paths = crate::filter_factory::search_paths();
                paths
                    .iter()
                    .filter_map(|p| {
                        let host = p.join("pspiHost.dll");
                        if host.exists() { Some(host) } else { None }
                    })
                    .next()
            }
            _ => None,
        };
        let host_path = match host_path {
            Some(p) => p,
            None => {
                self.error = Some("pspiHost.dll not found".to_owned());
                return;
            }
        };

        let filter_path = match status {
            crate::filter_factory::FilterFactoryStatus::Available => {
                let paths = crate::filter_factory::search_paths();
                paths
                    .iter()
                    .filter_map(|p| {
                        for name in crate::filter_factory::PLUGIN_DLL_NAMES {
                            let filter = p.join(name);
                            if filter.exists() {
                                return Some(filter);
                            }
                        }
                        None
                    })
                    .next()
            }
            _ => None,
        };
        let filter_path = match filter_path {
            Some(p) => p,
            None => {
                self.error = Some("Filter DLL (PLUGIN.dll) not found".to_owned());
                return;
            }
        };

        // Run the 8BF filter
        match fv_8bf::apply_filter(&host_path, &filter_path, &input_bmp, &output_bmp) {
            Ok(()) => {
                // Load the output BMP
                match fv_8bf::read_bmp(&output_bmp) {
                    Ok(bmp) => {
                        let rgba = bmp.pixels().to_vec();
                        let new_image = Image::new(bmp.width(), bmp.height(), rgba).unwrap();
                        self.set_image(ctx, new_image);
                        self.modified = true;
                        self.status = "8BF filter applied".to_owned();
                        self.push_history(ctx);
                    }
                    Err(e) => {
                        self.error = Some(format!("Failed to read output BMP: {e}"));
                    }
                }
            }
            Err(e) => {
                self.error = Some(format!("8BF filter failed: {e}"));
            }
        }

        // Cleanup temp files
        let _ = std::fs::remove_file(input_bmp);
        let _ = std::fs::remove_file(output_bmp);
    }

    fn show_central(&mut self, ctx: &Context) {
        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some(texture) = &self.texture {
                let rect = ui.max_rect();
                let image_size = texture.size_vec2();

                // Use zoom layout for proper Fit mode support
                let (scaled, _) = self.zoom.layout(image_size, rect.size());

                let image_rect =
                    egui::Rect::from_min_size(rect.min + (rect.size() - scaled) * 0.5, scaled);
                self.last_image_rect = Some(image_rect);

                // Draw the image
                ui.put(
                    image_rect,
                    egui::Image::new(texture).fit_to_exact_size(scaled),
                );

                // Draw selection rectangle if exists
                if let Some(sel) = &self.selection {
                    let sel_rect =
                        sel.to_screen(image_rect, image_size.x as u32, image_size.y as u32);
                    ui.painter().rect_stroke(
                        sel_rect,
                        egui::CornerRadius::ZERO,
                        egui::Stroke::new(2.0, egui::Color32::WHITE),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().rect_stroke(
                        sel_rect,
                        egui::CornerRadius::ZERO,
                        egui::Stroke::new(1.0, egui::Color32::BLACK),
                        egui::StrokeKind::Inside,
                    );
                }
                // Draw selection drag preview
                if let Some(drag) = &self.selection_drag
                    && let Some(sel) = PixelSelection::from_screen(
                        drag.start,
                        drag.current,
                        image_rect,
                        image_size.x as u32,
                        image_size.y as u32,
                    )
                {
                    let drag_rect =
                        sel.to_screen(image_rect, image_size.x as u32, image_size.y as u32);
                    ui.painter().rect_stroke(
                        drag_rect,
                        egui::CornerRadius::ZERO,
                        egui::Stroke::new(2.0, egui::Color32::YELLOW),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().rect_stroke(
                        drag_rect,
                        egui::CornerRadius::ZERO,
                        egui::Stroke::new(1.0, egui::Color32::BLACK),
                        egui::StrokeKind::Inside,
                    );
                }
                let response = ui.allocate_rect(image_rect, egui::Sense::click_and_drag());

                if self.paint_mode {
                    self.handle_paint_input(ctx, &response);
                } else {
                    if response.drag_started_by(egui::PointerButton::Primary) {
                        self.start_selection(response.interact_pointer_pos());
                    }
                    if self.selection_drag.is_some() {
                        self.handle_selection_input(&response);
                    }
                }
            } else {
                ui.centered_and_justified(|ui| {
                    ui.label("No image loaded. Use File > Open to load an image.");
                });
            }
        });
    }

    fn show_paint_toolbar(&mut self, ctx: &Context) {
        if !self.paint_mode {
            return;
        }
        egui::TopBottomPanel::bottom("paint_toolbar")
            .resizable(false)
            .min_height(80.0)
            .show(ctx, |ui| {
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label("Tool:");
                        egui::ComboBox::from_id_salt("paint_tool")
                            .selected_text(self.paint_tool.label())
                            .show_ui(ui, |ui| {
                                for tool in [
                                    PaintTool::Brush,
                                    PaintTool::Line,
                                    PaintTool::Eraser,
                                    PaintTool::Rectangle,
                                    PaintTool::Ellipse,
                                    PaintTool::FloodFill,
                                    PaintTool::ColorPicker,
                                    PaintTool::Text,
                                ] {
                                    ui.selectable_value(&mut self.paint_tool, tool, tool.label());
                                }
                            });
                        ui.separator();
                        ui.label("Size:");
                        ui.add(egui::Slider::new(&mut self.paint_size, 1..=100));
                        ui.separator();
                        ui.label("Color:");
                        let mut color32 = egui::Color32::from_rgba_unmultiplied(
                            self.paint_color[0],
                            self.paint_color[1],
                            self.paint_color[2],
                            self.paint_color[3],
                        );
                        if ui.color_edit_button_srgba(&mut color32).changed() {
                            self.paint_color = [color32.r(), color32.g(), color32.b(), color32.a()];
                        }
                        ui.separator();
                        if ui.button("Clear Selection").clicked() {
                            self.selection = None;
                        }
                        if ui.button("Cancel").clicked() {
                            self.paint_mode = false;
                            self.paint_start = None;
                            self.paint_last = None;
                            self.paint_text_position = None;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Tolerance:");
                        ui.add(egui::Slider::new(&mut self.paint_tolerance, 1..=255));
                    });
                });
            });
    }

    fn show_text_dialog(&mut self, ctx: &Context) {
        if self.paint_text_position.is_none() {
            return;
        }
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Text Tool")
            .collapsible(false)
            .resizable(true)
            .show(ctx, |ui| {
                ui.label("Text");
                ui.add(
                    egui::TextEdit::multiline(&mut self.paint_text)
                        .desired_width(320.0)
                        .desired_rows(4),
                );
                ui.horizontal(|ui| {
                    ui.label("Font:");
                    egui::ComboBox::from_id_salt("text_font_family")
                        .selected_text(self.paint_text_style.family.label())
                        .show_ui(ui, |ui| {
                            for family in [
                                fv_paint::TextFontFamily::Proportional,
                                fv_paint::TextFontFamily::Monospace,
                            ] {
                                ui.selectable_value(
                                    &mut self.paint_text_style.family,
                                    family,
                                    family.label(),
                                );
                            }
                        });
                    ui.add(
                        egui::Slider::new(&mut self.paint_text_style.size, 1.0..=512.0)
                            .text("Size"),
                    );
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.paint_text_style.bold, "Bold");
                    ui.checkbox(&mut self.paint_text_style.italic, "Italic");
                    ui.checkbox(&mut self.paint_text_style.underline, "Underline");
                });
                ui.horizontal(|ui| {
                    ui.label("Color:");
                    let color = self.paint_text_style.color;
                    let mut color32 = egui::Color32::from_rgba_unmultiplied(
                        color[0], color[1], color[2], color[3],
                    );
                    if ui.color_edit_button_srgba(&mut color32).changed() {
                        self.paint_text_style.color =
                            [color32.r(), color32.g(), color32.b(), color32.a()];
                        self.paint_color = self.paint_text_style.color;
                    }
                });
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!self.paint_text.is_empty(), egui::Button::new("Apply"))
                        .clicked()
                    {
                        apply = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel {
            self.paint_text_position = None;
            self.paint_text.clear();
        } else if apply {
            self.apply_text(ctx);
        }
    }

    fn apply_text(&mut self, ctx: &Context) {
        let Some(origin) = self.paint_text_position else {
            return;
        };
        let Some(image) = &mut self.image else { return };
        match fv_paint::draw_text(image, origin, &self.paint_text, self.paint_text_style) {
            Ok(()) => {
                if let Some(texture) = &mut self.texture {
                    let color = ColorImage::from_rgba_unmultiplied(
                        [image.width() as usize, image.height() as usize],
                        image.as_rgba(),
                    );
                    texture.set(color, TextureOptions::LINEAR);
                }
                self.paint_text_position = None;
                self.paint_text.clear();
                self.modified = true;
                self.error = None;
                self.status = "Text applied".to_owned();
                self.push_history(ctx);
            }
            Err(error) => {
                self.error = Some(format!("Could not draw text: {error}"));
            }
        }
    }

    fn handle_paint_input(&mut self, ctx: &Context, response: &egui::Response) {
        if !self.paint_mode {
            return;
        }
        if self.paint_tool == PaintTool::Text {
            self.paint_start = None;
            self.paint_last = None;
            if response.clicked()
                && let Some(pos) = response.interact_pointer_pos()
            {
                self.paint_text_position = Some(self.screen_to_image_coords(pos));
                self.paint_text_style.color = self.paint_color;
                self.selection = None;
            }
            return;
        }
        if let Some(pos) = response.interact_pointer_pos() {
            let image_pos = self.screen_to_image_coords(pos);
            if let Some(start) = self.paint_start {
                self.paint_last = Some(image_pos);
                self.apply_paint_stroke(ctx, start, image_pos);
                self.paint_start = Some(image_pos);
            } else {
                self.paint_start = Some(image_pos);
            }
        }
        // Push to history when mouse is released (stroke completed)
        if response.drag_stopped() {
            self.paint_start = None;
            self.paint_last = None;
            self.push_history(ctx);
        }
    }

    fn handle_selection_input(&mut self, response: &egui::Response) {
        if let Some(pos) = response.interact_pointer_pos()
            && let Some(drag) = &mut self.selection_drag
        {
            drag.current = pos;
        }
        if let (Some(drag), Some(image), Some(display)) = (
            self.selection_drag,
            self.image.as_ref(),
            self.last_image_rect,
        ) {
            self.selection = PixelSelection::from_screen(
                drag.start,
                drag.current,
                display,
                image.width(),
                image.height(),
            );
        }
        if response.drag_stopped() {
            self.selection_drag = None;
        }
    }

    fn start_selection(&mut self, pos: Option<egui::Pos2>) {
        if let Some(pos) = pos {
            self.selection = None;
            self.selection_drag = Some(ScreenSelection {
                start: pos,
                current: pos,
            });
        }
    }

    fn screen_to_image_coords(&self, screen_pos: egui::Pos2) -> (i32, i32) {
        if let Some(image_rect) = self.last_image_rect
            && image_rect.contains(screen_pos)
        {
            let rel = screen_pos - image_rect.min;
            if let Some(texture) = &self.texture {
                let image_size = texture.size_vec2();
                return (
                    (rel.x / image_rect.width() * image_size.x) as i32,
                    (rel.y / image_rect.height() * image_size.y) as i32,
                );
            }
        }
        (0, 0)
    }

    fn apply_paint_stroke(&mut self, _ctx: &Context, start: (i32, i32), end: (i32, i32)) {
        if let Some(image) = &mut self.image {
            let brush = fv_paint::Brush {
                color: self.paint_color,
                size: self.paint_size,
            };

            match self.paint_tool {
                PaintTool::Brush | PaintTool::Line => {
                    let _ = fv_paint::draw_line(image, start, end, brush);
                }
                PaintTool::Eraser => {
                    let _ = fv_paint::erase_line(image, start, end, self.paint_size);
                }
                PaintTool::Rectangle => {
                    let width = (end.0 - start.0).unsigned_abs();
                    let height = (end.1 - start.1).unsigned_abs();
                    let x = start.0.min(end.0);
                    let y = start.1.min(end.1);
                    let _ = fv_paint::draw_rectangle(image, x, y, width, height, brush);
                }
                PaintTool::Ellipse => {
                    let center = ((start.0 + end.0) / 2, (start.1 + end.1) / 2);
                    let radii = (
                        (end.0 - start.0).unsigned_abs() / 2,
                        (end.1 - start.1).unsigned_abs() / 2,
                    );
                    let _ = fv_paint::draw_ellipse(image, center, radii, brush);
                }
                PaintTool::FloodFill => {
                    let _ =
                        fv_paint::flood_fill(image, start, self.paint_color, self.paint_tolerance);
                }
                PaintTool::ColorPicker => {
                    if let Ok(color) = fv_paint::pick_color(image, start) {
                        self.paint_color = color;
                    }
                }
                PaintTool::Text => {
                    // Text tool handled separately
                }
            }

            // Update texture
            if let Some(texture) = self.texture.as_mut() {
                let color = egui::ColorImage::from_rgba_unmultiplied(
                    [image.width() as usize, image.height() as usize],
                    image.as_rgba(),
                );
                texture.set(color, egui::TextureOptions::default());
            }
        }
    }

    fn show_thumbnails(&mut self, ctx: &Context) {
        egui::SidePanel::right("thumbnails")
            .resizable(true)
            .default_width(180.0)
            .show(ctx, |ui| {
                ui.heading("Thumbnails");
                ui.add_space(5.0);
                let files: Vec<PathBuf> = self.navigation.entries().to_vec();
                if files.is_empty() {
                    ui.label("(no files)");
                    return;
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (idx, path) in files.iter().enumerate() {
                        let is_current = self.navigation.current_index() == Some(idx);
                        let selectable = ui.selectable_label(
                            is_current,
                            path.file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .to_string(),
                        );
                        if selectable.clicked() {
                            self.navigation.select(idx);
                            if let Some(p) = self.navigation.current_path().map(|p| p.to_path_buf())
                            {
                                self.load_file(ctx, &p);
                            }
                        }
                        if let Some(handle) = self.thumbnails.get(ctx, path) {
                            ui.add(
                                egui::Image::new(&handle)
                                    .fit_to_exact_size(egui::vec2(160.0, 120.0)),
                            );
                        }
                    }
                });
            });
    }

    fn show_burn_dialog(&mut self, ctx: &Context) {
        if !self.show_burn {
            return;
        }
        let devices = Self::detect_optical_drives();
        let selected_device = if self.burn_destination.is_empty() {
            "Select a device".to_owned()
        } else {
            self.burn_destination.clone()
        };
        let mut browse = false;
        let mut burn = false;

        egui::Window::new("Burn ISO")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("Source: {} file(s)", self.burn_sources.len()));
                    if ui.button("Select images...").clicked()
                        && let Some(paths) = FileDialog::new()
                            .add_filter("Images", IMAGE_EXTENSIONS)
                            .add_filter("All files", &["*"])
                            .pick_files()
                    {
                        self.burn_sources = paths;
                    }
                });
                for path in self.burn_sources.iter().take(3) {
                    ui.small(path.display().to_string());
                }
                if self.burn_sources.len() > 3 {
                    ui.small(format!("... and {} more", self.burn_sources.len() - 3));
                }
                ui.horizontal(|ui| {
                    if self.burn_to_iso {
                        ui.label("ISO:");
                        ui.text_edit_singleline(&mut self.burn_destination);
                        if ui.button("Browse...").clicked() {
                            browse = true;
                        }
                    } else {
                        ui.label("Device:");
                        if devices.is_empty() {
                            ui.label("(no optical drives found)");
                            ui.text_edit_singleline(&mut self.burn_destination);
                        } else {
                            egui::ComboBox::from_id_salt("burn_device")
                                .selected_text(selected_device)
                                .show_ui(ui, |ui| {
                                    for device in &devices {
                                        ui.selectable_value(
                                            &mut self.burn_destination,
                                            device.clone(),
                                            device.as_str(),
                                        );
                                    }
                                });
                        }
                    }
                });
                if ui
                    .checkbox(
                        &mut self.burn_to_iso,
                        "Create an ISO image instead of burning a disc",
                    )
                    .changed()
                {
                    self.burn_destination.clear();
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!self.burn_sources.is_empty(), egui::Button::new("Burn"))
                        .clicked()
                    {
                        burn = true;
                    }
                    if ui.button("Cancel").clicked() {
                        self.show_burn = false;
                    }
                });
            });
        if browse
            && let Some(path) = FileDialog::new()
                .add_filter("ISO image", &["iso"])
                .set_file_name("freeview.iso")
                .save_file()
        {
            self.burn_destination = path.to_string_lossy().into_owned();
        }
        if burn {
            self.burn_current();
        }
    }

    fn burn_current(&mut self) {
        if self.burn_sources.is_empty() {
            self.error = Some("Select at least one image to burn".to_owned());
            return;
        }
        if self.burn_destination.is_empty() {
            self.error = Some(if self.burn_to_iso {
                "Choose an ISO output path".to_owned()
            } else {
                "Choose an optical drive".to_owned()
            });
            return;
        }
        if self.burn_to_iso {
            let output = PathBuf::from(&self.burn_destination);
            match fv_burning::create_iso(&output, &self.burn_sources) {
                Ok(()) => {
                    self.show_burn = false;
                    self.error = None;
                    self.status = format!("ISO created at '{}'", output.display());
                }
                Err(error) => {
                    self.error = Some(format!("ISO creation failed: {error}"));
                    self.status = "ISO creation failed".to_owned();
                }
            }
            return;
        }

        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock after Unix epoch")
            .as_nanos();
        let iso =
            std::env::temp_dir().join(format!("freeview-burn-{}-{nonce}.iso", std::process::id()));
        let result = fv_burning::create_iso(&iso, &self.burn_sources)
            .and_then(|_| fv_burning::burn_iso(&iso, &self.burn_destination, false));
        let _ = std::fs::remove_file(&iso);
        match result {
            Ok(()) => {
                self.show_burn = false;
                self.error = None;
                self.status = format!("Disc burned to {}", self.burn_destination);
            }
            Err(error) => {
                self.error = Some(format!("Burn failed: {error}"));
                self.status = "Burn failed".to_owned();
            }
        }
    }

    fn detect_optical_drives() -> Vec<String> {
        let mut drives = Vec::new();

        // Check /dev for optical drives
        if let Ok(entries) = std::fs::read_dir("/dev") {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                // Look for sr* (SCSI CD-ROM) or cd* devices
                if name.starts_with("sr") || name.starts_with("cd") {
                    let path = format!("/dev/{}", name);
                    if !drives.contains(&path) {
                        drives.push(path);
                    }
                }
            }
        }

        drives
    }

    fn show_scan_dialog(&mut self, ctx: &Context) {
        if !self.show_scan {
            return;
        }

        // Initialize scan devices if not already done
        if self.scan_devices.is_none() && self.scan_enumeration_rx.is_none() {
            self.scan_devices = Some(Vec::new());
            self.scan_enumeration_state = ScanEnumerationState::Loading;
            // Start background enumeration with mpsc channel
            let (tx, rx) = mpsc::channel();
            self.scan_enumeration_rx = Some(rx);
            std::thread::spawn(move || {
                let devices = fv_scan::list_devices();
                let state = match devices {
                    Ok(devices) => ScanEnumerationState::Ready(devices),
                    Err(e) => ScanEnumerationState::Error(e.to_string()),
                };
                let _ = tx.send(state);
            });
        }

        // Check for results from background thread
        if let Some(rx) = &self.scan_enumeration_rx
            && let Ok(state) = rx.try_recv()
        {
            self.scan_enumeration_state = state;
            self.scan_enumeration_rx = None;
        }

        // Handle scan enumeration state
        let state = std::mem::take(&mut self.scan_enumeration_state);
        match state {
            ScanEnumerationState::Loading => {
                self.scan_enumeration_state = ScanEnumerationState::Loading;
                egui::Window::new("Scan")
                    .collapsible(false)
                    .resizable(false)
                    .show(ctx, |ui| {
                        ui.label("Scanning for devices...");
                        ui.add(egui::Spinner::new());
                    });
                ctx.request_repaint();
            }
            ScanEnumerationState::Ready(devices) => {
                if !devices
                    .iter()
                    .any(|device| device.id == self.scan_destination)
                {
                    self.scan_destination = devices
                        .first()
                        .map(|device| device.id.clone())
                        .unwrap_or_default();
                }
                self.scan_devices = Some(devices.clone());
                self.scan_enumeration_state = ScanEnumerationState::Ready(devices);
                self.show_scan_dialog_content(ctx);
            }
            ScanEnumerationState::Error(e) => {
                self.scan_enumeration_state = ScanEnumerationState::Error(e.clone());
                egui::Window::new("Scan")
                    .collapsible(false)
                    .resizable(false)
                    .show(ctx, |ui| {
                        ui.label(format!("Failed to enumerate scanners: {e}"));
                        if ui.button("Retry").clicked() {
                            self.scan_enumeration_state = ScanEnumerationState::Idle;
                            self.scan_devices = None;
                        }
                        if ui.button("Cancel").clicked() {
                            self.show_scan = false;
                        }
                    });
            }
            ScanEnumerationState::Idle => {
                if self.scan_devices.is_none() {
                    self.scan_enumeration_state = ScanEnumerationState::Loading;
                    let (tx, rx) = mpsc::channel();
                    self.scan_enumeration_rx = Some(rx);
                    std::thread::spawn(move || {
                        let devices = fv_scan::list_devices();
                        let state = match devices {
                            Ok(devices) => ScanEnumerationState::Ready(devices),
                            Err(e) => ScanEnumerationState::Error(e.to_string()),
                        };
                        let _ = tx.send(state);
                    });
                } else {
                    self.scan_enumeration_state = ScanEnumerationState::Idle;
                    self.show_scan_dialog_content(ctx);
                }
            }
        }
    }

    fn show_scan_dialog_content(&mut self, ctx: &Context) {
        let devices = self.scan_devices.as_ref().unwrap();
        let selected = devices
            .iter()
            .find(|device| device.id == self.scan_destination)
            .map(|device| device.description.as_str())
            .unwrap_or("");
        let mut scan = false;

        egui::Window::new("Scan")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Device:");
                    if devices.is_empty() {
                        ui.label("(no scanners found)");
                    } else {
                        egui::ComboBox::from_id_salt("scan_device")
                            .selected_text(selected)
                            .show_ui(ui, |ui| {
                                for device in devices {
                                    ui.selectable_value(
                                        &mut self.scan_destination,
                                        device.id.clone(),
                                        &device.description,
                                    );
                                }
                            });
                    }
                });
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!devices.is_empty(), egui::Button::new("Scan"))
                        .clicked()
                    {
                        scan = true;
                    }
                    if ui.button("Cancel").clicked() {
                        self.show_scan = false;
                    }
                });
            });
        if scan {
            self.scan_image(ctx);
        }
    }

    fn scan_image(&mut self, ctx: &Context) {
        let Some(output) = FileDialog::new()
            .add_filter("PNG", &["png"])
            .set_file_name("scan.png")
            .save_file()
        else {
            return;
        };
        let options = fv_scan::ScanOptions {
            device: self.scan_destination.clone(),
            ..Default::default()
        };
        match fv_scan::scan(&output, &options) {
            Ok(()) => {
                self.show_scan = false;
                self.error = None;
                self.load_file(ctx, &output);
                self.status = format!("Scanned to '{}'", output.display());
            }
            Err(error) => {
                self.error = Some(format!("Scan failed: {error}"));
                self.status = "Scan failed".to_owned();
            }
        }
    }

    fn show_print_dialog(&mut self, ctx: &Context) {
        if !self.show_print {
            return;
        }

        // Initialize printer enumeration if not already done
        if self.print_printers.is_none() && self.print_enumeration_rx.is_none() {
            self.print_printers = Some(Vec::new());
            self.print_enumeration_state = ScanEnumerationState::Loading;
            // Start background enumeration with mpsc channel
            let (tx, rx) = mpsc::channel();
            self.print_enumeration_rx = Some(rx);
            std::thread::spawn(move || {
                let printers = Self::list_cups_printers();
                let state = match printers {
                    Ok(printers) => ScanEnumerationState::Ready(
                        printers
                            .into_iter()
                            .map(|p| fv_scan::ScanDevice {
                                id: p.clone(),
                                description: p,
                            })
                            .collect(),
                    ),
                    Err(e) => ScanEnumerationState::Error(e.to_string()),
                };
                let _ = tx.send(state);
            });
        }

        // Check for results from background thread
        if let Some(rx) = &self.print_enumeration_rx
            && let Ok(state) = rx.try_recv()
        {
            self.print_enumeration_state = state;
            self.print_enumeration_rx = None;
        }

        // Handle print enumeration state
        let state = std::mem::take(&mut self.print_enumeration_state);
        match state {
            ScanEnumerationState::Loading => {
                self.print_enumeration_state = ScanEnumerationState::Loading;
                egui::Window::new("Print")
                    .collapsible(false)
                    .resizable(false)
                    .show(ctx, |ui| {
                        ui.label("Enumerating CUPS printers...");
                        ui.add(egui::Spinner::new());
                    });
                ctx.request_repaint();
            }
            ScanEnumerationState::Ready(devices) => {
                self.print_printers = Some(devices.iter().map(|d| d.description.clone()).collect());
                self.print_enumeration_state = ScanEnumerationState::Ready(devices);
                self.show_print_dialog_content(ctx);
            }
            ScanEnumerationState::Error(e) => {
                self.print_enumeration_state = ScanEnumerationState::Error(e.clone());
                egui::Window::new("Print")
                    .collapsible(false)
                    .resizable(false)
                    .show(ctx, |ui| {
                        ui.label(format!("Failed to enumerate printers: {e}"));
                        if ui.button("Retry").clicked() {
                            self.print_enumeration_state = ScanEnumerationState::Idle;
                            self.print_printers = None;
                        }
                        if ui.button("Cancel").clicked() {
                            self.show_print = false;
                        }
                    });
            }
            ScanEnumerationState::Idle => {
                if self.print_printers.is_none() {
                    self.print_enumeration_state = ScanEnumerationState::Loading;
                    let (tx, rx) = mpsc::channel();
                    self.print_enumeration_rx = Some(rx);
                    std::thread::spawn(move || {
                        let printers = Self::list_cups_printers();
                        let state = match printers {
                            Ok(printers) => ScanEnumerationState::Ready(
                                printers
                                    .into_iter()
                                    .map(|p| fv_scan::ScanDevice {
                                        id: p.clone(),
                                        description: p,
                                    })
                                    .collect(),
                            ),
                            Err(e) => ScanEnumerationState::Error(e.to_string()),
                        };
                        let _ = tx.send(state);
                    });
                } else {
                    self.print_enumeration_state = ScanEnumerationState::Idle;
                    self.show_print_dialog_content(ctx);
                }
            }
        }
    }

    fn show_print_dialog_content(&mut self, ctx: &Context) {
        let printers = self.print_printers.as_ref().unwrap();
        let default_printer = Self::get_default_cups_printer().unwrap_or_default();
        let selected = if !self.print_destination.is_empty() {
            self.print_destination.clone()
        } else if !default_printer.is_empty() {
            default_printer
        } else {
            printers.first().cloned().unwrap_or_default()
        };
        let mut print = false;

        egui::Window::new("Print")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Printer (CUPS):");
                    if printers.is_empty() {
                        ui.label("(no printers found)");
                    } else {
                        egui::ComboBox::from_id_salt("print_printer")
                            .selected_text(selected)
                            .show_ui(ui, |ui| {
                                for printer in printers {
                                    ui.selectable_value(
                                        &mut self.print_destination,
                                        printer.clone(),
                                        printer,
                                    );
                                }
                            });
                    }
                });
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!printers.is_empty(), egui::Button::new("Print"))
                        .clicked()
                    {
                        print = true;
                    }
                    if ui.button("Cancel").clicked() {
                        self.show_print = false;
                    }
                });
            });
        if print {
            self.print_current_image();
        }
    }

    fn print_current_image(&mut self) {
        let Some(image) = &self.image else {
            self.error = Some("No image loaded".to_owned());
            return;
        };
        let destination = if !self.print_destination.is_empty() {
            Some(self.print_destination.clone())
        } else {
            Self::get_default_cups_printer().ok().or_else(|| {
                self.print_printers
                    .as_ref()
                    .and_then(|printers| printers.first().cloned())
            })
        };
        let options = fv_print::PrintOptions {
            destination,
            ..Default::default()
        };
        match fv_print::print_image(image, &options) {
            Ok(job) => {
                self.show_print = false;
                self.error = None;
                self.status = format!("Print job {} submitted", job.id);
            }
            Err(error) => {
                self.error = Some(format!("Print failed: {error}"));
                self.status = "Print failed".to_owned();
            }
        }
    }

    /// List CUPS printers using lpstat -p
    fn list_cups_printers() -> Result<Vec<String>, String> {
        let output = std::process::Command::new("lpstat")
            .arg("-p")
            .output()
            .map_err(|e| format!("Failed to run lpstat: {e}"))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("lpstat failed: {stderr}"));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let printers = stdout
            .lines()
            .filter_map(|line| {
                // lpstat -p output format: "printer NAME is idle.  enabled since DATE"
                if line.starts_with("printer ") {
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    if parts.len() >= 2 {
                        Some(parts[1].to_string())
                    } else {
                        None
                    }
                } else {
                    None
                }
            })
            .collect();
        Ok(printers)
    }

    /// Get default CUPS printer using lpstat -d
    fn get_default_cups_printer() -> Result<String, String> {
        let output = std::process::Command::new("lpstat")
            .arg("-d")
            .output()
            .map_err(|e| format!("Failed to run lpstat -d: {e}"))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("lpstat -d failed: {stderr}"));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        // lpstat -d output format: "system default destination: PRINTER_NAME"
        if let Some(line) = stdout.lines().next()
            && let Some(colon_pos) = line.rfind(':')
        {
            let printer = line[colon_pos + 1..].trim();
            return Ok(printer.to_string());
        }
        Err("No default printer found".to_string())
    }

    fn show_adjustments_dialog(&mut self, ctx: &Context) {
        if !self.show_adjustments {
            return;
        }
        let mut open = self.show_adjustments;
        let mut apply = false;
        let mut cancel = false;
        let mut reset = false;
        egui::Window::new("Adjustments")
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Brightness");
                    ui.add(egui::Slider::new(&mut self.adjust_brightness, -255..=255));
                });
                ui.horizontal(|ui| {
                    ui.label("Contrast");
                    ui.add(egui::Slider::new(&mut self.adjust_contrast, -255..=255));
                });
                ui.horizontal(|ui| {
                    ui.label("Gamma");
                    ui.add(egui::Slider::new(&mut self.adjust_gamma, 0.1..=5.0));
                });
                ui.horizontal(|ui| {
                    if ui.button("Apply").clicked() {
                        apply = true;
                    }
                    if ui.button("Reset").clicked() {
                        reset = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        self.show_adjustments = open && !cancel;
        if !apply && !reset {
            return;
        }
        if reset {
            self.reset_adjustments(ctx);
            return;
        }
        self.show_adjustments = false;
        self.apply_adjustments(ctx);
    }

    fn apply_adjustments(&mut self, ctx: &Context) {
        if self.adjustment_original.is_none() {
            self.adjustment_original = self.image.clone();
        }
        let brightness = self.adjust_brightness;
        let contrast = self.adjust_contrast;
        let gamma = self.adjust_gamma;
        let Some(original) = &self.adjustment_original else {
            return;
        };
        let mut pixels = original.as_rgba().to_vec();
        let mut table = [0_u8; 256];
        for (index, entry) in table.iter_mut().enumerate() {
            let mut value = index as i32 + brightness as i32;
            value = (value - 128) * (100 + contrast as i32) / 100 + 128;
            if gamma > 0.0 {
                let normalized = value as f64 / 255.0;
                value = (normalized.powf(1.0 / gamma) * 255.0).round() as i32;
            }
            *entry = value.clamp(0, 255) as u8;
        }
        for chunk in pixels.chunks_exact_mut(4) {
            chunk[0] = table[chunk[0] as usize];
            chunk[1] = table[chunk[1] as usize];
            chunk[2] = table[chunk[2] as usize];
        }
        let new_image = Image::new(original.width(), original.height(), pixels)
            .expect("RGBA buffer length matches image dimensions");
        self.set_image(ctx, new_image);
        self.modified = true;
        self.status = "Adjustments applied".to_owned();
        self.push_history(ctx);
    }

    fn reset_adjustments(&mut self, ctx: &Context) {
        self.adjust_brightness = 0;
        self.adjust_contrast = 0;
        self.adjust_gamma = 1.0;
        if let Some(original) = self.adjustment_original.take() {
            self.set_image(ctx, original);
            self.modified = true;
            self.push_history(ctx);
        }
        self.status = "Adjustments reset".to_owned();
    }

    fn show_iptc_dialog(&mut self, ctx: &Context) {
        if !self.show_iptc {
            return;
        }
        let mut open = self.show_iptc;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("IPTC Metadata")
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Caption");
                    ui.add(egui::TextEdit::multiline(&mut self.iptc_caption).desired_width(360.0));
                });
                ui.horizontal(|ui| {
                    ui.label("Author");
                    ui.add(egui::TextEdit::singleline(&mut self.iptc_author));
                    ui.label("Copyright");
                    ui.add(egui::TextEdit::singleline(&mut self.iptc_copyright));
                });
                ui.horizontal(|ui| {
                    ui.label("Keywords (comma separated)");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.iptc_keywords).desired_width(360.0),
                    );
                });
                ui.horizontal(|ui| {
                    if ui.button("Apply").clicked() {
                        apply = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        self.show_iptc = open && !cancel;
        if !apply {
            return;
        }
        self.show_iptc = false;
        let metadata = fv_metadata::iptc::IptcMetadata {
            caption: self.iptc_caption.clone(),
            author: self.iptc_author.clone(),
            copyright: self.iptc_copyright.clone(),
            keywords: self
                .iptc_keywords
                .split(',')
                .map(str::trim)
                .filter(|keyword| !keyword.is_empty())
                .map(str::to_owned)
                .collect(),
        };
        let Some(path) = self.loaded_path.as_ref() else {
            return;
        };
        match fv_metadata::iptc::write(path, &metadata) {
            Ok(()) => {
                self.status = "IPTC metadata saved".to_owned();
                self.error = None;
            }
            Err(error) => {
                self.error = Some(error.to_string());
                self.status = "IPTC metadata save failed".to_owned();
            }
        }
    }

    fn show_email_dialog(&mut self, ctx: &Context) {
        if !self.show_email {
            return;
        }
        let mut open = self.show_email;
        let mut send = false;
        let mut cancel = false;
        egui::Window::new("Email Image")
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("SMTP Server:");
                    ui.add(egui::TextEdit::singleline(&mut self.email_server).desired_width(240.0));
                });
                ui.horizontal(|ui| {
                    ui.label("Username:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.email_username).desired_width(240.0),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label("Password:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.email_password)
                            .password(true)
                            .desired_width(240.0),
                    );
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.email_tls, "Use TLS");
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("From:");
                    ui.add(egui::TextEdit::singleline(&mut self.email_from).desired_width(360.0));
                });
                ui.horizontal(|ui| {
                    ui.label("To:");
                    ui.add(egui::TextEdit::singleline(&mut self.email_to).desired_width(360.0));
                });
                ui.horizontal(|ui| {
                    ui.label("Subject:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.email_subject).desired_width(360.0),
                    );
                });
                ui.horizontal(|ui| {
                    if ui.button("Send").clicked() {
                        send = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        self.show_email = open && !cancel;
        if !send {
            return;
        }
        self.show_email = false;
        let Some(path) = self.loaded_path.as_ref() else {
            self.error = Some("No image loaded to email".into());
            self.status = "Cannot email: no image loaded".to_owned();
            return;
        };
        let options = fv_email::EmailOptions {
            server: self.email_server.clone(),
            from: self.email_from.clone(),
            to: self
                .email_to
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
            subject: self.email_subject.clone(),
            username: self.email_username.clone(),
            password: self.email_password.clone(),
            require_tls: self.email_tls,
            timeout: std::time::Duration::from_secs(60),
        };
        match fv_email::send(&options, path) {
            Ok(()) => self.status = "Image emailed successfully".to_owned(),
            Err(e) => {
                self.error = Some(e.to_string());
                self.status = "Email send failed".to_owned();
            }
        }
    }

    fn show_ftp_dialog(&mut self, ctx: &Context) {
        if self.ftp_dialog.is_none() {
            return;
        }
        let mut open = true;
        let mut execute = false;
        let mut cancel = false;
        egui::Window::new(format!("FTP {}", self.ftp_dialog.as_ref().unwrap().label()))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Server URL:");
                    ui.add(egui::TextEdit::singleline(&mut self.ftp_url).desired_width(400.0));
                });
                ui.horizontal(|ui| {
                    ui.label("Username:");
                    ui.add(egui::TextEdit::singleline(&mut self.ftp_username).desired_width(240.0));
                });
                ui.horizontal(|ui| {
                    ui.label("Password:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.ftp_password)
                            .password(true)
                            .desired_width(240.0),
                    );
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.ftp_tls, "Use FTPS (explicit TLS)");
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Execute").clicked() {
                        execute = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if !open || cancel {
            self.ftp_dialog = None;
            return;
        }
        if !execute {
            return;
        }
        self.ftp_dialog = None;
        let Some(path) = self.loaded_path.as_ref() else {
            self.error = Some("No image loaded for FTP".into());
            self.status = "Cannot FTP: no image loaded".to_owned();
            return;
        };
        let options = fv_ftp::FtpOptions {
            username: self.ftp_username.clone(),
            password: self.ftp_password.clone(),
            require_tls: self.ftp_tls,
            timeout: std::time::Duration::from_secs(60),
        };
        let result = match self.ftp_dialog.as_ref().unwrap() {
            FtpOperation::Upload => fv_ftp::upload(&self.ftp_url, path, &options),
            FtpOperation::Download => {
                // For download, we need a destination path
                fv_ftp::download(&self.ftp_url, path, &options)
            }
        };
        match result {
            Ok(()) => {
                self.status = format!(
                    "FTP {} successful",
                    self.ftp_dialog.as_ref().unwrap().label().to_lowercase()
                )
            }
            Err(e) => {
                self.error = Some(e.to_string());
                self.status = format!(
                    "FTP {} failed",
                    self.ftp_dialog.as_ref().unwrap().label().to_lowercase()
                );
            }
        }
    }

    fn run_ocr(&mut self) {
        let Some(path) = self.loaded_path.as_ref() else {
            self.error = Some("No image loaded for OCR".into());
            self.status = "Cannot OCR: no image loaded".to_owned();
            return;
        };
        match fv_ocr::recognize(path, &self.ocr_language) {
            Ok(text) => {
                if text.trim().is_empty() {
                    self.status = "OCR: no text found".to_owned();
                } else {
                    self.ocr_result_text = text;
                    self.show_ocr_result = true;
                    self.status = "OCR completed".to_owned();
                }
            }
            Err(e) => {
                self.error = Some(e.to_string());
                self.status = "OCR failed".to_owned();
            }
        }
    }

    fn show_ocr_result_dialog(&mut self, ctx: &Context) {
        if !self.show_ocr_result {
            return;
        }
        egui::Window::new("OCR Result")
            .collapsible(false)
            .resizable(true)
            .show(ctx, |ui| {
                ui.set_min_width(500.0);
                ui.set_min_height(400.0);
                ui.add(
                    egui::TextEdit::multiline(&mut self.ocr_result_text)
                        .desired_rows(20)
                        .desired_width(500.0)
                        .interactive(false),
                );
                ui.horizontal(|ui| {
                    if ui.button("Copy to Clipboard").clicked() {
                        ui.ctx().copy_text(self.ocr_result_text.clone());
                    }
                    if ui.button("Close").clicked() {
                        self.show_ocr_result = false;
                    }
                });
            });
    }

    fn show_about(&mut self, ctx: &Context) {
        if !self.show_about {
            return;
        }
        egui::Window::new("About FreeView")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label("FreeView");
                ui.label("A fast image viewer written in Rust.");
                ui.separator();
                if ui.button("Close").clicked() {
                    self.show_about = false;
                }
            });
    }

    fn show_8bf_warning_dialog(&mut self, ctx: &Context) {
        if !self.show_8bf_warning {
            return;
        }
        let mut continue_anyway = false;
        egui::Window::new("⚠ Windows 8BF Runtime Required")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(400.0);
                ui.set_max_width(500.0);
                ui.vertical(|ui| {
                    ui.add_space(10.0);
                    ui.heading("⚠ Windows 8BF Dependencies Missing");
                    ui.add_space(5.0);
                    ui.label(crate::filter_factory::filter_factory_status_message());
                    ui.add_space(10.0);

                    ui.separator();
                    ui.add_space(5.0);

                    ui.label("FreeView's native libfv_plugin_runtime.so supports plugins compiled natively for Linux.");
                    ui.label("It cannot execute existing Windows .8bf binaries; those still require Wine and the Windows runtime DLLs.");
                    ui.add_space(10.0);
                    ui.label("To run this Windows Filter Factory plugin, install the missing components:");
                    ui.add_space(5.0);

                    // List missing components with download links
                    ui.vertical(|ui| {
                        ui.label("Required components:");
                        ui.add_space(5.0);

                        if !crate::filter_factory::is_plugin_dll_32_available() || !crate::filter_factory::is_plugin_dll_64_available() {
                            ui.horizontal(|ui| {
                                ui.label("• PLUGIN.dll (Filter Factory runtime)");
                                if ui.small_button("⚠ dllme.com (unofficial)").clicked() {
                                    open_url(crate::filter_factory::FilterFactoryDownloadUrls::PLUGIN_DLL);
                                }
                            });
                        }

                        if !crate::filter_factory::is_msvcrt10_available() {
                            ui.horizontal(|ui| {
                                ui.label("• MSVCRT10.dll (Visual C++ 1.0 runtime, 32-bit only)");
                                if ui.small_button("⚠ dllme.com (unofficial)").clicked() {
                                    open_url(crate::filter_factory::FilterFactoryDownloadUrls::MSVCRT10_DLL);
                                }
                            });
                        }
                    });

                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(10.0);

                    // Installation instructions
                    ui.vertical(|ui| {
                        ui.label("📁 Installation Instructions:");
                        ui.add_space(5.0);
                        ui.label("1. Download the DLLs using the links below");
                        ui.label("2. Extract/unzip the downloaded files");
                        ui.label("3. Place the DLLs in one of these locations (searched at startup):");
                        for path in get_install_locations_display() {
                            ui.label(format!("   • {}", path));
                        }
                        ui.label("4. Restart FreeView");
                        ui.add_space(5.0);
                        ui.hyperlink_to(
                            "Wine is required on Linux/Unix to run existing Windows .8bf plugins.",
                            crate::filter_factory::FilterFactoryDownloadUrls::WINEHQ,
                        );
                    });

                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(10.0);

                    ui.label("Options:");
                    ui.add_space(5.0);

                    ui.horizontal(|ui| {
                        if ui.add_sized([120.0, 30.0], egui::Button::new("✓ Continue Anyway")).clicked() {
                            continue_anyway = true;
                        }

                        if ui.add_sized([150.0, 30.0], egui::Button::new("🔗 Adobe SDK (official)")).clicked() {
                            open_url(crate::filter_factory::FilterFactoryDownloadUrls::ADOBE_FILTER_FACTORY_SDK);
                        }

                        if ui.add_sized([150.0, 30.0], egui::Button::new("⚠ dllme.com PLUGIN.dll")).clicked() {
                            open_url(crate::filter_factory::FilterFactoryDownloadUrls::PLUGIN_DLL);
                        }

                        if ui.add_sized([150.0, 30.0], egui::Button::new("⚠ dllme.com pspiHost.dll")).clicked() {
                            open_url(crate::filter_factory::FilterFactoryDownloadUrls::PSPI_HOST_DLL);
                        }

                        if ui.add_sized([150.0, 30.0], egui::Button::new("⚠ dllme.com MSVCRT10.dll")).clicked() {
                            open_url(crate::filter_factory::FilterFactoryDownloadUrls::MSVCRT10_DLL);
                        }

                        if ui.add_sized([120.0, 30.0], egui::Button::new("🔗 Microsoft VC++")).clicked() {
                            open_url(crate::filter_factory::FilterFactoryDownloadUrls::MICROSOFT_VC_REDIST);
                        }

                        if ui.add_sized([100.0, 30.0], egui::Button::new("✗ Cancel")).clicked() {
                            self.show_8bf_warning = false;
                        }
                    });

                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(5.0);
                    ui.small("⚠ LEGAL WARNING: dllme.com is an unofficial third-party site.");
                    ui.small("Downloading DLLs carries risks (malware, version mismatch, license).");
                    ui.small("YOU ASSUME ALL RESPONSIBILITY. FreeView developers not liable.");
                    ui.small("Prefer official sources (Adobe SDK, Microsoft) when possible.");
                });
            });
        if continue_anyway {
            self.execute(ctx, Command::EightBfFilter);
        }
    }

    fn show_error(&mut self, ctx: &Context) {
        if let Some(error) = self.error.clone() {
            egui::Window::new("Error")
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.colored_label(egui::Color32::RED, error);
                    if ui.button("OK").clicked() {
                        self.error = None;
                    }
                });
        }
    }

    fn show_status(&mut self, ctx: &Context) {
        if !self.status.is_empty() {
            egui::TopBottomPanel::bottom("status_bar")
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label(&self.status);
                });
        }
    }

    fn show_menu_bar(&mut self, ctx: &Context) {
        egui::TopBottomPanel::top("menu_bar").show(ctx, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                let has_image = self.image.is_some();

                // File menu
                ui.menu_button("File", |ui| {
                    if ui.button("Open...").clicked() {
                        self.execute(ctx, Command::Open);
                        ui.close();
                    }
                    if ui.button("Save As...").clicked() {
                        self.execute(ctx, Command::SaveAs);
                        ui.close();
                    }
                    if ui.button("Print...").clicked() {
                        self.execute(ctx, Command::Print);
                        ui.close();
                    }
                    if ui.button("Scan...").clicked() {
                        self.execute(ctx, Command::Scan);
                        ui.close();
                    }
                    if ui.button("Burn ISO...").clicked() {
                        self.execute(ctx, Command::Burn);
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Exit").clicked() {
                        self.execute(ctx, Command::Exit);
                        ui.close();
                    }
                });

                // Edit menu
                ui.menu_button("Edit", |ui| {
                    if ui
                        .add_enabled(has_image, egui::Button::new("Undo"))
                        .clicked()
                    {
                        self.execute(ctx, Command::Undo);
                        ui.close();
                    }
                    if ui
                        .add_enabled(has_image, egui::Button::new("Redo"))
                        .clicked()
                    {
                        self.execute(ctx, Command::Redo);
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .add_enabled(has_image, egui::Button::new("Crop"))
                        .clicked()
                    {
                        self.execute(ctx, Command::Crop);
                        ui.close();
                    }
                    if ui
                        .add_enabled(has_image, egui::Button::new("Clear Selection"))
                        .clicked()
                    {
                        self.execute(ctx, Command::ClearSelection);
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .add_enabled(has_image, egui::Button::new("Rotate 90° Clockwise"))
                        .clicked()
                    {
                        self.execute(ctx, Command::RotateClockwise);
                        ui.close();
                    }
                    if ui
                        .add_enabled(has_image, egui::Button::new("Rotate 90° Counter-Clockwise"))
                        .clicked()
                    {
                        self.execute(ctx, Command::RotateCounterClockwise);
                        ui.close();
                    }
                    if ui
                        .add_enabled(has_image, egui::Button::new("Flip Horizontal"))
                        .clicked()
                    {
                        self.execute(ctx, Command::FlipHorizontal);
                        ui.close();
                    }
                    if ui
                        .add_enabled(has_image, egui::Button::new("Flip Vertical"))
                        .clicked()
                    {
                        self.execute(ctx, Command::FlipVertical);
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .add_enabled(has_image, egui::Button::new("Invert Colors"))
                        .clicked()
                    {
                        self.execute(ctx, Command::Invert);
                        ui.close();
                    }
                    if ui
                        .add_enabled(has_image, egui::Button::new("Grayscale"))
                        .clicked()
                    {
                        self.execute(ctx, Command::Grayscale);
                        ui.close();
                    }
                });

                // View menu
                ui.menu_button("View", |ui| {
                    if ui
                        .add_enabled(has_image, egui::Button::new("Zoom In"))
                        .clicked()
                    {
                        self.execute(ctx, Command::ZoomIn);
                        ui.close();
                    }
                    if ui
                        .add_enabled(has_image, egui::Button::new("Zoom Out"))
                        .clicked()
                    {
                        self.execute(ctx, Command::ZoomOut);
                        ui.close();
                    }
                    if ui
                        .add_enabled(has_image, egui::Button::new("Original Size"))
                        .clicked()
                    {
                        self.execute(ctx, Command::OriginalSize);
                        ui.close();
                    }
                    if ui
                        .add_enabled(has_image, egui::Button::new("Fit to Window"))
                        .clicked()
                    {
                        self.execute(ctx, Command::FitToWindow);
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Fullscreen").clicked() {
                        self.execute(ctx, Command::ToggleFullscreen);
                        ui.close();
                    }
                    if ui.button("Thumbnails").clicked() {
                        self.execute(ctx, Command::ToggleThumbnails);
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .add_enabled(has_image, egui::Button::new("Previous"))
                        .clicked()
                    {
                        self.execute(ctx, Command::Previous);
                        ui.close();
                    }
                    if ui
                        .add_enabled(has_image, egui::Button::new("Next"))
                        .clicked()
                    {
                        self.execute(ctx, Command::Next);
                        ui.close();
                    }
                    if ui
                        .add_enabled(has_image, egui::Button::new("Previous Page"))
                        .clicked()
                    {
                        self.execute(ctx, Command::PreviousPage);
                        ui.close();
                    }
                    if ui
                        .add_enabled(has_image, egui::Button::new("Next Page"))
                        .clicked()
                    {
                        self.execute(ctx, Command::NextPage);
                        ui.close();
                    }
                });

                // Image menu
                ui.menu_button("Image", |ui| {
                    if ui
                        .add_enabled(has_image, egui::Button::new("Adjustments..."))
                        .clicked()
                    {
                        self.execute(ctx, Command::Adjustments);
                        ui.close();
                    }
                    if ui
                        .add_enabled(has_image, egui::Button::new("Auto Contrast"))
                        .clicked()
                    {
                        self.execute(ctx, Command::AutoContrast);
                        ui.close();
                    }
                    if let Some(cmd) = self.show_effects_menu(ui, has_image) {
                        self.execute(ctx, cmd);
                    }
                    ui.separator();
                    self.show_swap_colors_menu(ctx, ui, has_image);
                    if ui
                        .add_enabled(has_image, egui::Button::new("Photoshop 8BF Filter..."))
                        .clicked()
                    {
                        if !crate::filter_factory::is_filter_factory_available() {
                            self.show_8bf_warning = true;
                        } else {
                            self.execute(ctx, Command::EightBfFilter);
                        }
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .add_enabled(has_image, egui::Button::new("Apply Film LUT..."))
                        .clicked()
                    {
                        self.execute(ctx, Command::ApplyFilmLut);
                        ui.close();
                    }
                    if ui
                        .add_enabled(has_image, egui::Button::new("Apply ICC Profile..."))
                        .clicked()
                    {
                        self.execute(ctx, Command::ApplyIcc);
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .add_enabled(has_image, egui::Button::new("Optimize PNG..."))
                        .clicked()
                    {
                        self.execute(ctx, Command::OptimizePng);
                        ui.close();
                    }
                });

                // Video menu
                if has_image {
                    ui.menu_button("Video", |ui| {
                        if ui
                            .add_enabled(has_image, egui::Button::new("Play Video..."))
                            .clicked()
                        {
                            self.execute(ctx, Command::PlayVideo);
                            ui.close();
                        }
                        if ui
                            .add_enabled(has_image, egui::Button::new("Export Video..."))
                            .clicked()
                        {
                            self.execute(ctx, Command::ExportVideo);
                            ui.close();
                        }
                    });
                }

                // Options menu
                ui.menu_button("Options", |ui| {
                    if ui.button("Paint Mode").clicked() {
                        self.execute(ctx, Command::TogglePaint);
                        ui.close();
                    }
                    if ui.button("Slideshow").clicked() {
                        self.execute(ctx, Command::ToggleSlideshow);
                        ui.close();
                    }
                    if ui.button("OCR (F9)").clicked() {
                        self.execute(ctx, Command::Ocr);
                        ui.close();
                    }
                    ui.menu_button("OCR Language", |ui| {
                        if self.ocr_languages.is_none() {
                            match fv_ocr::languages() {
                                Ok(languages) => self.ocr_languages = Some(languages),
                                Err(error) => {
                                    ui.label(format!("Could not list languages: {error}"));
                                    return;
                                }
                            }
                        }
                        if let Some(languages) = &self.ocr_languages {
                            for language in languages {
                                if ui
                                    .selectable_label(
                                        self.ocr_language.as_str() == language.as_str(),
                                        language,
                                    )
                                    .clicked()
                                {
                                    self.ocr_language = language.clone();
                                    ui.close();
                                }
                            }
                        }
                    });
                    if ui.button("FTP Upload...").clicked() {
                        self.execute(ctx, Command::FtpUpload);
                        ui.close();
                    }
                    if ui.button("FTP Download...").clicked() {
                        self.execute(ctx, Command::FtpDownload);
                        ui.close();
                    }
                    if ui.button("Email Image...").clicked() {
                        self.execute(ctx, Command::EmailImage);
                        ui.close();
                    }
                    if ui.button("IPTC Metadata...").clicked() {
                        self.execute(ctx, Command::IptcMetadata);
                        ui.close();
                    }
                });

                // Help menu
                ui.menu_button("Help", |ui| {
                    if ui.button("About FreeView").clicked() {
                        self.execute(ctx, Command::About);
                        ui.close();
                    }
                });
            });
        });
    }

    fn show_effects_menu(&mut self, ui: &mut egui::Ui, has_image: bool) -> Option<Command> {
        let mut action = None;
        ui.menu_button("Effects", |ui| {
            for (label, effect) in [
                ("Blur", fv_effects::Effect::Blur { radius: 3 }),
                (
                    "Gaussian Blur",
                    fv_effects::Effect::GaussianBlur { sigma: 2.0 },
                ),
                ("Sharpen", fv_effects::Effect::Sharpen { amount: 50 }),
                ("Median", fv_effects::Effect::Median { radius: 3 }),
                ("Pixelate", fv_effects::Effect::Pixelize { block: 8 }),
                ("Sepia", fv_effects::Effect::Sepia),
                ("Edge Detection", fv_effects::Effect::EdgeDetection),
                ("Emboss", fv_effects::Effect::Emboss),
                (
                    "Oil Paint",
                    fv_effects::Effect::OilPaint {
                        radius: 5,
                        levels: 4,
                    },
                ),
                (
                    "Red Eye Reduction",
                    fv_effects::Effect::RedEyeReduction { strength: 50 },
                ),
            ] {
                if ui
                    .add_enabled(has_image, egui::Button::new(label))
                    .clicked()
                {
                    action = Some(Command::Effect(effect));
                    ui.close();
                }
            }
            ui.separator();
            if ui
                .add_enabled(has_image, egui::Button::new("Photoshop 8BF Filter..."))
                .clicked()
            {
                if !crate::filter_factory::is_filter_factory_available() {
                    self.show_8bf_warning = true;
                } else {
                    action = Some(Command::EightBfFilter);
                }
                ui.close();
            }
        });
        action
    }

    fn show_swap_colors_menu(&mut self, ctx: &Context, ui: &mut egui::Ui, has_image: bool) {
        ui.menu_button("Swap Colors", |ui| {
            for (label, mode) in [
                ("RGB → RBG", fv_effects::SwapColors::Rbg),
                ("RGB → BGR", fv_effects::SwapColors::Bgr),
                ("RGB → BRG", fv_effects::SwapColors::Brg),
                ("RGB → GRB", fv_effects::SwapColors::Grb),
                ("RGB → GBR", fv_effects::SwapColors::Gbr),
            ] {
                if ui
                    .add_enabled(has_image, egui::Button::new(label))
                    .clicked()
                {
                    self.execute(ctx, Command::SwapColors(mode));
                    ui.close();
                }
            }
        });
    }

    fn open_iptc(&mut self) {
        let Some(path) = self.loaded_path.as_ref() else {
            self.status = "Open a JPEG before editing IPTC metadata".to_owned();
            return;
        };
        match fv_metadata::iptc::read(path) {
            Ok(metadata) => {
                self.iptc_caption = metadata.caption;
                self.iptc_author = metadata.author;
                self.iptc_copyright = metadata.copyright;
                self.iptc_keywords = metadata.keywords.join(", ");
                self.show_iptc = true;
                self.error = None;
            }
            Err(error) => {
                self.error = Some(error.to_string());
                self.status = "Could not read IPTC metadata".to_owned();
            }
        }
    }

    fn execute(&mut self, ctx: &Context, command: Command) {
        if !matches!(&command, Command::Adjustments) {
            self.adjustment_original = None;
        }
        match command {
            Command::Open => {
                if let Some(path) = FileDialog::new()
                    .add_filter(
                        "Images",
                        &[
                            "avif", "bmp", "gif", "jpeg", "jpg", "png", "tiff", "tif", "webp",
                            "jxl", "jp2", "j2k", "dcm", "djv", "djvu", "dds", "exr", "flif", "hdr",
                            "ico", "pcx", "qoi", "tga", "svg", "wbmp", "xcf", "pdf", "mng", "wsq",
                        ],
                    )
                    .add_filter("All files", &["*"])
                    .pick_file()
                {
                    self.load_file(ctx, &path);
                }
            }
            Command::SaveAs => {
                if let Some(path) = FileDialog::new()
                    .add_filter("PNG", &["png"])
                    .add_filter("JPEG", &["jpg", "jpeg"])
                    .add_filter("BMP", &["bmp"])
                    .add_filter("TIFF", &["tiff", "tif"])
                    .add_filter("WebP", &["webp"])
                    .add_filter("All files", &["*"])
                    .save_file()
                {
                    self.save_file(&path);
                }
            }
            Command::Print => {
                self.show_print = true;
            }
            Command::Scan => {
                self.show_scan = true;
            }
            Command::Burn => {
                self.show_burn = true;
                if self.burn_sources.is_empty() {
                    self.burn_sources = self.loaded_path.iter().cloned().collect();
                }
            }
            Command::Exit => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Command::Undo => self.undo(ctx),
            Command::Redo => self.redo(ctx),
            Command::Crop => self.crop_selection(ctx),
            Command::ClearSelection => self.selection = None,
            Command::RotateClockwise => {
                self.transform(ctx, "Rotated 90° clockwise", |img| img.rotate90(true))
            }
            Command::RotateCounterClockwise => {
                self.transform(ctx, "Rotated 90° counter-clockwise", |img| {
                    img.rotate90(false)
                })
            }
            Command::FlipHorizontal => {
                self.transform(ctx, "Flipped horizontally", Image::flipped_horizontal)
            }
            Command::FlipVertical => {
                self.transform(ctx, "Flipped vertically", Image::flipped_vertical)
            }
            Command::Invert => self.transform(ctx, "Colors inverted", Image::inverted),
            Command::Grayscale => self.transform(ctx, "Converted to grayscale", Image::grayscale),
            Command::Adjustments => self.show_adjustments = true,
            Command::AutoContrast => {
                self.transform(ctx, "Automatic contrast applied", fv_effects::auto_contrast)
            }
            Command::Effect(effect) => {
                self.try_transform(ctx, "Image effect applied", move |img| {
                    fv_effects::apply(img, effect)
                })
            }
            Command::EightBfFilter => self.apply_8bf(ctx),
            Command::SwapColors(mode) => {
                self.transform(ctx, "Color channels swapped", move |img| {
                    fv_effects::swap_colors(img, mode)
                })
            }
            Command::PreviousPage => self.previous_page(ctx),
            Command::NextPage => self.next_page(ctx),
            Command::Previous => self.navigate_previous(ctx),
            Command::Next => self.navigate_next(ctx),
            Command::ZoomIn => {
                self.zoom.zoom_in_from(self.display_scale);
                self.status = format!("Zoom: {:.0}%", self.zoom.factor() * 100.0);
            }
            Command::ZoomOut => {
                self.zoom.zoom_out_from(self.display_scale);
                self.status = format!("Zoom: {:.0}%", self.zoom.factor() * 100.0);
            }
            Command::OriginalSize => {
                self.zoom.original();
                self.status = "Original size (100%)".to_owned();
            }
            Command::FitToWindow => {
                self.zoom.fit();
                self.status = "Fit to window".to_owned();
            }
            Command::ToggleFullscreen => {
                self.fullscreen = !self.fullscreen;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
            }
            Command::ToggleThumbnails => {
                self.thumbnails_visible = !self.thumbnails_visible;
                self.status = if self.thumbnails_visible {
                    "Thumbnails shown"
                } else {
                    "Thumbnails hidden"
                }
                .to_owned();
            }
            Command::ToggleSlideshow => {
                self.slideshow.toggle(Instant::now());
            }
            Command::ToggleAnimation => self.toggle_animation(),
            Command::About => self.show_about = true,
            Command::Ocr => self.run_ocr(),
            Command::TogglePaint => {
                self.paint_mode = !self.paint_mode;
                self.paint_start = None;
                self.paint_last = None;
                self.paint_text_position = None;
                self.status = if self.paint_mode {
                    "Paint mode: drag on the image; Escape exits paint mode".to_owned()
                } else {
                    "Paint mode closed".to_owned()
                };
            }
            Command::ApplyFilmLut => self.apply_film_lut(ctx),
            Command::ApplyIcc => self.apply_icc_profile(ctx),
            Command::PlayVideo => self.play_video(ctx),
            Command::ExportVideo => self.export_video(ctx),
            Command::OptimizePng => self.optimize_png(ctx),
            Command::FtpUpload => self.ftp_dialog = Some(FtpOperation::Upload),
            Command::FtpDownload => self.ftp_dialog = Some(FtpOperation::Download),
            Command::EmailImage => self.show_email = true,
            Command::IptcMetadata => self.open_iptc(),
        }
    }

    fn toggle_animation(&mut self) {
        if self.animation_capable {
            self.animation_playing = !self.animation_playing;
            if self.animation_playing {
                self.animation_deadline = Some(Instant::now() + self.animation_interval);
            }
        }
    }

    fn update(&mut self, ctx: &Context) {
        if self.fullscreen && self.fullscreen_exit {
            let exit = ctx.input(|input| {
                input.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::Key { .. } | egui::Event::PointerButton { .. }
                    )
                })
            });
            if exit {
                self.fullscreen = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            }
        }
        // Handle Escape key to exit paint mode
        if self.paint_mode && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.paint_mode = false;
            self.paint_start = None;
            self.paint_last = None;
            self.paint_text_position = None;
        }
        if ctx.input(|input| input.key_pressed(egui::Key::F9)) {
            self.run_ocr();
        }
        self.show_menu_bar(ctx);
        let now = Instant::now();
        if self.slideshow.poll(now) {
            let at_last = self
                .navigation
                .current_index()
                .is_some_and(|index| index + 1 >= self.navigation.len());
            if self.slideshow_close && at_last {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                self.navigate_next(ctx);
            }
        }
        if let Some(deadline) = self.slideshow.deadline() {
            ctx.request_repaint_after(deadline.saturating_duration_since(now));
        }
        self.show_error(ctx);
        self.show_status(ctx);
        if self.thumbnails_visible {
            self.show_thumbnails(ctx);
        }
        self.show_central(ctx);
        self.show_adjustments_dialog(ctx);
        self.show_burn_dialog(ctx);
        self.show_scan_dialog(ctx);
        self.show_print_dialog(ctx);
        self.show_iptc_dialog(ctx);
        self.show_email_dialog(ctx);
        self.show_ftp_dialog(ctx);
        // OCR is now handled as a one-shot action in execute()
        self.show_about(ctx);
        self.show_paint_toolbar(ctx);
        self.show_text_dialog(ctx);
        self.show_ocr_result_dialog(ctx);
        self.show_8bf_warning_dialog(ctx);
    }
}

impl Default for ViewerApp {
    fn default() -> Self {
        Self {
            navigation: Navigation::default(),
            image: None,
            texture: None,
            thumbnails: ThumbnailCache::new(),
            loaded_path: None,
            loaded_page: 0,
            loaded_file_bytes: None,
            modified: false,
            zoom: Zoom::default(),
            display_scale: 1.0,
            selection: None,
            selection_drag: None,
            last_image_rect: None,
            thumbnails_visible: false,
            slideshow: Slideshow::default(),
            animation_capable: false,
            animation_playing: false,
            animation_interval: Duration::from_millis(100),
            animation_deadline: None,
            slideshow_close: false,
            slide_times: Vec::new(),
            fullscreen: false,
            fullscreen_exit: false,
            show_about: false,
            show_ocr_result: false,
            ocr_result_text: String::new(),
            ocr_language: "eng".to_owned(),
            ocr_languages: None,
            show_adjustments: false,
            adjust_brightness: 0,
            adjust_contrast: 0,
            adjust_gamma: 1.0,
            film_intensity: 50,
            paint_mode: false,
            paint_tool: PaintTool::Brush,
            paint_color: [255, 0, 0, 255],
            paint_size: 5,
            paint_tolerance: 32,
            paint_start: None,
            paint_last: None,
            paint_text: String::new(),
            paint_text_position: None,
            paint_text_style: TextStyle::default(),
            ftp_dialog: None,
            ftp_url: String::new(),
            ftp_username: String::new(),
            ftp_password: String::new(),
            ftp_tls: false,
            show_email: false,
            email_server: String::new(),
            email_from: String::new(),
            email_to: String::new(),
            email_subject: String::new(),
            email_username: String::new(),
            email_password: String::new(),
            email_tls: false,
            show_iptc: false,
            iptc_caption: String::new(),
            iptc_author: String::new(),
            iptc_copyright: String::new(),
            iptc_keywords: String::new(),
            show_print: false,
            print_destination: String::new(),
            print_printers: None,
            print_enumeration_state: ScanEnumerationState::default(),
            print_enumeration_rx: None,
            show_scan: false,
            scan_destination: String::new(),
            scan_devices: None,
            scan_enumeration_state: ScanEnumerationState::default(),
            scan_enumeration_rx: None,
            show_burn: false,
            burn_destination: String::new(),
            burn_to_iso: true,
            burn_sources: Vec::new(),
            history: Vec::new(),
            history_index: 0,
            adjustment_original: None,
            error: None,
            status: String::new(),
            show_8bf_warning: false,
        }
    }
}

impl eframe::App for ViewerApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.update(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_with_solid_image() -> ViewerApp {
        ViewerApp {
            image: Some(Image::solid(1, 1, [100, 100, 100, 255]).unwrap()),
            ..Default::default()
        }
    }

    fn red(app: &ViewerApp) -> u8 {
        app.image.as_ref().unwrap().as_rgba()[0]
    }

    #[test]
    fn repeated_adjustments_use_the_original_image() {
        let ctx = Context::default();
        let mut app = app_with_solid_image();
        app.adjust_brightness = 10;
        app.apply_adjustments(&ctx);
        assert_eq!(red(&app), 110);

        app.adjust_brightness = 20;
        app.apply_adjustments(&ctx);
        assert_eq!(red(&app), 120);
    }

    #[test]
    fn reset_restores_the_original_image_and_controls() {
        let ctx = Context::default();
        let mut app = app_with_solid_image();
        app.adjust_brightness = 40;
        app.adjust_contrast = 25;
        app.adjust_gamma = 2.0;
        app.apply_adjustments(&ctx);
        assert_ne!(red(&app), 100);

        app.reset_adjustments(&ctx);
        assert_eq!(red(&app), 100);
        assert_eq!(app.adjust_brightness, 0);
        assert_eq!(app.adjust_contrast, 0);
        assert_eq!(app.adjust_gamma, 1.0);
        assert!(app.adjustment_original.is_none());
    }

    #[test]
    fn applying_text_updates_pixels_and_closes_the_editor() {
        let ctx = Context::default();
        let mut app = ViewerApp::default();
        let original = Image::solid(32, 32, [255, 255, 255, 255]).unwrap();
        app.image = Some(original.clone());
        app.paint_text_position = Some((2, 2));
        app.paint_text = "A".to_owned();
        app.paint_text_style = TextStyle {
            size: 24.0,
            color: [255, 0, 0, 255],
            ..Default::default()
        };

        app.apply_text(&ctx);

        assert_ne!(app.image.as_ref().unwrap(), &original);
        assert!(app.paint_text_position.is_none());
        assert!(app.paint_text.is_empty());
        assert_eq!(app.status, "Text applied");
        assert_eq!(app.history.len(), 1);
    }
}
