use fv_core::{Error, Image, LoadOptions, ResizeFilter, Result, SaveOptions};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Dimension {
    Pixels(u32),
    Percent(f64),
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Resize {
    width: Dimension,
    height: Dimension,
    long_side: bool,
    short_side: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Operation {
    Crop(i32, i32, u32, u32, u8),
    Resize(Resize),
    Rotate(bool),
    HorizontalFlip,
    VerticalFlip,
    Invert,
    Grayscale,
    Brightness(i16),
    Contrast(i16),
    Gamma(f64),
    Sharpen(u8),
    Effect(u8, i32, i32),
    SwapBlackWhite,
    ReplaceColor([u8; 3], [u8; 3], u8, u8),
    SetDpi(u32, u32),
    Convert(PathBuf),
    Info(PathBuf, InfoMode),
    Panorama(bool, Vec<PathBuf>),
    ContactSheet(Vec<PathBuf>),
    MultiTiff(PathBuf, Vec<PathBuf>),
    MultiPdf(PathBuf, Vec<PathBuf>),
    Extract(PathBuf, String),
    Append(PathBuf),
    JpegRotate(fv_jpeg::JpegOptions),
    Capture(fv_capture::CaptureMode),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InfoMode {
    Normal,
    Full,
    Short,
}

#[derive(Debug)]
struct Program {
    inputs: Vec<PathBuf>,
    operations: Vec<Operation>,
    aspect_ratio: bool,
    resample: bool,
    make_copy: bool,
    page: usize,
    save: SaveOptions,
    gui: bool,
    gui_options: fv_gui::GuiOptions,
}

impl Default for Program {
    fn default() -> Self {
        Self {
            inputs: Vec::new(),
            operations: Vec::new(),
            aspect_ratio: false,
            resample: false,
            make_copy: false,
            page: 0,
            save: SaveOptions::default(),
            gui: true,
            gui_options: fv_gui::GuiOptions::default(),
        }
    }
}

impl Program {
    fn has_headless_action(&self) -> bool {
        self.operations.iter().any(|operation| {
            matches!(
                operation,
                Operation::Convert(_)
                    | Operation::Info(_, _)
                    | Operation::Panorama(_, _)
                    | Operation::ContactSheet(_)
                    | Operation::MultiTiff(_, _)
                    | Operation::MultiPdf(_, _)
                    | Operation::Extract(_, _)
                    | Operation::Append(_)
                    | Operation::JpegRotate(_)
                    | Operation::Capture(_)
            )
        })
    }

    fn filter(&self) -> ResizeFilter {
        if self.resample {
            ResizeFilter::Lanczos3
        } else {
            ResizeFilter::Nearest
        }
    }
}

const USAGE: &str = concat!(
    "FreeView ",
    env!("CARGO_PKG_VERSION"),
    "\n\n",
    "Usage:\n",
    "  freeview [IMAGE ...] [OPTIONS]\n",
    "  freeview INPUT /convert=OUTPUT [TRANSFORMS]\n",
    "  freeview /slideshow=LIST|DIRECTORY\n\n",
    "Common options:\n",
    "  --help, -h, /help, /?       Show this help and exit\n",
    "  --version, -V, /version     Show the version and exit\n",
    "  /convert=PATH               Convert input images without opening the GUI\n",
    "  /info=PATH                  Write image metadata without opening the GUI\n",
    "  /fullinfo, /shortinfo       Select detailed or brief metadata output\n",
    "  /resize=(WIDTH,HEIGHT)      Resize by pixels; append p for percentages\n",
    "  /aspectratio                Preserve aspect ratio when resizing\n",
    "  /resample                   Use Lanczos3 resampling\n",
    "  /slideshow=PATH             Play a directory, image pattern, or .txt/.lst file\n",
    "  /closeslideshow             Exit after the last slideshow image\n",
    "  /fs                         Start in fullscreen mode\n",
    "  /thumbs                     Show thumbnails\n",
    "  /cmdexit                    Do not open the GUI after command processing\n",
    "  /silent                     Suppress error messages\n"
);

pub fn run(arguments: Vec<OsString>) -> Result<()> {
    if arguments
        .iter()
        .any(|argument| matches!(argument.to_str(), Some("--help" | "-h" | "/help" | "/?")))
    {
        print!("{USAGE}");
        return Ok(());
    }
    if arguments
        .iter()
        .any(|argument| matches!(argument.to_str(), Some("--version" | "-V" | "/version")))
    {
        println!("FreeView {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let program = parse(arguments)?;
    if program.has_headless_action() {
        execute(&program)
    } else if !program.gui {
        Ok(())
    } else if program.operations.is_empty() {
        fv_gui::run_with_options(program.inputs, program.gui_options)
            .map_err(|error| Error::Unsupported(error.to_string()))
    } else {
        Err(Error::Unsupported(
            "interactive transform previews require /convert or /info".into(),
        ))
    }
}

fn parse(arguments: Vec<OsString>) -> Result<Program> {
    let mut program = Program::default();
    for argument in arguments {
        let text = argument
            .to_str()
            .ok_or_else(|| Error::Invalid("command arguments must be valid Unicode".into()))?;
        if let Some(value) = option_value(text, "slideshow=") {
            let (inputs, times) = slideshow_inputs(value)?;
            program.inputs.extend(inputs);
            program.gui_options.slide_times = times;
            program.gui_options.slideshow = true;
        } else if option_value(text, "filelist=").is_some() {
            let value = option_value(text, "filelist=").expect("matched option");
            program.inputs.extend(read_file_list(Path::new(value))?);
        } else if let Some(value) = option_value(text, "file=") {
            if !value.is_empty() {
                program.inputs.extend(expand_input(Path::new(value))?);
            }
        } else if let Some(value) = option_value(text, "title=") {
            program.gui_options.title = Some(value.to_owned());
        } else if let Some(value) = option_value(text, "pos=") {
            let values = numbers(value, 2)?;
            program.gui_options.position = Some((
                integer(&values[0], "window x")?,
                integer(&values[1], "window y")?,
            ));
        } else if let Some(value) = option_value(text, "filepattern=") {
            for pattern in value.split(';') {
                glob::Pattern::new(pattern).map_err(|error| Error::Invalid(error.to_string()))?;
            }
            program.gui_options.file_pattern = Some(value.to_owned());
        } else if let Some(value) = option_value(text, "crop=") {
            let values = numbers(value, 5)?;
            let corner = integer(&values[4], "crop corner")?;
            if corner > 4 {
                return Err(Error::Invalid("crop corner must be between 0 and 4".into()));
            }
            program.operations.push(Operation::Crop(
                integer(&values[0], "crop x")?,
                integer(&values[1], "crop y")?,
                positive_u32(&values[2], "crop width")?,
                positive_u32(&values[3], "crop height")?,
                corner,
            ));
        } else if let Some(value) = option_value(text, "resize=") {
            let values = tuple(value, 2)?;
            program.operations.push(Operation::Resize(Resize {
                width: dimension(values[0])?,
                height: dimension(values[1])?,
                long_side: false,
                short_side: false,
            }));
        } else if let Some(value) = option_value(text, "resize_long=") {
            let pixels = positive_u32(value, "long side")?;
            program.operations.push(Operation::Resize(Resize {
                width: Dimension::Pixels(pixels),
                height: Dimension::Pixels(pixels),
                long_side: true,
                short_side: false,
            }));
        } else if let Some(value) = option_value(text, "resize_short=") {
            let pixels = positive_u32(value, "short side")?;
            program.operations.push(Operation::Resize(Resize {
                width: Dimension::Pixels(pixels),
                height: Dimension::Pixels(pixels),
                long_side: false,
                short_side: true,
            }));
        } else if let Some(value) = option_value(text, "bright=") {
            program
                .operations
                .push(Operation::Brightness(integer(value, "brightness")?));
        } else if let Some(value) = option_value(text, "contrast=") {
            program
                .operations
                .push(Operation::Contrast(integer(value, "contrast")?));
        } else if let Some(value) = option_value(text, "gamma=") {
            let gamma = value
                .parse::<f64>()
                .map_err(|_| Error::Invalid(format!("invalid gamma: {value}")))?;
            if !gamma.is_finite() || gamma <= 0.0 {
                return Err(Error::Invalid(
                    "gamma must be finite and greater than zero".into(),
                ));
            }
            program.operations.push(Operation::Gamma(gamma));
        } else if let Some(value) = option_value(text, "sharpen=") {
            let amount = integer::<u8>(value, "sharpen amount")?;
            if !(1..=100).contains(&amount) {
                return Err(Error::Invalid(
                    "sharpen amount must be between 1 and 100".into(),
                ));
            }
            program.operations.push(Operation::Sharpen(amount));
        } else if let Some(value) = option_value(text, "effect=") {
            let values = numbers(value, 3)?;
            program.operations.push(Operation::Effect(
                integer(&values[0], "effect number")?,
                integer(&values[1], "effect parameter 1")?,
                integer(&values[2], "effect parameter 2")?,
            ));
        } else if let Some(value) = option_value(text, "replacecolor=") {
            let values = numbers(value, 8)?;
            let mut channels = [0_u8; 8];
            for (index, value) in values.iter().enumerate() {
                channels[index] = integer(value, "color channel")?;
            }
            program.operations.push(Operation::ReplaceColor(
                channels[0..3].try_into().expect("fixed slice"),
                channels[3..6].try_into().expect("fixed slice"),
                channels[6],
                channels[7],
            ));
        } else if let Some(value) = option_value(text, "dpi=") {
            let values = numbers(value, 2)?;
            program.operations.push(Operation::SetDpi(
                positive_u32(&values[0], "horizontal DPI")?,
                positive_u32(&values[1], "vertical DPI")?,
            ));
        } else if let Some(value) = option_value(text, "panorama=") {
            let fields = argument_list(value)?;
            if fields.len() < 2 {
                return Err(Error::Invalid(
                    "panorama needs a direction and input files".into(),
                ));
            }
            let direction = integer::<u8>(&fields[0], "panorama direction")?;
            if !(1..=2).contains(&direction) {
                return Err(Error::Invalid("panorama direction must be 1 or 2".into()));
            }
            program.operations.push(Operation::Panorama(
                direction == 1,
                paths_from_fields(&fields[1..])?,
            ));
        } else if let Some(value) = option_value(text, "contactsheet=") {
            let fields = argument_list(value)?;
            program
                .operations
                .push(Operation::ContactSheet(paths_from_fields(&fields)?));
        } else if let Some(value) = option_value(text, "multitif=") {
            let fields = argument_list(value)?;
            if fields.len() < 2 {
                return Err(Error::Invalid(
                    "multitif needs an output and input files".into(),
                ));
            }
            program.operations.push(Operation::MultiTiff(
                PathBuf::from(&fields[0]),
                paths_from_fields(&fields[1..])?,
            ));
        } else if let Some(value) = option_value(text, "multipdf=") {
            let fields = argument_list(value)?;
            if fields.len() < 2 {
                return Err(Error::Invalid(
                    "multipdf needs an output and input files".into(),
                ));
            }
            program.operations.push(Operation::MultiPdf(
                PathBuf::from(&fields[0]),
                paths_from_fields(&fields[1..])?,
            ));
        } else if let Some(value) = option_value(text, "extract=") {
            let fields = argument_list(value)?;
            if fields.len() != 2 {
                return Err(Error::Invalid(
                    "extract needs an output folder and extension".into(),
                ));
            }
            let extension = fields[1].trim_start_matches('.').to_ascii_lowercase();
            if extension.is_empty()
                || !extension
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric())
            {
                return Err(Error::Invalid("invalid extraction extension".into()));
            }
            program
                .operations
                .push(Operation::Extract(PathBuf::from(&fields[0]), extension));
        } else if let Some(value) = option_value(text, "append=") {
            program
                .operations
                .push(Operation::Append(PathBuf::from(value)));
        } else if let Some(value) = option_value(text, "jpg_rotate=") {
            let fields = numbers(value, 12)?;
            let transformation = match integer::<u8>(&fields[0], "JPEG transformation")? {
                0 => fv_jpeg::Transformation::None,
                1 => fv_jpeg::Transformation::Vertical,
                2 => fv_jpeg::Transformation::Horizontal,
                3 => fv_jpeg::Transformation::Rotate90,
                4 => fv_jpeg::Transformation::Rotate180,
                5 => fv_jpeg::Transformation::Rotate270,
                6 => fv_jpeg::Transformation::Auto,
                _ => {
                    return Err(Error::Invalid(
                        "JPEG transformation must be between 0 and 6".into(),
                    ));
                }
            };
            let flag = |index: usize| -> Result<bool> {
                match integer::<u8>(&fields[index], "JPEG option flag")? {
                    0 => Ok(false),
                    1 => Ok(true),
                    _ => Err(Error::Invalid("JPEG option flags must be 0 or 1".into())),
                }
            };
            program
                .operations
                .push(Operation::JpegRotate(fv_jpeg::JpegOptions {
                    transformation,
                    optimize: flag(1)?,
                    exif_date: flag(2)?,
                    current_date: flag(3)?,
                    set_dpi: flag(4)?,
                    dpi: positive_u32(&fields[5], "JPEG DPI")?,
                    marker_option: integer(&fields[6], "JPEG marker option")?,
                    custom_markers: integer(&fields[7], "custom JPEG markers")?,
                    update_exif_thumbnail: flag(8)?,
                    perfect: flag(9)?,
                    progressive: flag(10)?,
                    write_jfif: flag(11)?,
                }));
        } else if let Some(value) = option_value(text, "capture=") {
            let mode = match value {
                "0" => fv_capture::CaptureMode::FullScreen,
                "2" => fv_capture::CaptureMode::ForegroundWindow,
                "3" => fv_capture::CaptureMode::ForegroundClient,
                _ => {
                    if let Some(rectangle) = value.strip_prefix("7=") {
                        let values = numbers(rectangle, 4)?;
                        fv_capture::CaptureMode::FixedRectangle {
                            x: integer(&values[0], "capture x")?,
                            y: integer(&values[1], "capture y")?,
                            width: positive_u32(&values[2], "capture width")?,
                            height: positive_u32(&values[3], "capture height")?,
                        }
                    } else {
                        return Err(Error::Unsupported(format!("capture mode {value}")));
                    }
                }
            };
            program.operations.push(Operation::Capture(mode));
        } else if let Some(value) = option_value(text, "convert=") {
            program.gui = false;
            program
                .operations
                .push(Operation::Convert(PathBuf::from(value)));
        } else if let Some(value) = option_value(text, "info=") {
            program.gui = false;
            program
                .operations
                .push(Operation::Info(PathBuf::from(value), InfoMode::Normal));
        } else if let Some(value) = option_value(text, "page=") {
            program.page = integer(value, "page")?;
        } else if let Some(value) = option_value(text, "jpgq=") {
            let quality = integer(value, "JPEG quality")?;
            if !(1..=100).contains(&quality) {
                return Err(Error::Invalid(
                    "JPEG quality must be between 1 and 100".into(),
                ));
            }
            program.save.jpeg_quality = quality;
        } else if let Some(value) = option_value(text, "transpcolor=") {
            let values = numbers(value, 3)?;
            let mut color = [0_u8; 3];
            for (index, value) in values.iter().enumerate() {
                color[index] = integer(value, "transparent color")?;
            }
            program.save.transparent = Some(color);
        } else {
            match text {
                "/thumbs" => program.gui_options.thumbnails = true,
                "/fs" => program.gui_options.fullscreen = true,
                "/fs_exit" => {
                    program.gui_options.fullscreen = true;
                    program.gui_options.fullscreen_exit = true;
                }
                "/closeslideshow" => program.gui_options.slideshow_close = true,
                "/aspectratio" => program.aspect_ratio = true,
                "/resample" => program.resample = true,
                "/makecopy" => program.make_copy = true,
                "/rotate_r" => program.operations.push(Operation::Rotate(true)),
                "/rotate_l" => program.operations.push(Operation::Rotate(false)),
                "/hflip" => program.operations.push(Operation::HorizontalFlip),
                "/vflip" => program.operations.push(Operation::VerticalFlip),
                "/invert" => program.operations.push(Operation::Invert),
                "/gray" => program.operations.push(Operation::Grayscale),
                "/swap_bw" => program.operations.push(Operation::SwapBlackWhite),
                "/fullinfo" => set_info_mode(&mut program, InfoMode::Full)?,
                "/shortinfo" => set_info_mode(&mut program, InfoMode::Short)?,
                "/silent" => {}
                "/cmdexit" => program.gui = false,
                _ if is_input_argument(text) => {
                    program.inputs.extend(expand_input(Path::new(text))?)
                }
                _ => return Err(Error::Unsupported(format!("command option {text}"))),
            }
        }
    }
    if program.inputs.is_empty()
        && program.has_headless_action()
        && !program.operations.iter().any(|operation| {
            matches!(
                operation,
                Operation::Panorama(_, _)
                    | Operation::ContactSheet(_)
                    | Operation::MultiTiff(_, _)
                    | Operation::MultiPdf(_, _)
                    | Operation::Capture(_)
            )
        })
    {
        return Err(Error::Invalid("no input images were supplied".into()));
    }
    Ok(program)
}

fn set_info_mode(program: &mut Program, mode: InfoMode) -> Result<()> {
    let Some(Operation::Info(_, current)) = program
        .operations
        .iter_mut()
        .rev()
        .find(|operation| matches!(operation, Operation::Info(_, _)))
    else {
        return Err(Error::Invalid(format!(
            "{} requires /info",
            if mode == InfoMode::Full {
                "/fullinfo"
            } else {
                "/shortinfo"
            }
        )));
    };
    *current = mode;
    Ok(())
}

fn option_value<'a>(argument: &'a str, name: &str) -> Option<&'a str> {
    argument
        .strip_prefix('/')
        .and_then(|rest| rest.strip_prefix(name))
}

fn is_input_argument(argument: &str) -> bool {
    !argument.starts_with('/')
        || Path::new(argument).is_file()
        || argument
            .strip_prefix('/')
            .is_some_and(|remainder| remainder.contains('/'))
}

fn integer<T>(value: &str, name: &str) -> Result<T>
where
    T: TryFrom<i64>,
{
    let parsed = value
        .trim()
        .parse::<i64>()
        .map_err(|_| Error::Invalid(format!("invalid {name}: {value}")))?;
    T::try_from(parsed).map_err(|_| Error::Invalid(format!("{name} is out of range: {value}")))
}

fn positive_u32(value: &str, name: &str) -> Result<u32> {
    let value = integer::<u32>(value, name)?;
    if value == 0 {
        return Err(Error::Invalid(format!("{name} must be greater than zero")));
    }
    Ok(value)
}

fn dimension(value: &str) -> Result<Dimension> {
    if let Some(percent) = value.strip_suffix('p') {
        let percent = percent
            .parse::<f64>()
            .map_err(|_| Error::Invalid(format!("invalid resize percentage: {value}")))?;
        if !percent.is_finite() || percent <= 0.0 {
            return Err(Error::Invalid("resize percentage must be positive".into()));
        }
        Ok(Dimension::Percent(percent))
    } else {
        Ok(Dimension::Pixels(integer(value, "resize dimension")?))
    }
}

fn tuple(value: &str, expected: usize) -> Result<Vec<&str>> {
    let inner = value
        .strip_prefix('(')
        .and_then(|value| value.strip_suffix(')'))
        .ok_or_else(|| Error::Invalid(format!("expected parenthesized options: {value}")))?;
    let values: Vec<_> = inner.split(',').map(str::trim).collect();
    if values.len() != expected {
        return Err(Error::Invalid(format!(
            "expected {expected} options, got {}",
            values.len()
        )));
    }
    Ok(values)
}

fn numbers(value: &str, expected: usize) -> Result<Vec<String>> {
    tuple(value, expected).map(|values| values.into_iter().map(str::to_owned).collect())
}

fn argument_list(value: &str) -> Result<Vec<String>> {
    let inner = value
        .strip_prefix('(')
        .and_then(|value| value.strip_suffix(')'))
        .ok_or_else(|| Error::Invalid(format!("expected parenthesized file list: {value}")))?;
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for character in inner.chars() {
        match character {
            '"' => quoted = !quoted,
            ',' if !quoted => {
                fields.push(current.trim().to_owned());
                current.clear();
            }
            _ => current.push(character),
        }
    }
    if quoted {
        return Err(Error::Invalid("unterminated quote in file list".into()));
    }
    fields.push(current.trim().to_owned());
    if fields.iter().any(|field| field.is_empty()) {
        return Err(Error::Invalid("empty item in file list".into()));
    }
    Ok(fields)
}

fn paths_from_fields(fields: &[String]) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for field in fields {
        if let Some(list) = field.strip_prefix("filelist=") {
            paths.extend(read_file_list(Path::new(list))?);
        } else {
            paths.extend(expand_input(Path::new(field))?);
        }
    }
    Ok(paths)
}

fn read_file_list(path: &Path) -> Result<Vec<PathBuf>> {
    Ok(read_slideshow_list(path)?
        .into_iter()
        .map(|(path, _)| path)
        .collect())
}

fn read_slideshow_list(path: &Path) -> Result<Vec<(PathBuf, Option<u64>)>> {
    let bytes = fs::read(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    let text = decode_text(&bytes)?;
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with(';'))
        .map(|line| {
            let (name, time) = match line.split_once("|time=") {
                Some((name, time)) => {
                    let time = time
                        .parse::<u64>()
                        .map_err(|_| Error::Invalid(format!("invalid slideshow time: {time}")))?;
                    (name, Some(time))
                }
                None => (line, None),
            };
            Ok((PathBuf::from(name.trim()), time))
        })
        .collect()
}

fn slideshow_inputs(value: &str) -> Result<(Vec<PathBuf>, Vec<Option<u64>>)> {
    let path = Path::new(value);
    if path.is_file()
        && path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                extension.eq_ignore_ascii_case("txt") || extension.eq_ignore_ascii_case("lst")
            })
    {
        let entries = read_slideshow_list(path)?;
        return Ok(entries.into_iter().unzip());
    }
    let paths = if path.is_dir() {
        let mut paths = fs::read_dir(path)
            .map_err(|source| Error::Io {
                path: path.to_owned(),
                source,
            })?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|entry| entry.is_file())
            .collect::<Vec<_>>();
        paths.sort();
        paths
    } else {
        expand_input(path)?
    };
    if paths.is_empty() {
        return Err(Error::Invalid(format!(
            "slideshow contains no files: {value}"
        )));
    }
    let times = vec![None; paths.len()];
    Ok((paths, times))
}

fn decode_text(bytes: &[u8]) -> Result<String> {
    if let Some(bytes) = bytes.strip_prefix(&[0xff, 0xfe]) {
        if bytes.len() % 2 != 0 {
            return Err(Error::Invalid("odd-length UTF-16LE file list".into()));
        }
        Ok(String::from_utf16_lossy(
            &bytes
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect::<Vec<_>>(),
        ))
    } else if let Some(bytes) = bytes.strip_prefix(&[0xfe, 0xff]) {
        if bytes.len() % 2 != 0 {
            return Err(Error::Invalid("odd-length UTF-16BE file list".into()));
        }
        Ok(String::from_utf16_lossy(
            &bytes
                .chunks_exact(2)
                .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
                .collect::<Vec<_>>(),
        ))
    } else {
        String::from_utf8(
            bytes
                .strip_prefix(&[0xef, 0xbb, 0xbf])
                .unwrap_or(bytes)
                .to_owned(),
        )
        .map_err(|_| Error::Invalid("file list must be UTF-8 or UTF-16".into()))
    }
}

fn expand_input(path: &Path) -> Result<Vec<PathBuf>> {
    let text = path.to_string_lossy();
    if !text.contains(['*', '?']) {
        return Ok(vec![path.to_owned()]);
    }
    let entries = glob::glob(&text).map_err(|error| Error::Invalid(error.to_string()))?;
    let mut paths = Vec::new();
    for entry in entries {
        paths.push(entry.map_err(|error| Error::Invalid(error.to_string()))?);
    }
    paths.sort();
    if paths.is_empty() {
        return Err(Error::Invalid(format!("no files match {text}")));
    }
    Ok(paths)
}

fn execute(program: &Program) -> Result<()> {
    let load = LoadOptions {
        page: program.page,
        ..LoadOptions::default()
    };
    let mut converted = false;
    for (index, operation) in program.operations.iter().enumerate() {
        match operation {
            Operation::Convert(destination) => {
                convert_all(program, &load, destination)?;
                converted = true;
                break;
            }
            Operation::Info(destination, mode) => {
                write_info(program, &load, destination, *mode)?;
            }
            Operation::Panorama(horizontal, paths) => {
                let images = load_images(paths)?;
                let merged = fv_core::panorama(&images, *horizontal)?;
                let destination = later_convert(&program.operations, index)?;
                save_created_image(program, &merged, destination)?;
                converted = true;
                break;
            }
            Operation::ContactSheet(paths) => {
                let images = load_images(paths)?;
                let sheet = fv_document::contact_sheet(&images, 4, 160, 160, [0, 0, 0, 0])?;
                let destination = later_convert(&program.operations, index)?;
                save_created_image(program, &sheet, destination)?;
                converted = true;
                break;
            }
            Operation::Capture(mode) => {
                let mut image = fv_capture::capture(*mode)?;
                let destination = later_convert(&program.operations, index)?;
                for operation in &program.operations[index + 1..] {
                    if matches!(operation, Operation::Convert(_)) {
                        break;
                    }
                    image = transform(image, operation, program)?;
                }
                save_created_image(program, &image, destination)?;
                converted = true;
                break;
            }
            Operation::JpegRotate(options) => {
                for input in &program.inputs {
                    fv_jpeg::transform(input, options)?;
                }
                return Ok(());
            }
            Operation::Append(destination) => {
                append_inputs(program, &load, destination)?;
                return Ok(());
            }
            Operation::Extract(folder, extension) => {
                extract_pages(program, &load, folder, extension)?;
                return Ok(());
            }
            Operation::MultiTiff(destination, paths) => {
                let images = load_images(paths)?;
                fv_document::write_tiff(destination, &images)?;
                return Ok(());
            }
            Operation::MultiPdf(destination, paths) => {
                let images = load_images(paths)?;
                fv_document::write_pdf(destination, &images)?;
                return Ok(());
            }
            _ => {}
        }
    }
    if !converted
        && program
            .operations
            .iter()
            .any(|operation| matches!(operation, Operation::Convert(_)))
    {
        return Err(Error::Encode("conversion was not performed".into()));
    }
    Ok(())
}

fn later_convert(operations: &[Operation], index: usize) -> Result<&Path> {
    operations[index + 1..]
        .iter()
        .find_map(|operation| match operation {
            Operation::Convert(path) => Some(path.as_path()),
            _ => None,
        })
        .ok_or_else(|| Error::Unsupported("this document action requires /convert".into()))
}

fn load_images(paths: &[PathBuf]) -> Result<Vec<Image>> {
    if paths.is_empty() {
        return Err(Error::Invalid("no input images were supplied".into()));
    }
    paths.iter().map(|path| fv_host::load(path)).collect()
}

fn save_created_image(program: &Program, image: &Image, destination: &Path) -> Result<()> {
    let mut save = program.save.clone();
    if save.dpi.is_none() {
        save.dpi = image.dpi();
    }
    fv_host::save_with_options(destination, image, &save)
}

fn append_inputs(program: &Program, load: &LoadOptions, destination: &Path) -> Result<()> {
    for input in &program.inputs {
        let mut image = fv_host::load_with_options(input, load)?;
        for operation in &program.operations {
            if matches!(operation, Operation::Append(_)) {
                break;
            }
            image = transform(image, operation, program)?;
        }
        match destination
            .extension()
            .and_then(OsStr::to_str)
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("tif" | "tiff") => fv_document::append_tiff(destination, &image)?,
            Some("pdf") => fv_document::append_pdf(destination, &image)?,
            _ => {
                return Err(Error::Unsupported(
                    "only TIFF and PDF append destinations are supported".into(),
                ));
            }
        }
    }
    Ok(())
}

fn extract_pages(
    program: &Program,
    load: &LoadOptions,
    folder: &Path,
    extension: &str,
) -> Result<()> {
    fs::create_dir_all(folder).map_err(|source| Error::Io {
        path: folder.to_owned(),
        source,
    })?;
    for input in &program.inputs {
        let page_count = fv_document::page_count(input)?;
        let stem = input
            .file_stem()
            .and_then(OsStr::to_str)
            .ok_or_else(|| Error::Invalid("input filename is not valid Unicode".into()))?;
        for page in 0..page_count {
            let mut image = fv_document::load_page(input, page, load)?;
            for operation in &program.operations {
                if matches!(operation, Operation::Extract(_, _)) {
                    break;
                }
                image = transform(image, operation, program)?;
            }
            let output = unique_path(folder.join(format!("{stem}_{:03}.{extension}", page + 1)));
            save_created_image(program, &image, &output)?;
        }
    }
    Ok(())
}

fn transform(image: Image, operation: &Operation, program: &Program) -> Result<Image> {
    match operation {
        Operation::Crop(x, y, width, height, corner) => {
            let (x, y) = crop_origin(&image, *x, *y, *width, *height, *corner);
            image.crop(x, y, *width, *height)
        }
        Operation::Resize(spec) => {
            let (width, height) = resize_dimensions(&image, *spec, program.aspect_ratio)?;
            if spec.long_side {
                image.resize_long(width, program.aspect_ratio, program.filter())
            } else if spec.short_side {
                image.resize_short(width, program.aspect_ratio, program.filter())
            } else {
                image.resize(width, height, program.aspect_ratio, program.filter())
            }
        }
        Operation::Rotate(clockwise) => Ok(image.rotate90(*clockwise)),
        Operation::HorizontalFlip => Ok(image.flipped_horizontal()),
        Operation::VerticalFlip => Ok(image.flipped_vertical()),
        Operation::Invert => Ok(image.inverted()),
        Operation::Grayscale => Ok(image.grayscale()),
        Operation::Brightness(value) => Ok(fv_effects::brightness(&image, *value)),
        Operation::Contrast(value) => fv_effects::contrast(&image, *value),
        Operation::Gamma(value) => fv_effects::gamma(&image, *value),
        Operation::Sharpen(amount) => {
            fv_effects::apply(&image, fv_effects::Effect::Sharpen { amount: *amount })
        }
        Operation::Effect(number, first, _) => match number {
            1 => {
                let radius = u32::try_from(*first)
                    .map_err(|_| Error::Invalid("blur radius must be positive".into()))?;
                fv_effects::apply(&image, fv_effects::Effect::Blur { radius })
            }
            2 => fv_effects::apply(
                &image,
                fv_effects::Effect::GaussianBlur {
                    sigma: *first as f64,
                },
            ),
            8 => {
                let radius = u32::try_from(*first)
                    .map_err(|_| Error::Invalid("median radius must be positive".into()))?;
                fv_effects::apply(&image, fv_effects::Effect::Median { radius })
            }
            _ => Err(Error::Unsupported(format!("effect number {number}"))),
        },
        Operation::SwapBlackWhite => {
            let mut output = image;
            for pixel in output.as_rgba_mut().chunks_exact_mut(4) {
                match pixel[..3] {
                    [0, 0, 0] => pixel[..3].fill(255),
                    [255, 255, 255] => pixel[..3].fill(0),
                    _ => {}
                }
            }
            Ok(output)
        }
        Operation::ReplaceColor(old, new, tolerance, transparency) => {
            Ok(image.replace_color(*old, *new, *tolerance, *transparency))
        }
        Operation::SetDpi(x, y) => {
            let mut image = image;
            image.set_dpi(Some((*x, *y)));
            Ok(image)
        }
        Operation::Convert(_)
        | Operation::Info(_, _)
        | Operation::Panorama(_, _)
        | Operation::ContactSheet(_)
        | Operation::MultiTiff(_, _)
        | Operation::MultiPdf(_, _)
        | Operation::Extract(_, _)
        | Operation::Append(_)
        | Operation::JpegRotate(_)
        | Operation::Capture(_) => Ok(image),
    }
}

fn crop_origin(image: &Image, x: i32, y: i32, width: u32, height: u32, corner: u8) -> (i32, i32) {
    let image_width = image.width() as i64;
    let image_height = image.height() as i64;
    match corner {
        0 => (x, y),
        1 => (image_width as i32 - x - width as i32, y),
        2 => (x, image_height as i32 - y - height as i32),
        3 => (
            image_width as i32 - x - width as i32,
            image_height as i32 - y - height as i32,
        ),
        4 => (
            (image_width - width as i64) as i32 / 2 + x,
            (image_height - height as i64) as i32 / 2 + y,
        ),
        _ => unreachable!("validated crop corner"),
    }
}

fn resize_dimensions(image: &Image, spec: Resize, keep_aspect: bool) -> Result<(u32, u32)> {
    if spec.long_side || spec.short_side {
        let side = match spec.width {
            Dimension::Pixels(value) => value,
            Dimension::Percent(_) => return Err(Error::Invalid("side resize uses pixels".into())),
        };
        return Ok((side, side));
    }
    let resolve = |dimension: Dimension, original: u32| -> Result<u32> {
        match dimension {
            Dimension::Pixels(value) => Ok(value),
            Dimension::Percent(value) => {
                let resized = original as f64 * value / 100.0;
                if !resized.is_finite() || resized > u32::MAX as f64 {
                    return Err(Error::Invalid("resize dimensions overflow".into()));
                }
                Ok((resized.round() as u32).max(1))
            }
        }
    };
    let mut width = resolve(spec.width, image.width())?;
    let mut height = resolve(spec.height, image.height())?;
    if width == 0 && height == 0 {
        return Err(Error::Invalid("both resize dimensions are zero".into()));
    }
    if keep_aspect {
        if width == 0 {
            width = ((image.width() as u64 * height as u64 + image.height() as u64 / 2)
                / image.height() as u64)
                .max(1) as u32;
        } else if height == 0 {
            height = ((image.height() as u64 * width as u64 + image.width() as u64 / 2)
                / image.width() as u64)
                .max(1) as u32;
        }
    } else {
        width = width.max(if height == 0 { 1 } else { width });
        height = height.max(if width == 0 { 1 } else { height });
        if width == 0 {
            width = image.width();
        }
        if height == 0 {
            height = image.height();
        }
    }
    Ok((width, height))
}

fn convert_all(program: &Program, load: &LoadOptions, destination: &Path) -> Result<()> {
    if program.inputs.len() > 1 && !has_output_pattern(destination) {
        return Err(Error::Invalid(
            "multiple inputs require a filename pattern in /convert".into(),
        ));
    }
    for (index, input) in program.inputs.iter().enumerate() {
        let mut image = fv_host::load_with_options(input, load)?;
        for operation in &program.operations {
            if matches!(operation, Operation::Convert(_)) {
                break;
            }
            image = transform(image, operation, program)?;
        }
        let output = output_path(destination, input, &image, index + 1)?;
        let output = if program.make_copy {
            unique_path(output)
        } else {
            output
        };
        let mut save = program.save.clone();
        if save.dpi.is_none() {
            save.dpi = image.dpi();
        }
        fv_host::save_with_options(&output, &image, &save)?;
    }
    Ok(())
}

fn write_info(
    program: &Program,
    load: &LoadOptions,
    destination: &Path,
    mode: InfoMode,
) -> Result<()> {
    let csv = destination
        .extension()
        .is_some_and(|extension| extension == "csv");
    let mut output = String::new();
    for (index, input) in program.inputs.iter().enumerate() {
        let mut image = fv_host::load_with_options(input, load)?;
        for operation in &program.operations {
            match operation {
                Operation::Info(_, _) | Operation::Convert(_) => break,
                _ => image = transform(image, operation, program)?,
            }
        }
        if mode == InfoMode::Short {
            output.push_str(&format!("{};{}\n", index + 1, input.display()));
            continue;
        }
        let metadata = fs::metadata(input).map_err(|source| Error::Io {
            path: input.clone(),
            source,
        })?;
        let extra_metadata = (mode == InfoMode::Full)
            .then(|| fv_metadata::read(input))
            .transpose()?;
        if csv {
            output.push_str(&format!(
                "{};{};{};{};{};{}\n",
                index + 1,
                input.display(),
                image.width(),
                image.height(),
                metadata.len(),
                if image.dpi().is_some() {
                    "DPI available"
                } else {
                    ""
                }
            ));
            if let Some(extra) = &extra_metadata {
                for field in &extra.fields {
                    output.push_str(&format!(
                        "{};{};{};{}\n",
                        index + 1,
                        field.group,
                        field.name,
                        field.value
                    ));
                }
                for warning in &extra.warnings {
                    output.push_str(&format!("{};warning;{}\n", index + 1, warning));
                }
            }
        } else {
            output.push_str(&format!(
                "File: {}\nIndex: {}\nDimensions: {} x {}\nFile size: {} bytes\nRGBA channels: 4\n",
                input.display(),
                index + 1,
                image.width(),
                image.height(),
                metadata.len()
            ));
            if let Some((x, y)) = image.dpi() {
                output.push_str(&format!("DPI: {x} x {y}\n"));
            }
            if let Some(extra) = &extra_metadata {
                for field in &extra.fields {
                    output.push_str(&format!(
                        "{}: {} = {}\n",
                        field.group, field.name, field.value
                    ));
                }
                for warning in &extra.warnings {
                    output.push_str(&format!("Metadata warning: {warning}\n"));
                }
            }
            output.push('\n');
        }
    }
    fs::write(destination, output).map_err(|source| Error::Io {
        path: destination.to_owned(),
        source,
    })
}

fn has_output_pattern(path: &Path) -> bool {
    let text = path.to_string_lossy();
    text.contains('*')
        || text.contains('#')
        || text.contains("$N")
        || text.contains("$D")
        || text.contains("$W")
        || text.contains("$H")
}

fn output_path(pattern: &Path, input: &Path, image: &Image, index: usize) -> Result<PathBuf> {
    let mut output = pattern.to_string_lossy().into_owned();
    let stem = input.file_stem().and_then(OsStr::to_str).ok_or_else(|| {
        Error::Invalid(format!(
            "input filename is not valid Unicode: {}",
            input.display()
        ))
    })?;
    let directory = input
        .parent()
        .map(|parent| format!("{}{}", parent.display(), std::path::MAIN_SEPARATOR))
        .unwrap_or_default();
    output = output.replace("$D", &directory);
    output = output.replace("$N", stem);
    output = output.replace("$W", &image.width().to_string());
    output = output.replace("$H", &image.height().to_string());
    output = output.replace('*', stem);
    if output.contains('#') {
        let digits = output.chars().filter(|character| *character == '#').count();
        let replacement = format!("{index:0digits$}");
        let mut rebuilt = String::with_capacity(output.len());
        let mut in_hashes = false;
        for character in output.chars() {
            if character == '#' {
                if !in_hashes {
                    rebuilt.push_str(&replacement);
                    in_hashes = true;
                }
            } else {
                rebuilt.push(character);
            }
        }
        output = rebuilt;
    }
    if output.contains('$') {
        return Err(Error::Unsupported(format!(
            "unrecognized output pattern in {output}"
        )));
    }
    Ok(PathBuf::from(output))
}

fn unique_path(path: PathBuf) -> PathBuf {
    if !path.exists() {
        return path;
    }
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let stem = path.file_stem().and_then(OsStr::to_str).unwrap_or("image");
    let extension = path.extension().and_then(OsStr::to_str);
    for index in 1..=u32::MAX {
        let filename = match extension {
            Some(extension) => format!("{stem} ({index}).{extension}"),
            None => format!("{stem} ({index})"),
        };
        let candidate = parent.join(filename);
        if !candidate.exists() {
            return candidate;
        }
    }
    unreachable!("finite filename namespace")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    #[test]
    fn help_aliases_exit_without_starting_the_gui() {
        for flag in ["--help", "-h", "/help", "/?"] {
            run(args(&[flag])).unwrap();
        }
        run(args(&["image.png", "--help"])).unwrap();
    }

    #[test]
    fn version_aliases_exit_without_starting_the_gui() {
        for flag in ["--version", "-V", "/version"] {
            run(args(&[flag])).unwrap();
        }
    }

    #[test]
    fn options_remain_ordered() {
        let program = parse(args(&[
            "input.png",
            "/rotate_r",
            "/resize=(50p,25p)",
            "/aspectratio",
            "/gray",
            "/convert=out.png",
        ]))
        .unwrap();
        assert_eq!(program.inputs, [PathBuf::from("input.png")]);
        assert!(program.aspect_ratio);
        assert!(matches!(program.operations[0], Operation::Rotate(true)));
        assert!(matches!(program.operations[1], Operation::Resize(_)));
        assert!(matches!(program.operations[2], Operation::Grayscale));
    }

    #[test]
    fn uppercase_options_are_rejected() {
        assert!(parse(args(&["image.png", "/CONVERT=out.png"])).is_err());
    }

    #[test]
    fn crop_corners_are_checked() {
        assert!(parse(args(&["image.png", "/crop=(0,0,1,1,5)"])).is_err());
    }

    #[test]
    fn utf16_file_lists_and_slide_times_are_supported() {
        let path = std::env::temp_dir().join(format!("iv-list-{}.txt", std::process::id()));
        let mut bytes = vec![0xff, 0xfe];
        for unit in "first image.png|time=500\r\n;comment\nsecond.png\n".encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        fs::write(&path, bytes).unwrap();
        let files = read_file_list(&path).unwrap();
        fs::remove_file(path).unwrap();
        assert_eq!(
            files,
            [
                PathBuf::from("first image.png"),
                PathBuf::from("second.png")
            ]
        );
    }

    #[test]
    fn output_patterns_use_image_dimensions_and_indices() {
        let image = Image::solid(20, 10, [0, 0, 0, 255]).unwrap();
        let path = output_path(
            Path::new("$D$N-$Wx$H-###.png"),
            Path::new("images/source.jpg"),
            &image,
            7,
        )
        .unwrap();
        assert_eq!(
            path,
            PathBuf::from(format!(
                "images{}source-20x10-007.png",
                std::path::MAIN_SEPARATOR
            ))
        );
    }

    #[test]
    fn make_copy_never_overwrites() {
        let directory = std::env::temp_dir().join(format!("iv-copy-{}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let original = directory.join("image.png");
        fs::write(&original, b"original").unwrap();
        let copy = unique_path(original.clone());
        assert_eq!(copy, directory.join("image (1).png"));
        fs::write(copy, b"copy").unwrap();
        assert_eq!(unique_path(original), directory.join("image (2).png"));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn headless_conversion_applies_ordered_effects_and_rotation() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!("iv-cli-{}-{nonce}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let input = directory.join("input.png");
        let output = directory.join("output.qoi");
        fv_core::save(
            &input,
            &Image::new(2, 1, vec![10, 20, 30, 255, 0, 0, 0, 200]).unwrap(),
        )
        .unwrap();
        run(vec![
            input.clone().into_os_string(),
            OsString::from("/bright=10"),
            OsString::from("/rotate_r"),
            OsString::from(format!("/convert={}", output.display())),
        ])
        .unwrap();
        let converted = fv_host::load(&output).unwrap();
        assert_eq!(converted.dimensions(), (1, 2));
        assert_eq!(converted.as_rgba(), &[20, 30, 40, 255, 10, 10, 10, 200]);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn quoted_document_lists_preserve_commas() {
        assert_eq!(
            argument_list(r#"(1,"crazy, filename.png",other.png)"#).unwrap(),
            ["1", "crazy, filename.png", "other.png"]
        );
        assert!(argument_list("(1,\"unterminated.png)").is_err());
    }

    #[test]
    fn document_workflows_write_real_files() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory =
            std::env::temp_dir().join(format!("iv-doc-cli-{}-{nonce}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let first = directory.join("first.png");
        let second = directory.join("second.png");
        fv_core::save(&first, &Image::solid(2, 1, [255, 0, 0, 255]).unwrap()).unwrap();
        fv_core::save(&second, &Image::solid(1, 2, [0, 255, 0, 255]).unwrap()).unwrap();
        let tiff = directory.join("pages.tif");
        run(vec![OsString::from(format!(
            "/multitif=({},{},{})",
            tiff.display(),
            first.display(),
            second.display()
        ))])
        .unwrap();
        assert!(fs::read(&tiff).unwrap().len() > 8);
        let second_page = directory.join("second-page.png");
        run(vec![
            tiff.clone().into_os_string(),
            OsString::from("/page=1"),
            OsString::from(format!("/convert={}", second_page.display())),
        ])
        .unwrap();
        assert_eq!(fv_host::load(&second_page).unwrap().dimensions(), (1, 2));
        let extracted = directory.join("extracted");
        run(vec![
            tiff.clone().into_os_string(),
            OsString::from(format!("/extract=({},qoi)", extracted.display())),
        ])
        .unwrap();
        assert_eq!(
            fv_host::load(&extracted.join("pages_001.qoi"))
                .unwrap()
                .dimensions(),
            (2, 1)
        );
        assert_eq!(
            fv_host::load(&extracted.join("pages_002.qoi"))
                .unwrap()
                .dimensions(),
            (1, 2)
        );
        run(vec![
            second.clone().into_os_string(),
            OsString::from(format!("/append={}", tiff.display())),
        ])
        .unwrap();
        assert_eq!(fv_document::page_count(&tiff).unwrap(), 3);
        let pdf = directory.join("pages.pdf");
        run(vec![OsString::from(format!(
            "/multipdf=({},{},{})",
            pdf.display(),
            first.display(),
            second.display()
        ))])
        .unwrap();
        assert!(fs::read(&pdf).unwrap().starts_with(b"%PDF-1.4"));
        run(vec![
            second.clone().into_os_string(),
            OsString::from(format!("/append={}", pdf.display())),
        ])
        .unwrap();
        assert!(String::from_utf8_lossy(&fs::read(&pdf).unwrap()).contains("/Count 3"));
        let panorama = directory.join("panorama.png");
        run(vec![
            OsString::from(format!(
                "/panorama=(1,{},{})",
                first.display(),
                second.display()
            )),
            OsString::from(format!("/convert={}", panorama.display())),
        ])
        .unwrap();
        assert_eq!(fv_host::load(&panorama).unwrap().dimensions(), (3, 2));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn slideshow_and_gui_options_are_preserved() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory =
            std::env::temp_dir().join(format!("iv-options-{}-{nonce}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let list = directory.join("slides.txt");
        fs::write(&list, "first.jpg|time=25\nsecond.png|time=50\n").unwrap();
        let program = parse(vec![
            OsString::from(format!("/slideshow={}", list.display())),
            OsString::from("/fs_exit"),
            OsString::from("/thumbs"),
            OsString::from("/closeslideshow"),
            OsString::from("/title=Presentation"),
            OsString::from("/pos=(12,34)"),
            OsString::from("/filepattern=*.jpg;*.png"),
        ])
        .unwrap();
        assert_eq!(program.inputs.len(), 2);
        assert_eq!(program.gui_options.slide_times, vec![Some(25), Some(50)]);
        assert!(program.gui_options.slideshow);
        assert!(program.gui_options.slideshow_close);
        assert!(program.gui_options.fullscreen_exit);
        assert!(program.gui_options.thumbnails);
        assert_eq!(program.gui_options.title.as_deref(), Some("Presentation"));
        assert_eq!(program.gui_options.position, Some((12, 34)));
        assert!(parse(vec![OsString::from("/filepattern=[")]).is_err());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn fixed_capture_cli_writes_actual_screen_pixels() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory =
            std::env::temp_dir().join(format!("iv-capture-cli-{}-{nonce}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let output = directory.join("capture.png");
        run(vec![
            OsString::from("/capture=7=(0,0,1,1)"),
            OsString::from(format!("/convert={}", output.display())),
        ])
        .unwrap();
        assert_eq!(fv_host::load(&output).unwrap().dimensions(), (1, 1));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn jpeg_rotation_cli_preserves_lossless_workflow_and_dpi() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory =
            std::env::temp_dir().join(format!("iv-jpeg-cli-{}-{nonce}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let input = directory.join("rotate.jpg");
        fv_core::save(&input, &Image::solid(2, 1, [1, 2, 3, 255]).unwrap()).unwrap();
        run(vec![
            input.clone().into_os_string(),
            OsString::from("/jpg_rotate=(3,1,0,0,1,300,0,0,0,0,1,1)"),
        ])
        .unwrap();
        let image = fv_core::load(&input).unwrap();
        assert_eq!(image.dimensions(), (1, 2));
        assert_eq!(image.dpi(), Some((300, 300)));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn full_info_includes_jpeg_comments() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory =
            std::env::temp_dir().join(format!("iv-info-{}-{nonce}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let input = directory.join("comment.jpg");
        let output = directory.join("info.txt");
        fv_core::save(&input, &Image::solid(1, 1, [1, 2, 3, 255]).unwrap()).unwrap();
        let mut jpeg = fs::read(&input).unwrap();
        let comment = [0xff, 0xfe, 0, 9, b'c', b'o', b'm', b'm', b'e', b'n', b't'];
        jpeg.splice(2..2, comment);
        fs::write(&input, jpeg).unwrap();
        run(vec![
            input.into_os_string(),
            OsString::from(format!("/info={}", output.display())),
            OsString::from("/fullinfo"),
        ])
        .unwrap();
        let info = fs::read_to_string(&output).unwrap();
        assert!(info.contains("Comment: JPEG COM = comment"));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn unsupported_effect_ids_fail_instead_of_being_ignored() {
        let image = Image::solid(1, 1, [0, 0, 0, 255]).unwrap();
        assert!(matches!(
            transform(image, &Operation::Effect(4, 3, 50), &Program::default()),
            Err(Error::Unsupported(_))
        ));
    }
}
