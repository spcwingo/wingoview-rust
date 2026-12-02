use crate::filter_factory::{filter_factory_enabled, filter_factory_status, filter_factory_status_message, is_filter_factory_available, show_filter_factory_warning, search_paths, PLUGIN_DLL_NAMES};
use crate::GuiOptions;
use crate::navigation::Navigation;
use crate::selection::{PixelSelection, ScreenSelection};
use crate::slideshow::Slideshow;
use crate::zoom::Zoom;
use eframe::egui::{
    self, ColorImage, Context, TextureHandle, TextureOptions,
};
use rfd::FileDialog;
use wv_core::{Image, LoadOptions, ResizeFilter};
use wv_filmsim;
use wv_lcms;
use wv_optipng;
use wv_paint::TextStyle;
use wv_scan;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
#[allow(dead_code)]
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
#[allow(dead_code)]
const THUMBNAIL_SIZE: f32 = 58.0;
#[allow(dead_code)]
const THUMBNAIL_ROW_HEIGHT: f32 = 70.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PaintTool {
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
            Self::FloodFill => "Flood fill",
            Self::ColorPicker => "Color picker",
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
    Effect(wv_effects::Effect),
    EightBfFilter,
    SwapColors(wv_effects::SwapColors),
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
    textures: HashMap<PathBuf, TextureHandle>,
    failed: HashSet<PathBuf>,
}

impl ThumbnailCache {
    fn new() -> Self {
        Self {
            textures: HashMap::new(),
            failed: HashSet::new(),
        }
    }

    fn get(&mut self, ctx: &Context, path: &Path) -> Option<&TextureHandle> {
        if !self.textures.contains_key(path) && !self.failed.contains(path) {
            let loaded = wv_host::load(path).and_then(|image| {
                image.resize_long(160, true, ResizeFilter::Triangle)
            });
            match loaded {
                Ok(image) => {
                    let color = ColorImage::from_rgba_unmultiplied(
                        [image.width() as usize, image.height() as usize],
                        image.as_rgba(),
                    );
                    let name = format!("thumbnail:{}", path.display());
                    self.textures.insert(
                        path.to_path_buf(),
                        ctx.load_texture(name, color, TextureOptions::LINEAR),
                    );
                }
                Err(_) => {
                    self.failed.insert(path.to_path_buf());
                }
            }
        }
        self.textures.get(path)
    }

    fn invalidate(&mut self, path: &Path) {
        self.textures.remove(path);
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
    show_scan: bool,
    scan_destination: String,
    show_burn: bool,
    burn_device: String,
    burn_simulate: bool,
    error: Option<String>,
    status: String,
    history: Vec<Image>,
    history_index: usize,
    adjustment_original: Option<Image>,
}

impl ViewerApp {
    pub fn new_with_options(
        cc: &eframe::CreationContext<'_>,
        initial_files: Vec<PathBuf>,
        options: GuiOptions,
    ) -> Self {
        let mut app = Self::default();
        app.navigation = Navigation::new(initial_files, None);
        app.thumbnails_visible = options.thumbnails;
        app.fullscreen = options.fullscreen;
        app.fullscreen_exit = options.fullscreen_exit;
        app.slideshow_close = options.slideshow_close;
        app.slide_times = options.slide_times;
        if options.slideshow {
            app.slideshow.toggle(Instant::now());
        }
        if let Some(first) = app.navigation.current_path().map(|p| p.to_path_buf()) {
            app.load_path(&cc.egui_ctx, first);
        }
        app
    }

    fn load_path(&mut self, ctx: &Context, path: PathBuf) {
        match wv_host::load(&path) {
            Ok(image) => {
                self.loaded_file_bytes = fs::metadata(&path).ok().map(|m| m.len());
                self.loaded_path = Some(path.clone());
                self.loaded_page = 0;
                self.modified = false;
                self.set_image(ctx, image);
                self.status = format!("Loaded {}", path.display());
                self.error = None;
                // Initialize history with the loaded image
                self.history.clear();
                self.history.push(self.image.as_ref().unwrap().clone());
                self.history_index = 0;
                self.configure_animation(&path);
                let interval = self
                    .navigation
                    .current_index()
                    .and_then(|index| self.slide_times.get(index).copied().flatten())
                    .unwrap_or(3_000);
                self.slideshow
                    .set_interval(Duration::from_millis(interval));
                self.slideshow.reset(Instant::now());
            }
            Err(error) => {
                self.error = Some(format!(
                    "Could not open '{}': {error}. Verify that the file exists and uses a supported image format, or choose File > Open to select another image.",
                    path.display()
                ));
                self.status = format!("Unable to open {}", path.display());
            }
        }
    }

    fn load_file(&mut self, ctx: &Context, path: &Path) {
        self.load_path(ctx, path.to_path_buf());
    }

    fn save_file(&mut self, path: &Path) {
        let Some(image) = &self.image else {
            self.error = Some("No image to save".to_owned());
            return;
        };
        match wv_host::save(path, image) {
            Ok(()) => {
                self.modified = false;
                self.loaded_path = Some(path.to_path_buf());
                self.status = format!("Saved {}", path.display());
                self.error = None;
            }
            Err(error) => {
                self.error = Some(format!("Could not save '{}': {error}", path.display()));
                self.status = format!("Unable to save {}", path.display());
            }
        }
    }

    fn set_image(&mut self, ctx: &Context, image: Image) {
        let color = ColorImage::from_rgba_unmultiplied(
            [image.width() as usize, image.height() as usize],
            image.as_rgba(),
        );
        if let Some(texture) = self.texture.as_mut() {
            texture.set(color, TextureOptions::LINEAR);
        } else {
            self.texture = Some(ctx.load_texture(
                "current-image",
                color,
                TextureOptions::LINEAR,
            ));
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
        operation: impl FnOnce(&Image) -> wv_core::Result<Image>,
    ) {
        let Some(image) = self.image.as_ref() else {
            self.error = Some("There is no image to edit. Open an image first.".to_owned());
            return;
        };
        match operation(image) {
            Ok(transformed) => {
                self.set_image(ctx, transformed);
                self.modified = true;
                self.status = format!("{description}; use File > Save As to keep the changes");
                self.error = None;
                self.push_history(ctx);
            }
            Err(error) => {
                self.error = Some(error.to_string());
                self.status = format!("{description} failed");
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
        let Some(selection) = self.selection else {
            self.error = Some("No selection to crop".to_owned());
            return;
        };
        let mut image = self.image.take().unwrap();
        let (x, y, w, h) = (selection.left, selection.top, selection.width(), selection.height());
        image = image.crop(x as i32, y as i32, w, h).expect("crop failed");
        self.set_image(ctx, image);
        self.modified = true;
        self.status = "Cropped selection".to_owned();
        self.push_history(ctx);
    }

    fn navigate_previous(&mut self, ctx: &Context) {
        if self.loaded_page == 0 {
            self.status = "Already at the first page".to_owned();
        } else {
            self.load_page(ctx, self.loaded_page - 1);
        }
    }

    fn navigate_next(&mut self, ctx: &Context) {
        let count = self.navigation.len();
        if self.loaded_page + 1 >= count {
            self.status = "Already at the last page".to_owned();
        } else {
            self.load_page(ctx, self.loaded_page + 1);
        }
    }

    fn load_page(&mut self, ctx: &Context, page: usize) {
        let Some(path) = self.loaded_path.clone() else { return };
        match wv_host::load_with_options(&path, &LoadOptions { page, ..LoadOptions::default() }) {
            Ok(image) => {
                self.set_image(ctx, image);
                self.loaded_page = page;
                self.status = format!("Page {} of {}", page + 1, self.navigation.len());
            }
            Err(error) => {
                self.error = Some(error.to_string());
                self.status = format!("Could not load page {}", page + 1);
            }
        }
    }

    fn toggle_animation(&mut self) {
        if !self.animation_capable {
            self.status = "No animation available for this image".to_owned();
            return;
        }
        self.animation_playing = !self.animation_playing;
        self.animation_deadline = self
            .animation_playing
            .then(|| Instant::now() + self.animation_interval);
        self.status = if self.animation_playing {
            "Frame animation enabled".to_owned()
        } else {
            "Frame animation paused".to_owned()
        };
    }

    fn configure_animation(&mut self, path: &Path) {
        match wv_document::frame_delay(path, self.loaded_page) {
            Ok(delay) => {
                self.animation_interval = delay.unwrap_or(Duration::from_millis(100));
                self.animation_capable = delay.is_some()
                    && wv_document::page_count(path).is_ok_and(|count| count > 1);
                self.animation_playing = self.animation_capable;
                self.animation_deadline = self
                    .animation_playing
                    .then(|| Instant::now() + self.animation_interval);
            }
            Err(error) => {
                self.animation_capable = false;
                self.animation_playing = false;
                self.animation_deadline = None;
                self.error = Some(error.to_string());
            }
        }
    }

    fn poll_animation(&mut self, ctx: &Context) {
        if !self.animation_playing {
            return;
        }
        let now = Instant::now();
        if self.animation_deadline.is_some_and(|deadline| now >= deadline) {
            let Some(path) = self.loaded_path.clone() else {
                self.animation_playing = false;
                self.animation_deadline = None;
                return;
            };
            match wv_document::page_count(&path) {
                Ok(count) if count > 0 => {
                    let next = (self.loaded_page + 1) % count;
                    self.load_page(ctx, next);
                }
                _ => {
                    self.animation_playing = false;
                    self.animation_deadline = None;
                    self.status = "Could not determine animation frame count".to_owned();
                }
            }
        }
        if self.animation_playing
            && let Some(deadline) = self.animation_deadline
        {
            ctx.request_repaint_after(deadline.saturating_duration_since(now));
        }
    }

    fn previous_page(&mut self, ctx: &Context) {
        if self.loaded_page == 0 {
            self.status = "Already at the first page".to_owned();
        } else {
            self.load_page(ctx, self.loaded_page - 1);
        }
    }

    fn next_page(&mut self, ctx: &Context) {
        let count = self.navigation.len();
        if self.loaded_page + 1 >= count {
            self.status = "Already at the last page".to_owned();
        } else {
            self.load_page(ctx, self.loaded_page + 1);
        }
    }

    fn show_adjustments_dialog(&mut self, ctx: &Context) {
        if !self.show_adjustments {
            return;
        }
        let mut open = self.show_adjustments;
        let mut apply = false;
        let mut reset = false;
        let mut cancel = false;
        
        // Store the original image when dialog opens
        if self.adjustment_original.is_none() {
            self.adjustment_original = self.image.clone();
        }
        
        egui::Window::new("Brightness / Contrast / Gamma")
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
                    ui.add(egui::Slider::new(&mut self.adjust_contrast, -100..=100));
                });
                ui.horizontal(|ui| {
                    ui.label("Gamma");
                    ui.add(egui::Slider::new(&mut self.adjust_gamma, 0.1..=5.0).step_by(0.01));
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
        if !apply {
            if cancel {
                // Restore original on cancel
                if let Some(original) = self.adjustment_original.take() {
                    self.set_image(ctx, original);
                }
            }
            return;
        }
        if reset {
            self.adjust_brightness = 0;
            self.adjust_contrast = 0;
            self.adjust_gamma = 1.0;
            // Reset to original
            if let Some(original) = self.adjustment_original.take() {
                self.set_image(ctx, original);
            }
            return;
        }
        self.show_adjustments = false;
        let original = self.adjustment_original.take().unwrap();
        let brightness = self.adjust_brightness;
        let contrast = self.adjust_contrast;
        let gamma = self.adjust_gamma;
        self.try_transform(ctx, "Brightness/Contrast/Gamma applied", |_image| {
            let mut img = original.clone();
            if brightness != 0 {
                img = wv_effects::brightness(&img, brightness);
            }
            if contrast != 0 {
                img = wv_effects::contrast(&img, contrast)?;
            }
            if (gamma - 1.0).abs() > f64::EPSILON {
                img = wv_effects::gamma(&img, gamma)?;
            }
            Ok(img)
        });
    }

    fn show_effects_menu(&mut self, ui: &mut egui::Ui, has_image: bool) -> Option<Command> {
        let mut action = None;
        ui.menu_button("Effects", |ui| {
            for (label, effect) in [
                ("Blur", wv_effects::Effect::Blur { radius: 1 }),
                ("Gaussian Blur", wv_effects::Effect::GaussianBlur { sigma: 3.0 }),
                ("Sharpen", wv_effects::Effect::Sharpen { amount: 50 }),
                ("Median", wv_effects::Effect::Median { radius: 1 }),
                ("Pixelize", wv_effects::Effect::Pixelize { block: 4 }),
                ("Sepia", wv_effects::Effect::Sepia),
                ("Edge Detection", wv_effects::Effect::EdgeDetection),
                ("Emboss", wv_effects::Effect::Emboss),
                (
                    "Oil Paint",
                    wv_effects::Effect::OilPaint {
                        radius: 2,
                        levels: 16,
                    },
                ),
                (
                    "Red-eye Reduction",
                    wv_effects::Effect::RedEyeReduction { strength: 50 },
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
                    if crate::filter_factory::show_filter_factory_warning(ui) {
                        action = Some(Command::EightBfFilter);
                    }
                } else {
                    action = Some(Command::EightBfFilter);
                }
                ui.close();
            }
        });
        action
    }

    fn show_swap_colors_menu(&mut self, ui: &mut egui::Ui, has_image: bool) {
        ui.menu_button("Swap Colors", |ui| {
            for (label, mode) in [
                ("RGB → RBG", wv_effects::SwapColors::Rbg),
                ("RGB → BGR", wv_effects::SwapColors::Bgr),
                ("RGB → BRG", wv_effects::SwapColors::Brg),
                ("RGB → GRB", wv_effects::SwapColors::Grb),
                ("RGB → GBR", wv_effects::SwapColors::Gbr),
            ] {
                if ui
                    .add_enabled(has_image, egui::Button::new(label))
                    .clicked()
                {
                    self.execute(ui.ctx(), Command::SwapColors(mode));
                    ui.close();
                }
            }
        });
    }

    fn show_central(&mut self, ctx: &Context) {
        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some(texture) = &self.texture {
                let image_size = texture.size_vec2();
                let available = ui.available_size();
                let scale = (available.x / image_size.x)
                    .min(available.y / image_size.y)
                    .min(1.0);
                let scaled = image_size * scale * self.zoom.factor();
                let (rect, response) = ui.allocate_at_least(scaled, egui::Sense::drag());
                let image_rect = egui::Rect::from_min_size(
                    rect.min + (rect.size() - scaled) * 0.5,
                    scaled,
                );
                ui.put(image_rect, egui::Image::new(texture).fit_to_exact_size(scaled));
                
                // Handle paint/selection input
                if self.paint_mode || self.selection_drag.is_some() || response.dragged() {
                    self.handle_paint_input(ctx, &response);
                }
                // Handle selection drag
                if response.dragged_by(egui::PointerButton::Primary) && !self.paint_mode {
                    self.start_selection(response.interact_pointer_pos());
                }
                if self.selection_drag.is_some() && !response.dragged() {
                    self.selection_drag = None;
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
            .show(ctx, |ui| {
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
                                ui.selectable_value(
                                    &mut self.paint_tool,
                                    tool,
                                    tool.label(),
                                );
                            }
                        });
                    ui.separator();
                    ui.label("Size:");
                    ui.add(egui::Slider::new(&mut self.paint_size, 1..=100));
                    ui.separator();
                    ui.label("Color:");
                    let mut color32 = egui::Color32::from_rgba_unmultiplied(self.paint_color[0], self.paint_color[1], self.paint_color[2], self.paint_color[3]);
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
                    }
                });
            });
    }

    fn show_text_dialog(&mut self, _ctx: &Context) {
        if self.paint_text.is_empty() {
            return;
        }
        // Text dialog implementation
    }

    fn handle_paint_input(&mut self, _ctx: &Context, response: &egui::Response) {
        if self.paint_mode {
            if let Some(pos) = response.interact_pointer_pos() {
                let image_pos = self.screen_to_image_coords(pos);
                if let Some(start) = self.paint_start {
                    self.paint_last = Some(image_pos);
                    self.apply_paint_stroke(_ctx, start, image_pos);
                    self.paint_start = Some(image_pos);
                } else {
                    self.paint_start = Some(image_pos);
                }
            }
        } else if self.selection_drag.is_some() {
            // Call screen_to_image_coords BEFORE mutable borrow on drag
            if let Some(pos) = response.interact_pointer_pos() {
                let image_pos = self.screen_to_image_coords(pos);
                if let Some(drag) = &mut self.selection_drag {
                    drag.current = egui::Pos2::new(image_pos.0 as f32, image_pos.1 as f32);
                    let image_opt = self.image.as_ref().cloned();
                    if let Some(image) = image_opt {
                        if let Some(sel) = PixelSelection::from_screen(
                            drag.start,
                            drag.current,
                            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(800.0, 600.0)),
                            image.width(),
                            image.height(),
                        ) {
                            self.selection = Some(sel);
                        }
                    }
                }
            }
        }
    }
    fn start_selection(&mut self, pos: Option<egui::Pos2>) {
        if let Some(pos) = pos {
            let image_pos = self.screen_to_image_coords(pos);
            let image_pos_f32 = egui::Pos2::new(image_pos.0 as f32, image_pos.1 as f32);
            self.selection_drag = Some(ScreenSelection {
                start: image_pos_f32,
                current: image_pos_f32,
            });
        }
    }
    
    
    fn screen_to_image_coords(&self, screen_pos: egui::Pos2) -> (i32, i32) {
        if let Some(texture) = &self.texture {
            let image_size = texture.size_vec2();
            // Approximate available space - in practice this should come from the actual UI layout
            let available = egui::Vec2::new(800.0, 600.0);
            let scale = (available.x / image_size.x).min(available.y / image_size.y).min(1.0);
            let scaled = image_size * scale * self.zoom.factor();
            let rect = egui::Rect::from_min_size(
                egui::Pos2::new(0.0, 0.0) + (available - scaled) * 0.5,
                scaled,
            );
            if rect.contains(screen_pos) {
                let rel = screen_pos - rect.min;
                return ((rel.x / scaled.x * image_size.x) as i32, (rel.y / scaled.y * image_size.y) as i32);
            }
        }
        (0, 0)
    }
    
    fn apply_paint_stroke(&mut self, ctx: &Context, start: (i32, i32), end: (i32, i32)) {
        // TODO: Implement actual paint stroke
    }
    
    fn show_thumbnails(&mut self, _ctx: &Context) {
    }

    fn show_burn_dialog(&mut self, ctx: &Context) {
        if !self.show_burn {
            return;
        }
        
        // Detect optical drives
        let devices = Self::detect_optical_drives();
        
        egui::Window::new("Burn ISO")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Source: (select images to burn)");
                });
                ui.horizontal(|ui| {
                    ui.label("Output:");
                    if devices.is_empty() {
                        ui.label("(no optical drives found)");
                        ui.text_edit_singleline(&mut self.burn_device);
                    } else {
                        egui::ComboBox::from_id_salt("burn_device")
                            .selected_text(&self.burn_device)
                            .show_ui(ui, |ui| {
                                for device in &devices {
                                    ui.selectable_value(
                                        &mut self.burn_device,
                                        device.clone(),
                                        device.as_str(),
                                    );
                                }
                                // Also allow manual entry for ISO file paths
                                ui.text_edit_singleline(&mut self.burn_device);
                            });
                    }
                });
                ui.checkbox(&mut self.burn_simulate, "Burn to ISO image file instead of device");
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Burn").clicked() {
                        // TODO: Implement actual burning
                        self.status = "Burn not yet implemented".to_owned();
                        self.show_burn = false;
                    }
                    if ui.button("Cancel").clicked() {
                        self.show_burn = false;
                    }
                });
            });
    }

    /// Detect optical drives on the system
    fn detect_optical_drives() -> Vec<String> {
        let mut drives = Vec::new();
        
        #[cfg(target_os = "linux")]
        {
            // Check /proc/sys/dev/cdrom/info
            if let Ok(content) = std::fs::read_to_string("/proc/sys/dev/cdrom/info") {
                for line in content.lines() {
                    if line.starts_with("drive name:") {
                        let parts: Vec<&str> = line.split(':').collect();
                        if parts.len() > 1 {
                            for drive in parts[1].split_whitespace() {
                                drives.push(format!("/dev/{}", drive));
                            }
                        }
                    }
                }
            }
            
            // Also check /dev for cdrom/dvd devices
            if let Ok(entries) = std::fs::read_dir("/dev") {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.starts_with("cdrom") || name.starts_with("dvd") || name.starts_with("sr") {
                        let path = format!("/dev/{}", name);
                        if !drives.contains(&path) {
                            drives.push(path);
                        }
                    }
                }
            }
        }
        
        #[cfg(target_os = "windows")]
        {
            // On Windows, check for CD/DVD drives using WMI or drive letters
            // For simplicity, we'll check common drive letters
            for letter in 'D'..='Z' {
                let path = format!("{}:\\", letter);
                if std::path::Path::new(&path).exists() {
                    // Check if it's a CD/DVD drive using GetDriveType would be better
                    // For now, just include it as a potential target
                    drives.push(path);
                }
            }
        }
        
        #[cfg(target_os = "macos")]
        {
            // On macOS, check /dev for disk devices
            if let Ok(entries) = std::fs::read_dir("/dev") {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.starts_with("disk") && name.len() > 4 {
                        let path = format!("/dev/{}", name);
                        if !drives.contains(&path) {
                            drives.push(path);
                        }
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
        // Get available SANE devices
        let devices = match wv_scan::list_devices() {
            Ok(d) => d,
            Err(e) => {
                self.error = Some(format!("Failed to enumerate scanners: {e}"));
                self.show_scan = false;
                return;
            }
        };
        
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
                            .selected_text(&self.scan_destination)
                            .show_ui(ui, |ui| {
                                for device in &devices {
                                    ui.selectable_value(
                                        &mut self.scan_destination,
                                        device.description.clone(),
                                        &device.description,
                                    );
                                }
                            });
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button("Scan").clicked() {
                        // TODO: Implement actual scanning
                        self.status = "Scan not yet implemented".to_owned();
                        self.show_scan = false;
                    }
                    if ui.button("Cancel").clicked() {
                        self.show_scan = false;
                    }
                });
            });
    }

    fn show_print_dialog(&mut self, ctx: &Context) {
        if !self.show_print {
            return;
        }
        egui::Window::new("Print")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Printer (CUPS):");
                    ui.text_edit_singleline(&mut self.print_destination);
                });
                ui.horizontal(|ui| {
                    if ui.button("Print").clicked() {
                        // TODO: Implement actual printing
                        self.status = "Print not yet implemented".to_owned();
                        self.show_print = false;
                    }
                    if ui.button("Cancel").clicked() {
                        self.show_print = false;
                    }
                });
            });
    }





    fn show_email_dialog(&mut self, _ctx: &Context) {
        // Email dialog implementation
    }

    fn show_ftp_dialog(&mut self, _ctx: &Context) {
        // FTP dialog implementation
    }

    fn show_ocr(&mut self, _ctx: &Context) {
        // OCR implementation
    }

    fn show_about(&mut self, ctx: &Context) {
        if !self.show_about {
            return;
        }
        let mut open = self.show_about;
        egui::Window::new("About WingoView")
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label("WingoView");
                ui.label("A fast image viewer written in Rust.");
                ui.separator();
                if ui.button("Close").clicked() {
                    self.show_about = false;
                }
            });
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

    fn apply_8bf(&mut self, ctx: &Context) {
        if !is_filter_factory_available() {
            self.error = Some(filter_factory_status_message());
            return;
        }
        let Some(image) = &self.image else {
            self.error = Some("No image loaded".to_owned());
            return;
        };
        let Some(loaded_path) = &self.loaded_path else {
            self.error = Some("No source file path".to_owned());
            return;
        };

        // Save current image as BMP to temp file
        let temp_dir = std::env::temp_dir();
        let input_bmp = temp_dir.join("wingoview-8bf-input.bmp");
        let output_bmp = temp_dir.join("wingoview-8bf-output.bmp");
        
        let bmp_image = match wv_8bf::BmpImage::from_rgba(
            image.width() as u32,
            image.height() as u32,
            image.as_rgba().to_vec(),
        ) {
            Ok(bmp) => bmp,
            Err(e) => {
                self.error = Some(format!("Failed to create BMP: {e}"));
                return;
            }
        };
        
        if let Err(e) = wv_8bf::write_bmp(&input_bmp, &bmp_image) {
            self.error = Some(format!("Failed to write temp BMP: {e}"));
            return;
        }

        // Find host and filter
        let status = filter_factory_status();
        let host_path = match status {
            crate::filter_factory::FilterFactoryStatus::Available => {
                // Find pspiHost.dll
                let paths = crate::filter_factory::search_paths();
                paths.iter()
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
                paths.iter()
                    .filter_map(|p| {
                        for name in crate::filter_factory::PLUGIN_DLL_NAMES {
                            let filter = p.join(name);
                            if filter.exists() { return Some(filter); }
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
                self.error = Some("PLUGIN.dll not found".to_owned());
                return;
            }
        };

        // Run 8BF filter
        let result = wv_8bf::apply_filter(&host_path, &filter_path, &input_bmp, &output_bmp);
        
        let _ = std::fs::remove_file(&input_bmp);
        let _ = std::fs::remove_file(&output_bmp);
        
        match result {
            Ok(()) => {
                // Reload the filtered image
                if let Ok(new_image) = wv_host::load(&output_bmp) {
                    self.set_image(ctx, new_image);
                    self.modified = true;
                    self.status = "8BF filter applied".to_owned();
                    self.error = None;
                    self.push_history(ctx);
                } else {
                    self.error = Some("Failed to reload filtered image".to_owned());
                }
            }
            Err(e) => {
                self.error = Some(format!("8BF filter failed: {e}"));
            }
        }
        ctx.request_repaint();
    }

    fn apply_film_lut(&mut self, ctx: &Context) {
        let Some(loaded_path) = &self.loaded_path else {
            self.error = Some("No image loaded".to_owned());
            return;
        };
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Cube LUT", &["cube"])
            .add_filter("All files", &["*"])
            .pick_file()
        {
            if let Ok(lut) = wv_filmsim::load_cube(&path) {
                self.try_transform(ctx, "Film LUT applied", |img| {
                    wv_filmsim::apply_lut(img, &lut, 1.0)
                });
            } else {
                self.error = Some("Failed to load .cube LUT file".to_owned());
            }
        }
    }

    fn apply_icc_profile(&mut self, ctx: &Context) {
        let Some(loaded_path) = &self.loaded_path else {
            self.error = Some("No image loaded".to_owned());
            return;
        };
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("ICC Profile", &["icc", "icm"])
            .add_filter("All files", &["*"])
            .pick_file()
        {
            self.try_transform(ctx, "ICC Profile applied", |img| {
                wv_lcms::transform_image(img, &path)
            });
        }
    }

    fn optimize_png(&mut self, ctx: &Context) {
        let Some(image) = &self.image else {
            self.error = Some("No image to optimize".to_owned());
            return;
        };
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("PNG", &["png"])
            .add_filter("All files", &["*"])
            .save_file()
        {
            match wv_optipng::optimize_to_file(image, &path) {
                Ok(()) => {
                    self.status = format!("Optimized PNG saved to {}", path.display());
                    self.error = None;
                }
                Err(e) => {
                    self.error = Some(format!("Optimize PNG failed: {e}"));
                }
            }
        }
    }

    fn open_iptc(&mut self) {
        let Some(path) = self.loaded_path.as_ref() else {
            self.status = "Open a JPEG before editing IPTC metadata".to_owned();
            return;
        };
        match wv_metadata::iptc::read(path) {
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
                    ui.add(egui::TextEdit::singleline(&mut self.iptc_keywords).desired_width(360.0));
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
        let metadata = wv_metadata::iptc::IptcMetadata {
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
        let Some(path) = self.loaded_path.as_ref() else { return };
        match wv_metadata::iptc::write(path, &metadata) {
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

    fn execute(&mut self, ctx: &Context, command: Command) {
        match command {
            Command::Open => {
                if let Some(path) = FileDialog::new()
                    .add_filter("Images", &["avif", "bmp", "gif", "jpeg", "jpg", "png", "tiff", "tif", "webp", "jxl", "jp2", "j2k", "dcm", "djv", "djvu", "dds", "exr", "flif", "hdr", "ico", "pcx", "qoi", "tga", "svg", "wbmp", "xcf", "pdf", "mng", "wsq"])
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
            }
            Command::Exit => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Command::Undo => self.undo(ctx),
            Command::Redo => self.redo(ctx),
            Command::Crop => self.crop_selection(ctx),
            Command::ClearSelection => self.selection = None,
            Command::RotateClockwise => self.transform(ctx, "Rotated 90° clockwise", |img| img.rotate90(true)),
            Command::RotateCounterClockwise => self.transform(ctx, "Rotated 90° counter-clockwise", |img| img.rotate90(false)),
            Command::FlipHorizontal => self.transform(ctx, "Flipped horizontally", Image::flipped_horizontal),
            Command::FlipVertical => self.transform(ctx, "Flipped vertically", Image::flipped_vertical),
            Command::Invert => self.transform(ctx, "Colors inverted", Image::inverted),
            Command::Grayscale => self.transform(ctx, "Converted to grayscale", Image::grayscale),
            Command::Adjustments => self.show_adjustments = true,
            Command::AutoContrast => self.transform(ctx, "Automatic contrast applied", wv_effects::auto_contrast),
            Command::Effect(effect) => self.try_transform(ctx, "Image effect applied", move |img| wv_effects::apply(img, effect)),
            Command::EightBfFilter => self.apply_8bf(ctx),
            Command::SwapColors(mode) => self.transform(ctx, "Color channels swapped", move |img| wv_effects::swap_colors(img, mode)),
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
            Command::Ocr => { /* OCR */ }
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
            Command::PlayVideo => { /* Video */ }
            Command::ExportVideo => { /* Export video */ }
            Command::FtpUpload => self.ftp_dialog = Some(FtpOperation::Upload),
            Command::FtpDownload => self.ftp_dialog = Some(FtpOperation::Download),
            Command::EmailImage => self.show_email = true,
            Command::IptcMetadata => self.open_iptc(),
            Command::OptimizePng => self.optimize_png(ctx),
        }
    }
    fn show_menu_bar(&mut self, ctx: &Context) {
        egui::TopBottomPanel::top("menu_bar").show(ctx, |ui| {
            egui::menu::bar(ui, |ui| {
                let has_image = self.image.is_some();
                
                // File menu
                ui.menu_button("File", |ui| {
                    if ui.button("Open...").clicked() {
                        self.execute(ctx, Command::Open);
                        ui.close_menu();
                    }
                    if ui.button("Save As...").clicked() {
                        self.execute(ctx, Command::SaveAs);
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("Print...").clicked() {
                        self.execute(ctx, Command::Print);
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("Scan...").clicked() {
                        self.execute(ctx, Command::Scan);
                        ui.close_menu();
                    }
                    if ui.button("Burn...").clicked() {
                        self.execute(ctx, Command::Burn);
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("Exit").clicked() {
                        self.execute(ctx, Command::Exit);
                        ui.close_menu();
                    }
                });

                // Edit menu
                ui.menu_button("Edit", |ui| {
                    if ui.add_enabled(has_image, egui::Button::new("Undo")).clicked() {
                        self.execute(ctx, Command::Undo);
                        ui.close_menu();
                    }
                    if ui.add_enabled(has_image, egui::Button::new("Redo")).clicked() {
                        self.execute(ctx, Command::Redo);
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.add_enabled(has_image, egui::Button::new("Crop")).clicked() {
                        self.execute(ctx, Command::Crop);
                        ui.close_menu();
                    }
                    if ui.add_enabled(has_image, egui::Button::new("Clear Selection")).clicked() {
                        self.execute(ctx, Command::ClearSelection);
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.add_enabled(has_image, egui::Button::new("Rotate Clockwise")).clicked() {
                        self.execute(ctx, Command::RotateClockwise);
                        ui.close_menu();
                    }
                    if ui.add_enabled(has_image, egui::Button::new("Rotate Counter-Clockwise")).clicked() {
                        self.execute(ctx, Command::RotateCounterClockwise);
                        ui.close_menu();
                    }
                    if ui.add_enabled(has_image, egui::Button::new("Flip Horizontal")).clicked() {
                        self.execute(ctx, Command::FlipHorizontal);
                        ui.close_menu();
                    }
                    if ui.add_enabled(has_image, egui::Button::new("Flip Vertical")).clicked() {
                        self.execute(ctx, Command::FlipVertical);
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.add_enabled(has_image, egui::Button::new("Invert Colors")).clicked() {
                        self.execute(ctx, Command::Invert);
                        ui.close_menu();
                    }
                    if ui.add_enabled(has_image, egui::Button::new("Grayscale")).clicked() {
                        self.execute(ctx, Command::Grayscale);
                        ui.close_menu();
                    }
                });

                // View menu
                ui.menu_button("View", |ui| {
                    if ui.add_enabled(has_image, egui::Button::new("Zoom In")).clicked() {
                        self.execute(ctx, Command::ZoomIn);
                        ui.close_menu();
                    }
                    if ui.add_enabled(has_image, egui::Button::new("Zoom Out")).clicked() {
                        self.execute(ctx, Command::ZoomOut);
                        ui.close_menu();
                    }
                    if ui.add_enabled(has_image, egui::Button::new("Original Size")).clicked() {
                        self.execute(ctx, Command::OriginalSize);
                        ui.close_menu();
                    }
                    if ui.add_enabled(has_image, egui::Button::new("Fit to Window")).clicked() {
                        self.execute(ctx, Command::FitToWindow);
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("Fullscreen").clicked() {
                        self.execute(ctx, Command::ToggleFullscreen);
                        ui.close_menu();
                    }
                    if ui.button("Thumbnails").clicked() {
                        self.execute(ctx, Command::ToggleThumbnails);
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.add_enabled(has_image, egui::Button::new("Previous")).clicked() {
                        self.execute(ctx, Command::Previous);
                        ui.close_menu();
                    }
                    if ui.add_enabled(has_image, egui::Button::new("Next")).clicked() {
                        self.execute(ctx, Command::Next);
                        ui.close_menu();
                    }
                    if ui.add_enabled(has_image, egui::Button::new("Previous Page")).clicked() {
                        self.execute(ctx, Command::PreviousPage);
                        ui.close_menu();
                    }
                    if ui.add_enabled(has_image, egui::Button::new("Next Page")).clicked() {
                        self.execute(ctx, Command::NextPage);
                        ui.close_menu();
                    }
                });

                // Image menu
                ui.menu_button("Image", |ui| {
                    if ui.add_enabled(has_image, egui::Button::new("Adjustments...")).clicked() {
                        self.execute(ctx, Command::Adjustments);
                        ui.close_menu();
                    }
                    if ui.add_enabled(has_image, egui::Button::new("Auto Contrast")).clicked() {
                        self.execute(ctx, Command::AutoContrast);
                        ui.close_menu();
                    }
                    if let Some(cmd) = self.show_effects_menu(ui, has_image) {
                        self.execute(ctx, cmd);
                    }
                    ui.separator();
                    self.show_swap_colors_menu(ui, has_image);
                    if ui.add_enabled(has_image, egui::Button::new("Photoshop 8BF Filter...")).clicked() {
                        if !crate::filter_factory::is_filter_factory_available() {
                            if crate::filter_factory::show_filter_factory_warning(ui) {
                                self.execute(ctx, Command::EightBfFilter);
                            }
                        } else {
                            self.execute(ctx, Command::EightBfFilter);
                        }
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.add_enabled(has_image, egui::Button::new("Apply Film LUT...")).clicked() {
                        self.execute(ctx, Command::ApplyFilmLut);
                        ui.close_menu();
                    }
                    if ui.add_enabled(has_image, egui::Button::new("Apply ICC Profile...")).clicked() {
                        self.execute(ctx, Command::ApplyIcc);
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.add_enabled(has_image, egui::Button::new("Optimize PNG...")).clicked() {
                        self.execute(ctx, Command::OptimizePng);
                        ui.close_menu();
                    }
                });

                // Options menu
                ui.menu_button("Options", |ui| {
                    if ui.button("Paint Mode").clicked() {
                        self.execute(ctx, Command::TogglePaint);
                        ui.close_menu();
                    }
                    if ui.button("Slideshow").clicked() {
                        self.execute(ctx, Command::ToggleSlideshow);
                        ui.close_menu();
                    }
                    if ui.button("OCR (F9)").clicked() {
                        self.execute(ctx, Command::Ocr);
                        ui.close_menu();
                    }
                    if ui.button("FTP Upload...").clicked() {
                        self.execute(ctx, Command::FtpUpload);
                        ui.close_menu();
                    }
                    if ui.button("FTP Download...").clicked() {
                        self.execute(ctx, Command::FtpDownload);
                        ui.close_menu();
                    }
                    if ui.button("Email Image...").clicked() {
                        self.execute(ctx, Command::EmailImage);
                        ui.close_menu();
                    }
                    if ui.button("IPTC Metadata...").clicked() {
                        self.execute(ctx, Command::IptcMetadata);
                        ui.close_menu();
                    }
                });

                // Help menu
                ui.menu_button("Help", |ui| {
                    if ui.button("About WingoView").clicked() {
                        self.execute(ctx, Command::About);
                        ui.close_menu();
                    }
                });
            });
        });
    }


    fn update(&mut self, ctx: &Context) {
        self.show_menu_bar(ctx);
        self.poll_animation(ctx);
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
        self.show_ocr(ctx);
        self.show_about(ctx);
        self.show_paint_toolbar(ctx);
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
            show_scan: false,
            scan_destination: String::new(),
            show_burn: false,
            burn_device: String::new(),
            burn_simulate: false,
            history: Vec::new(),
            history_index: 0,
            adjustment_original: None,
            error: None,
            status: String::new(),
        }
    }
}

impl eframe::App for ViewerApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.update(ctx);
    }
}
