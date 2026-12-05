use flate2::{Compression, write::ZlibEncoder};
use fv_core::{Error, Image, LoadOptions, ResizeFilter, Result};
use fv_plugin_api::{Codec as _, DecodeOptions};
use image::AnimationDecoder as _;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub fn write_tiff(path: &Path, images: &[Image]) -> Result<()> {
    require_images(images)?;
    let file = fs::File::create(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    let mut encoder =
        tiff::encoder::TiffEncoder::new(file).map_err(|error| Error::Encode(error.to_string()))?;
    for image in images {
        if image.as_rgba().chunks_exact(4).all(|pixel| pixel[3] == 255) {
            let rgb = rgb_pixels(image)?;
            encoder
                .new_image::<tiff::encoder::colortype::RGB8>(image.width(), image.height())
                .and_then(|page| page.write_data(&rgb))
                .map_err(|error| Error::Encode(error.to_string()))?;
        } else {
            encoder
                .new_image::<tiff::encoder::colortype::RGBA8>(image.width(), image.height())
                .and_then(|page| page.write_data(image.as_rgba()))
                .map_err(|error| Error::Encode(error.to_string()))?;
        }
    }
    Ok(())
}

pub fn write_pdf(path: &Path, images: &[Image]) -> Result<()> {
    require_images(images)?;
    let count = images.len();
    let last_id = 2 + count * 3;
    let mut offsets = vec![0_usize; last_id + 1];
    let mut pdf = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    object(
        &mut pdf,
        &mut offsets,
        1,
        b"<< /Type /Catalog /Pages 2 0 R >>",
    );
    let kids = (0..count)
        .map(|index| format!("{} 0 R", 3 + index * 3))
        .collect::<Vec<_>>()
        .join(" ");
    object(
        &mut pdf,
        &mut offsets,
        2,
        format!("<< /Type /Pages /Kids [{kids}] /Count {count} >>").as_bytes(),
    );
    for (index, image) in images.iter().enumerate() {
        let page_id = 3 + index * 3;
        let image_id = page_id + 1;
        let content_id = page_id + 2;
        object(
            &mut pdf,
            &mut offsets,
            page_id,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /XObject << /Im0 {} 0 R >> >> /Contents {} 0 R >>",
                image.width(), image.height(), image_id, content_id
            )
            .as_bytes(),
        );
        let rgb = rgb_pixels(image)?;
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder
            .write_all(&rgb)
            .map_err(|error| Error::Encode(error.to_string()))?;
        let compressed = encoder
            .finish()
            .map_err(|error| Error::Encode(error.to_string()))?;
        let mut dictionary = format!(
            "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
            image.width(), image.height(), compressed.len()
        )
        .into_bytes();
        dictionary.extend_from_slice(&compressed);
        dictionary.extend_from_slice(b"\nendstream");
        object(&mut pdf, &mut offsets, image_id, &dictionary);
        let content = format!(
            "q\n{} 0 0 {} 0 0 cm\n/Im0 Do\nQ\n",
            image.width(),
            image.height()
        );
        object(
            &mut pdf,
            &mut offsets,
            content_id,
            format!(
                "<< /Length {} >>\nstream\n{}endstream",
                content.len(),
                content
            )
            .as_bytes(),
        );
    }
    let xref = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n", last_id + 1).as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for offset in offsets.iter().skip(1) {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            last_id + 1
        )
        .as_bytes(),
    );
    fs::write(path, pdf).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })
}

pub fn append_tiff(path: &Path, image: &Image) -> Result<()> {
    let count = page_count(path)?;
    let mut pages = Vec::with_capacity(count + 1);
    for page in 0..count {
        pages.push(load_page(path, page, &LoadOptions::default())?);
    }
    pages.push(image.clone());
    let output = temporary_path(path, "append");
    if let Err(error) = write_tiff(&output, &pages) {
        let _ = fs::remove_file(&output);
        return Err(error);
    }
    replace_file(&output, path)
}

pub fn append_pdf(path: &Path, image: &Image) -> Result<()> {
    let page = temporary_path(path, "page");
    let output = temporary_path(path, "append");
    if let Err(error) = write_pdf(&page, std::slice::from_ref(image)) {
        let _ = fs::remove_file(&page);
        return Err(error);
    }
    let executable = if cfg!(windows) { "gswin64c" } else { "gs" };
    let result = Command::new(executable)
        .arg("-q")
        .arg("-dNOPAUSE")
        .arg("-dBATCH")
        .arg("-sDEVICE=pdfwrite")
        .arg(format!("-sOutputFile={}", output.display()))
        .arg(path)
        .arg(&page)
        .output();
    let _ = fs::remove_file(&page);
    match result {
        Ok(process) if process.status.success() => replace_file(&output, path),
        Ok(process) => {
            let _ = fs::remove_file(&output);
            Err(Error::Encode(format!(
                "Ghostscript could not append to {}: {}",
                path.display(),
                String::from_utf8_lossy(&process.stderr).trim()
            )))
        }
        Err(error) => {
            let _ = fs::remove_file(&output);
            Err(Error::Unsupported(format!(
                "Ghostscript is unavailable: {error}"
            )))
        }
    }
}

fn temporary_path(path: &Path, role: &str) -> PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system clock after Unix epoch")
        .as_nanos();
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("document");
    path.with_extension(format!(
        "{extension}.{role}-{}-{nonce}.tmp",
        std::process::id()
    ))
}

fn replace_file(output: &Path, destination: &Path) -> Result<()> {
    let backup = temporary_path(destination, "backup");
    fs::rename(destination, &backup).map_err(|source| Error::Io {
        path: destination.to_owned(),
        source,
    })?;
    match fs::rename(output, destination) {
        Ok(()) => {
            fs::remove_file(backup).map_err(|source| Error::Io {
                path: destination.to_owned(),
                source,
            })?;
            Ok(())
        }
        Err(error) => {
            let restoration = fs::rename(&backup, destination);
            if let Err(restore_error) = restoration {
                return Err(Error::Encode(format!(
                    "could not install appended document ({error}) or restore the original ({restore_error})"
                )));
            }
            Err(Error::Encode(error.to_string()))
        }
    }
}

pub fn contact_sheet(
    images: &[Image],
    columns: u32,
    cell_width: u32,
    cell_height: u32,
    background: [u8; 4],
) -> Result<Image> {
    require_images(images)?;
    if columns == 0 || cell_width == 0 || cell_height == 0 {
        return Err(Error::Invalid(
            "contact-sheet columns and cell dimensions must be positive".into(),
        ));
    }
    let rows = (images.len() as u32)
        .checked_add(columns - 1)
        .ok_or_else(|| Error::Invalid("contact-sheet row count overflow".into()))?
        / columns;
    let width = columns
        .checked_mul(cell_width)
        .ok_or_else(|| Error::Invalid("contact-sheet width overflow".into()))?;
    let height = rows
        .checked_mul(cell_height)
        .ok_or_else(|| Error::Invalid("contact-sheet height overflow".into()))?;
    let mut output = Image::solid(width, height, background)?;
    for (index, image) in images.iter().enumerate() {
        let resized = image.resize(cell_width, cell_height, true, ResizeFilter::Triangle)?;
        let cell_x = index as u32 % columns;
        let cell_y = index as u32 / columns;
        let offset_x = cell_x * cell_width + (cell_width - resized.width()) / 2;
        let offset_y = cell_y * cell_height + (cell_height - resized.height()) / 2;
        for y in 0..resized.height() as usize {
            let source_start = y * resized.width() as usize * 4;
            let target_start = ((offset_y as usize + y) * width as usize + offset_x as usize) * 4;
            output.as_rgba_mut()[target_start..target_start + resized.width() as usize * 4]
                .copy_from_slice(
                    &resized.as_rgba()[source_start..source_start + resized.width() as usize * 4],
                );
        }
    }
    Ok(output)
}

pub fn supports_multipage(path: &Path) -> bool {
    matches!(
        extension(path).as_deref(),
        Some("tif" | "tiff" | "gif" | "mng" | "png")
    )
}

pub fn page_count(path: &Path) -> Result<usize> {
    let bytes = fs::read(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    match extension(path).as_deref() {
        Some("tif" | "tiff") => {
            let mut decoder = tiff::decoder::Decoder::new(std::io::Cursor::new(bytes))
                .map_err(|error| Error::Decode(error.to_string()))?;
            let mut count = 1_usize;
            while decoder.more_images() {
                decoder
                    .next_image()
                    .map_err(|error| Error::Decode(error.to_string()))?;
                count = count
                    .checked_add(1)
                    .ok_or_else(|| Error::Invalid("TIFF page count overflow".into()))?;
            }
            Ok(count)
        }
        Some("mng") => fv_mng::frame_count(&bytes),
        Some("png") => fv_apng::frame_count(&bytes),
        Some("gif") => {
            let decoder = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes))
                .map_err(|error| Error::Decode(error.to_string()))?;
            Ok(decoder.into_frames().count())
        }
        _ => Err(Error::Unsupported(format!(
            "not a supported multipage input: {}",
            path.display()
        ))),
    }
}

pub fn load_page(path: &Path, page: usize, options: &LoadOptions) -> Result<Image> {
    let bytes = fs::read(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    let mut image = match extension(path).as_deref() {
        Some("tif" | "tiff") => load_tiff_page(&bytes, page)?,
        Some("mng") => {
            let page = u32::try_from(page)
                .map_err(|_| Error::Invalid("MNG page index exceeds u32".into()))?;
            fv_mng::MngCodec.decode(
                &bytes,
                &DecodeOptions {
                    page,
                    allow_alpha: true,
                    background: options.background,
                },
            )?
        }
        Some("gif") => load_gif_page(&bytes, page)?,
        Some("png") => fv_apng::decode_frame(&bytes, page)?,
        _ => {
            return Err(Error::Unsupported(format!(
                "not a supported multipage input: {}",
                path.display()
            )));
        }
    };
    if !options.allow_alpha {
        for pixel in image.as_rgba_mut().chunks_exact_mut(4) {
            let alpha = pixel[3] as u32;
            for (channel, value) in pixel.iter_mut().enumerate().take(3) {
                *value = ((*value as u32 * alpha
                    + options.background[channel] as u32
                        * options.background[3] as u32
                        * (255 - alpha)
                        / 255
                    + 127)
                    / 255) as u8;
            }
            pixel[3] = 255;
        }
    }
    Ok(image)
}

fn load_tiff_page(bytes: &[u8], page: usize) -> Result<Image> {
    let mut decoder = tiff::decoder::Decoder::new(std::io::Cursor::new(bytes))
        .map_err(|error| Error::Decode(error.to_string()))?;
    decoder
        .seek_to_image(page)
        .map_err(|error| Error::Invalid(format!("TIFF page {}: {error}", page + 1)))?;
    let (width, height) = decoder
        .dimensions()
        .map_err(|error| Error::Decode(error.to_string()))?;
    let color = decoder
        .colortype()
        .map_err(|error| Error::Decode(error.to_string()))?;
    let result = decoder
        .read_image()
        .map_err(|error| Error::Decode(error.to_string()))?;
    use tiff::decoder::DecodingResult;
    match (color, result) {
        (tiff::ColorType::Gray(8), DecodingResult::U8(samples)) => {
            let expected = sample_count(width, height, 1)?;
            if samples.len() != expected {
                return Err(Error::Decode("TIFF grayscale sample count mismatch".into()));
            }
            let mut pixels = Vec::with_capacity(expected * 4);
            for value in samples {
                pixels.extend_from_slice(&[value, value, value, 255]);
            }
            Image::new(width, height, pixels)
        }
        (tiff::ColorType::GrayA(8), DecodingResult::U8(samples)) => {
            let expected = sample_count(width, height, 2)?;
            if samples.len() != expected {
                return Err(Error::Decode(
                    "TIFF grayscale-alpha sample count mismatch".into(),
                ));
            }
            let mut pixels = Vec::with_capacity(expected * 2);
            for pixel in samples.chunks_exact(2) {
                pixels.extend_from_slice(&[pixel[0], pixel[0], pixel[0], pixel[1]]);
            }
            Image::new(width, height, pixels)
        }
        (tiff::ColorType::RGB(8), DecodingResult::U8(samples)) => {
            let expected = sample_count(width, height, 3)?;
            if samples.len() != expected {
                return Err(Error::Decode("TIFF RGB sample count mismatch".into()));
            }
            let mut pixels = Vec::with_capacity(expected / 3 * 4);
            for pixel in samples.chunks_exact(3) {
                pixels.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
            }
            Image::new(width, height, pixels)
        }
        (tiff::ColorType::RGBA(8), DecodingResult::U8(samples)) => {
            Image::new(width, height, samples)
        }
        (tiff::ColorType::Gray(16), DecodingResult::U16(samples)) => {
            let expected = sample_count(width, height, 1)?;
            if samples.len() != expected {
                return Err(Error::Decode(
                    "TIFF 16-bit grayscale sample count mismatch".into(),
                ));
            }
            let mut pixels = Vec::with_capacity(expected * 4);
            for value in samples {
                let value = (value >> 8) as u8;
                pixels.extend_from_slice(&[value, value, value, 255]);
            }
            Image::new(width, height, pixels)
        }
        (tiff::ColorType::RGB(16), DecodingResult::U16(samples)) => {
            let expected = sample_count(width, height, 3)?;
            if samples.len() != expected {
                return Err(Error::Decode(
                    "TIFF 16-bit RGB sample count mismatch".into(),
                ));
            }
            let mut pixels = Vec::with_capacity(expected / 3 * 4);
            for pixel in samples.chunks_exact(3) {
                pixels.extend_from_slice(&[
                    (pixel[0] >> 8) as u8,
                    (pixel[1] >> 8) as u8,
                    (pixel[2] >> 8) as u8,
                    255,
                ]);
            }
            Image::new(width, height, pixels)
        }
        (tiff::ColorType::RGBA(16), DecodingResult::U16(samples)) => {
            let expected = sample_count(width, height, 4)?;
            if samples.len() != expected {
                return Err(Error::Decode(
                    "TIFF 16-bit RGBA sample count mismatch".into(),
                ));
            }
            let mut pixels = Vec::with_capacity(expected);
            for value in samples {
                pixels.push((value >> 8) as u8);
            }
            Image::new(width, height, pixels)
        }
        (tiff::ColorType::CMYK(8), DecodingResult::U8(samples)) => {
            let expected = sample_count(width, height, 4)?;
            if samples.len() != expected {
                return Err(Error::Decode("TIFF CMYK sample count mismatch".into()));
            }
            let mut pixels = Vec::with_capacity(expected);
            for pixel in samples.chunks_exact(4) {
                let k = 255 - pixel[3];
                pixels.extend_from_slice(&[
                    (((255 - pixel[0]) as u16 * k as u16) / 255) as u8,
                    (((255 - pixel[1]) as u16 * k as u16) / 255) as u8,
                    (((255 - pixel[2]) as u16 * k as u16) / 255) as u8,
                    255,
                ]);
            }
            Image::new(width, height, pixels)
        }
        (color, _) => Err(Error::Unsupported(format!(
            "TIFF sample representation {color:?}"
        ))),
    }
}

fn load_gif_page(bytes: &[u8], page: usize) -> Result<Image> {
    let decoder = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes))
        .map_err(|error| Error::Decode(error.to_string()))?;
    let frame = decoder
        .into_frames()
        .nth(page)
        .ok_or_else(|| Error::Invalid(format!("GIF page {} does not exist", page + 1)))?
        .map_err(|error| Error::Decode(error.to_string()))?;
    let buffer = frame.into_buffer();
    Image::new(buffer.width(), buffer.height(), buffer.into_raw())
}

pub fn frame_delay(path: &Path, page: usize) -> Result<Option<Duration>> {
    let format = extension(path);
    if !matches!(format.as_deref(), Some("gif" | "mng" | "png")) {
        return Ok(None);
    }
    let bytes = fs::read(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    if format.as_deref() == Some("mng") {
        let page =
            u32::try_from(page).map_err(|_| Error::Invalid("MNG page index exceeds u32".into()))?;
        return fv_mng::frame_delay(&bytes, page);
    }
    if format.as_deref() == Some("png") {
        return fv_apng::frame_delay(&bytes, page);
    }
    let decoder = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes))
        .map_err(|error| Error::Decode(error.to_string()))?;
    let frame = decoder
        .into_frames()
        .nth(page)
        .ok_or_else(|| Error::Invalid(format!("GIF page {} does not exist", page + 1)))?
        .map_err(|error| Error::Decode(error.to_string()))?;
    let (numerator, denominator) = frame.delay().numer_denom_ms();
    if denominator == 0 {
        return Err(Error::Decode(
            "GIF frame delay has a zero denominator".into(),
        ));
    }
    let milliseconds = u64::from(numerator).div_ceil(u64::from(denominator));
    Ok(Some(
        Duration::from_millis(milliseconds).max(Duration::from_millis(10)),
    ))
}

fn sample_count(width: u32, height: u32, channels: usize) -> Result<usize> {
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|count| count.checked_mul(channels))
        .ok_or_else(|| Error::Decode("image sample count overflow".into()))
}

fn extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
}

fn require_images(images: &[Image]) -> Result<()> {
    if images.is_empty() {
        Err(Error::Invalid("at least one image is required".into()))
    } else {
        Ok(())
    }
}

fn rgb_pixels(image: &Image) -> Result<Vec<u8>> {
    let length = (image.width() as usize)
        .checked_mul(image.height() as usize)
        .and_then(|pixels| pixels.checked_mul(3))
        .ok_or_else(|| Error::Encode("PDF image size overflow".into()))?;
    let mut rgb = Vec::with_capacity(length);
    for pixel in image.as_rgba().chunks_exact(4) {
        rgb.extend_from_slice(&pixel[..3]);
    }
    Ok(rgb)
}

fn object(pdf: &mut Vec<u8>, offsets: &mut [usize], id: usize, body: &[u8]) {
    offsets[id] = pdf.len();
    pdf.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
    pdf.extend_from_slice(body);
    pdf.extend_from_slice(b"\nendobj\n");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir() -> std::path::PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("iv-document-{}-{nonce}", std::process::id()));
        fs::create_dir(&path).unwrap();
        path
    }

    #[test]
    fn tiff_contains_two_decodable_pages() {
        let directory = temp_dir();
        let path = directory.join("pages.tif");
        let first = Image::solid(2, 1, [255, 0, 0, 255]).unwrap();
        let second = Image::solid(1, 3, [0, 255, 0, 128]).unwrap();
        write_tiff(&path, &[first, second]).unwrap();
        assert_eq!(page_count(&path).unwrap(), 2);
        let second_page = load_page(&path, 1, &LoadOptions::default()).unwrap();
        assert_eq!(second_page.dimensions(), (1, 3));
        assert_eq!(second_page.as_rgba()[3], 128);
        assert!(load_page(&path, 2, &LoadOptions::default()).is_err());
        let mut decoder =
            tiff::decoder::Decoder::new(Cursor::new(fs::read(&path).unwrap())).unwrap();
        assert_eq!(decoder.dimensions().unwrap(), (2, 1));
        assert!(decoder.more_images());
        decoder.next_image().unwrap();
        assert_eq!(decoder.dimensions().unwrap(), (1, 3));
        assert!(!decoder.more_images());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn apng_frames_route_through_multipage_document_apis() {
        let directory = temp_dir();
        let path = directory.join("frames.png");
        fs::write(
            &path,
            include_bytes!("../../fv_apng/tests/fixtures/composition.apng"),
        )
        .unwrap();
        assert!(supports_multipage(&path));
        assert_eq!(page_count(&path).unwrap(), 4);
        assert_eq!(
            frame_delay(&path, 0).unwrap(),
            Some(Duration::from_millis(10))
        );
        assert_eq!(
            frame_delay(&path, 1).unwrap(),
            Some(Duration::from_millis(20))
        );
        let second = load_page(&path, 1, &LoadOptions::default()).unwrap();
        assert_eq!(second.dimensions(), (3, 2));
        assert_eq!(&second.as_rgba()[4..8], &[5, 138, 15, 255]);
        let fourth = load_page(&path, 3, &LoadOptions::default()).unwrap();
        assert_eq!(&fourth.as_rgba()[12..16], &[10, 20, 30, 255]);
        assert_eq!(&fourth.as_rgba()[20..24], &[255, 255, 255, 255]);
        assert!(load_page(&path, 4, &LoadOptions::default()).is_err());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn apng_with_default_image_excluded_starts_at_animation_frame_zero() {
        let directory = temp_dir();
        let path = directory.join("default-excluded.png");
        fs::write(
            &path,
            include_bytes!("../../fv_apng/tests/fixtures/default-excluded.apng"),
        )
        .unwrap();
        assert_eq!(page_count(&path).unwrap(), 2);
        let first = load_page(&path, 0, &LoadOptions::default()).unwrap();
        assert_eq!(&first.as_rgba()[..4], &[200, 0, 0, 255]);
        assert_eq!(&first.as_rgba()[4..8], &[0, 0, 0, 0]);
        assert_eq!(
            frame_delay(&path, 0).unwrap(),
            Some(Duration::from_millis(50))
        );
        let second = load_page(&path, 1, &LoadOptions::default()).unwrap();
        assert_eq!(&second.as_rgba()[4..8], &[0, 200, 0, 255]);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn png_document_routing_distinguishes_static_and_malformed_animation() {
        let directory = temp_dir();
        let static_path = directory.join("static.png");
        fs::write(
            &static_path,
            include_bytes!("../../fv_apng/tests/fixtures/plain.png"),
        )
        .unwrap();
        assert_eq!(page_count(&static_path).unwrap(), 1);
        assert_eq!(frame_delay(&static_path, 0).unwrap(), None);
        assert_eq!(
            load_page(&static_path, 0, &LoadOptions::default())
                .unwrap()
                .as_rgba(),
            &[1, 2, 3, 255]
        );
        let malformed_path = directory.join("malformed.png");
        fs::write(
            &malformed_path,
            include_bytes!("../../fv_apng/tests/fixtures/bad-sequence.apng"),
        )
        .unwrap();
        assert!(page_count(&malformed_path).is_err());
        assert!(frame_delay(&malformed_path, 0).is_err());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn gif_frames_support_count_and_selection() {
        let directory = temp_dir();
        let path = directory.join("frames.gif");
        let frames = vec![
            image::Frame::new(image::RgbaImage::from_pixel(
                1,
                1,
                image::Rgba([255, 0, 0, 255]),
            )),
            image::Frame::new(image::RgbaImage::from_pixel(
                1,
                1,
                image::Rgba([0, 255, 0, 255]),
            )),
        ];
        let mut bytes = Vec::new();
        image::codecs::gif::GifEncoder::new(&mut bytes)
            .encode_frames(frames)
            .unwrap();
        fs::write(&path, bytes).unwrap();
        assert_eq!(page_count(&path).unwrap(), 2);
        let second = load_page(&path, 1, &LoadOptions::default()).unwrap();
        assert_eq!(second.as_rgba(), &[0, 255, 0, 255]);
        assert!(load_page(&path, 2, &LoadOptions::default()).is_err());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn gif_frame_delays_are_reported_in_milliseconds() {
        let path = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/animated.gif"));
        assert_eq!(
            frame_delay(path, 0).unwrap(),
            Some(Duration::from_millis(200))
        );
        assert_eq!(
            frame_delay(path, 1).unwrap(),
            Some(Duration::from_millis(200))
        );
        assert!(frame_delay(path, 2).is_err());
    }

    #[test]
    fn pdf_has_pages_images_and_valid_xref_offsets() {
        let directory = temp_dir();
        let path = directory.join("pages.pdf");
        write_pdf(
            &path,
            &[
                Image::solid(2, 1, [1, 2, 3, 255]).unwrap(),
                Image::solid(1, 2, [4, 5, 6, 255]).unwrap(),
            ],
        )
        .unwrap();
        let bytes = fs::read(&path).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(bytes.starts_with(b"%PDF-1.4"));
        assert!(text.contains("/Count 2"));
        assert!(text.contains("/Subtype /Image"));
        let xref = text
            .rsplit("startxref\n")
            .next()
            .unwrap()
            .split('\n')
            .next()
            .unwrap()
            .parse::<usize>()
            .unwrap();
        assert_eq!(&bytes[xref..xref + 4], b"xref");
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn contact_sheet_centers_mixed_aspect_ratios() {
        let output = contact_sheet(
            &[
                Image::solid(2, 1, [255, 0, 0, 255]).unwrap(),
                Image::solid(1, 2, [0, 255, 0, 255]).unwrap(),
            ],
            2,
            4,
            4,
            [0, 0, 0, 0],
        )
        .unwrap();
        assert_eq!(output.dimensions(), (8, 4));
        assert_eq!(&output.as_rgba()[..4], &[0, 0, 0, 0]);
        assert_eq!(&output.as_rgba()[20..24], &[0, 255, 0, 255]);
        assert_eq!(&output.as_rgba()[32..36], &[255, 0, 0, 255]);
        assert!(contact_sheet(&[], 2, 4, 4, [0, 0, 0, 0]).is_err());
        assert!(contact_sheet(&[output], 0, 4, 4, [0, 0, 0, 0]).is_err());
    }
}
