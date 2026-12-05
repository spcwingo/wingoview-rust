use fv_core::{Error, Image, LoadOptions, Result, SaveOptions};
use fv_plugin_api::{Codec, DecodeOptions, EncodeOptions};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::process::Command;

pub fn load(path: &Path) -> Result<Image> {
    load_with_options(path, &LoadOptions::default())
}

pub fn load_with_options(path: &Path, options: &LoadOptions) -> Result<Image> {
    let codec_options = DecodeOptions {
        page: u32::try_from(options.page)
            .map_err(|_| Error::Invalid("page index exceeds the plugin ABI range".into()))?,
        allow_alpha: options.allow_alpha,
        background: options.background,
    };
    if fv_document::supports_multipage(path)
        && (options.page > 0 || apng_default_is_excluded(path)?)
    {
        return fv_document::load_page(path, options.page, options);
    }
    if is_format(path, "qoi") {
        let bytes = read(path)?;
        return fv_formats::QoiCodec.decode(&bytes, &codec_options);
    }
    if is_camera_raw(path) {
        let bytes = read(path)?;
        return fv_camraw::CamRawCodec.decode(&bytes, &codec_options);
    }
    match fv_core::load_with_options(path, options) {
        Ok(image) => Ok(image),
        Err(Error::Io { path, source }) => Err(Error::Io { path, source }),
        Err(core_error) => {
            let bytes = read(path)?;
            let mut last_error = None;
            for codec in codecs() {
                if !matches_codec(codec.as_ref(), path) {
                    continue;
                }
                match codec.decode(&bytes, &codec_options) {
                    Ok(image) => return Ok(image),
                    Err(error) => last_error = Some(error),
                }
            }
            match decode_external(path, options) {
                Ok(image) => Ok(image),
                Err(external_error) => Err(match last_error {
                    Some(codec_error) => Error::Decode(format!("{codec_error}; {external_error}")),
                    None => Error::Decode(format!("{core_error}; {external_error}")),
                }),
            }
        }
    }
}

pub fn save(path: &Path, image: &Image) -> Result<()> {
    save_with_options(path, image, &SaveOptions::default())
}

pub fn save_with_options(path: &Path, image: &Image, options: &SaveOptions) -> Result<()> {
    if is_format(path, "pdf") {
        return fv_document::write_pdf(path, std::slice::from_ref(image));
    }
    if is_format(path, "qoi") {
        let bytes = fv_formats::QoiCodec.encode(image, &EncodeOptions::default())?;
        return write(path, &bytes);
    }
    match fv_core::save_with_options(path, image, options) {
        Ok(()) => Ok(()),
        Err(Error::Unsupported(_)) => {
            for codec in codecs() {
                if matches_codec(codec.as_ref(), path) {
                    match codec.encode(image, &EncodeOptions::default()) {
                        Ok(bytes) => return write(path, &bytes),
                        Err(Error::Unsupported(_)) => continue,
                        Err(error) => return Err(error),
                    }
                }
            }
            if external_codec(path).is_some() || imagemagick_codec(path).is_some() {
                return encode_external(path, image);
            }
            Err(Error::Unsupported(format!(
                "unknown output format: {}",
                path.display()
            )))
        }
        Err(error) => Err(error),
    }
}

fn codecs() -> Vec<Box<dyn Codec>> {
    let mut codecs = fv_formats::codecs();
    codecs.push(Box::new(fv_svg::SvgCodec));
    codecs.push(Box::new(fv_jxl::JxlCodec));
    codecs.push(Box::new(fv_jpeg2000::Jp2Codec));
    codecs.push(Box::new(fv_jpeg2000::J2kCodec));
    codecs.push(Box::new(fv_xcf::XcfCodec));
    codecs.push(Box::new(fv_dicom::DicomCodec));
    codecs.push(Box::new(fv_mng::MngCodec));
    codecs.push(Box::new(fv_pdf::PdfCodec));
    codecs.push(Box::new(fv_postscript::PostscriptCodec));
    codecs.push(Box::new(fv_djvu::DjvuCodec));
    codecs.push(Box::new(fv_flif::FlifCodec));
    codecs.push(Box::new(fv_jpegls::JpegLsCodec));
    codecs.push(Box::new(fv_hdp::HdpCodec));
    codecs.push(Box::new(fv_wsq::WsqCodec));
    codecs.push(Box::new(fv_camraw::CamRawCodec));
    codecs.push(Box::new(fv_cad::CadCodec));
    codecs
}

fn matches_codec(codec: &dyn Codec, path: &Path) -> bool {
    codec
        .formats()
        .split(|character: char| character.is_whitespace() || character == '/')
        .filter(|format| !format.is_empty())
        .any(|format| is_format(path, format))
}

fn apng_default_is_excluded(path: &Path) -> Result<bool> {
    if !is_format(path, "png") {
        return Ok(false);
    }
    let mut file = fs::File::open(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    let detected = (|| -> std::io::Result<bool> {
        let mut signature = [0_u8; 8];
        file.read_exact(&mut signature)?;
        if signature != *b"\x89PNG\r\n\x1a\n" {
            return Ok(false);
        }
        let mut animated = false;
        loop {
            let mut header = [0_u8; 8];
            file.read_exact(&mut header)?;
            let length = u32::from_be_bytes(header[..4].try_into().unwrap());
            match &header[4..] {
                b"acTL" => animated = true,
                b"fcTL" if animated => return Ok(false),
                b"IDAT" => return Ok(animated),
                b"IEND" => return Ok(false),
                _ => {}
            }
            file.seek(SeekFrom::Current(i64::from(length) + 4))?;
        }
    })();
    match detected {
        Ok(excluded) => Ok(excluded),
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => Ok(false),
        Err(source) => Err(Error::Io {
            path: path.to_owned(),
            source,
        }),
    }
}

fn is_format(path: &Path, format: &str) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case(format))
}

fn is_camera_raw(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "dng"
                    | "cr2"
                    | "cr3"
                    | "crw"
                    | "nef"
                    | "nrw"
                    | "arw"
                    | "srf"
                    | "sr2"
                    | "orf"
                    | "rw2"
                    | "raf"
                    | "pef"
                    | "mrw"
                    | "erf"
                    | "kdc"
                    | "dcs"
                    | "mef"
                    | "srw"
                    | "ari"
                    | "iiq"
                    | "3fr"
                    | "mos"
            )
        })
}

fn external_codec(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "jxl" => Some("libjxl"),
        "dpx" | "cin" => Some("dpx"),
        "fits" => Some("fits"),
        "sgi" => Some("sgi"),
        "ras" | "sun" => Some("sunrast"),
        _ => None,
    }
}

fn imagemagick_codec(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "wpg" => Some("wpg"),
        "pcd" | "pcds" => Some("pcd"),
        "jpm" => Some("jpm"),
        "ecw" => Some("ecw"),
        "sid" => Some("sid"),
        _ => None,
    }
}

fn encode_external(path: &Path, image: &Image) -> Result<()> {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system clock after Unix epoch")
        .as_nanos();
    let temporary = path.with_extension(format!("host-{}-{nonce}.png", std::process::id()));
    fv_core::save(&temporary, image)?;
    let (backend, output) = if let Some(format) = imagemagick_codec(path) {
        (
            "ImageMagick",
            Command::new("convert")
                .arg(&temporary)
                .arg(format!("{format}:{}", path.display()))
                .output(),
        )
    } else {
        (
            "FFmpeg",
            Command::new("ffmpeg")
                .arg("-v")
                .arg("error")
                .arg("-y")
                .arg("-i")
                .arg(&temporary)
                .arg("-c:v")
                .arg(external_codec(path).expect("validated external codec"))
                .arg(path)
                .output(),
        )
    };
    let _ = fs::remove_file(&temporary);
    match output {
        Ok(output) if output.status.success() => Ok(()),
        Ok(output) => Err(Error::Encode(format!(
            "{backend} could not encode {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ))),
        Err(error) => Err(Error::Unsupported(format!(
            "{backend} is unavailable: {error}"
        ))),
    }
}

fn decode_external(path: &Path, options: &LoadOptions) -> Result<Image> {
    if options.page != 0 {
        return Err(Error::Unsupported(
            "external fallback currently decodes the first frame only".into(),
        ));
    }
    let (backend, output) = if let Some(format) = imagemagick_codec(path) {
        let output = Command::new("convert")
            .arg("-limit")
            .arg("memory")
            .arg("256MiB")
            .arg("-limit")
            .arg("map")
            .arg("512MiB")
            .arg("-limit")
            .arg("width")
            .arg("16384")
            .arg("-limit")
            .arg("height")
            .arg("16384")
            .arg("-limit")
            .arg("time")
            .arg("30")
            .arg(format!("{format}:{}", path.display()))
            .arg("-auto-orient")
            .arg("png:-")
            .output()
            .map_err(|error| Error::Unsupported(format!("ImageMagick is unavailable: {error}")))?;
        ("ImageMagick", output)
    } else {
        let output = Command::new("ffmpeg")
            .arg("-v")
            .arg("error")
            .arg("-i")
            .arg(path)
            .arg("-frames:v")
            .arg("1")
            .arg("-f")
            .arg("image2pipe")
            .arg("-vcodec")
            .arg("png")
            .arg("-")
            .output()
            .map_err(|error| Error::Unsupported(format!("FFmpeg is unavailable: {error}")))?;
        ("FFmpeg", output)
    };
    if !output.status.success() {
        return Err(Error::Decode(format!(
            "{backend} could not decode {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    fv_core::decode_with_options(&output.stdout, options)
}

fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    fs::write(path, bytes).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir() -> std::path::PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("iv-host-{}-{nonce}", std::process::id()));
        fs::create_dir(&path).unwrap();
        path
    }

    #[test]
    fn legacy_windows_formats_use_imagemagick_and_preserve_errors() {
        assert_eq!(imagemagick_codec(Path::new("IMAGE.ECW")), Some("ecw"));
        assert_eq!(imagemagick_codec(Path::new("image.sid")), Some("sid"));

        let directory = temp_dir();
        let path = directory.join("invalid.ecw");
        fs::write(&path, b"not an ECW file").unwrap();
        let error = load(&path).unwrap_err().to_string();
        assert!(error.contains("ECW decoding requires"), "{error}");
        assert!(error.contains("ImageMagick could not decode"), "{error}");
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn wbmp_uses_plugin_fallback() {
        let directory = temp_dir();
        let path = directory.join("single.wbmp");
        fs::write(&path, [0, 0, 1, 1, 0x80]).unwrap();
        let image = load(&path).unwrap();
        assert_eq!(image.as_rgba(), &[0, 0, 0, 255]);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn apng_with_excluded_default_loads_animation_frame_zero() {
        let directory = temp_dir();
        let path = directory.join("default-excluded.png");
        fs::write(
            &path,
            include_bytes!("../../fv_apng/tests/fixtures/default-excluded.apng"),
        )
        .unwrap();
        let default = fv_core::load(&path).unwrap();
        assert_eq!(default.as_rgba(), &[9, 9, 9, 255, 9, 9, 9, 255]);
        let animated = load(&path).unwrap();
        assert_eq!(animated.as_rgba(), &[200, 0, 0, 255, 0, 0, 0, 0]);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn static_png_and_default_included_apng_keep_core_decoding() {
        let directory = temp_dir();
        for (name, fixture) in [
            (
                "static.png",
                &include_bytes!("../../fv_apng/tests/fixtures/plain.png")[..],
            ),
            (
                "default-included.png",
                &include_bytes!("../../fv_apng/tests/fixtures/composition.apng")[..],
            ),
        ] {
            let path = directory.join(name);
            fs::write(&path, fixture).unwrap();
            assert_eq!(load(&path).unwrap(), fv_core::load(&path).unwrap());
        }
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn avif_round_trip_uses_external_decoder_fallback() {
        let directory = temp_dir();
        let path = directory.join("image.avif");
        let image = Image::solid(8, 8, [20, 40, 60, 255]).unwrap();
        save(&path, &image).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.dimensions(), (8, 8));
        for pixel in loaded.as_rgba().chunks_exact(4) {
            assert!(pixel[0].abs_diff(20) <= 8);
            assert!(pixel[1].abs_diff(40) <= 8);
            assert!(pixel[2].abs_diff(60) <= 8);
        }
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn jpeg_xl_round_trip_uses_external_codec() {
        let directory = temp_dir();
        let path = directory.join("image.jxl");
        let image = Image::solid(8, 8, [20, 40, 60, 255]).unwrap();
        save(&path, &image).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.dimensions(), (8, 8));
        for pixel in loaded.as_rgba().chunks_exact(4) {
            assert!(pixel[0].abs_diff(20) <= 8);
            assert!(pixel[1].abs_diff(40) <= 8);
            assert!(pixel[2].abs_diff(60) <= 8);
        }
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn dng_uses_libraw_instead_of_generic_tiff_decoder() {
        let directory = temp_dir();
        let path = directory.join("reference.dng");
        fs::write(&path, include_bytes!("../../fv_camraw/tests/reference.dng")).unwrap();
        assert_eq!(load(&path).unwrap().dimensions(), (64, 64));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn wpg_round_trip_uses_imagemagick_backend() {
        let directory = temp_dir();
        let path = directory.join("image.wpg");
        let image = Image::new(2, 1, vec![0, 0, 0, 255, 255, 255, 255, 255]).unwrap();
        save(&path, &image).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.dimensions(), image.dimensions());
        assert_eq!(loaded.as_rgba(), image.as_rgba());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn pdf_save_and_render_round_trip_uses_document_and_pdf_plugins() {
        let directory = temp_dir();
        let path = directory.join("image.pdf");
        let image = Image::solid(3, 2, [10, 200, 30, 255]).unwrap();
        save(&path, &image).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.dimensions(), (3, 2));
        assert!(
            loaded
                .as_rgba()
                .chunks_exact(4)
                .all(|pixel| pixel == [10, 200, 30, 255])
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn opaque_qoi_uses_three_channels() {
        let directory = temp_dir();
        let path = directory.join("opaque.qoi");
        let image = Image::solid(2, 2, [10, 20, 30, 255]).unwrap();
        save(&path, &image).unwrap();
        assert_eq!(fs::read(&path).unwrap()[12], 3);
        assert_eq!(load(&path).unwrap(), image);
        fs::remove_dir_all(directory).unwrap();
    }
}
