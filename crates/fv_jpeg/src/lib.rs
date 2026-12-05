use fv_core::{Error, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transformation {
    None,
    Vertical,
    Horizontal,
    Rotate90,
    Rotate180,
    Rotate270,
    Transpose,
    Transverse,
    Auto,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JpegOptions {
    pub transformation: Transformation,
    pub optimize: bool,
    pub exif_date: bool,
    pub current_date: bool,
    pub set_dpi: bool,
    pub dpi: u32,
    pub marker_option: u8,
    pub custom_markers: u8,
    pub update_exif_thumbnail: bool,
    pub perfect: bool,
    pub progressive: bool,
    pub write_jfif: bool,
}

impl Default for JpegOptions {
    fn default() -> Self {
        Self {
            transformation: Transformation::None,
            optimize: false,
            exif_date: false,
            current_date: false,
            set_dpi: false,
            dpi: 300,
            marker_option: 0,
            custom_markers: 0,
            update_exif_thumbnail: false,
            perfect: false,
            progressive: false,
            write_jfif: true,
        }
    }
}

#[cfg(all(windows, feature = "legacy-export"))]
fv_plugin_api::export_get_plugin_info!("JPG JPEG");

pub fn transform(path: &Path, options: &JpegOptions) -> Result<()> {
    if options.update_exif_thumbnail {
        return Err(Error::Unsupported(
            "updating the embedded EXIF thumbnail is not implemented".into(),
        ));
    }
    if options.marker_option > 2 || options.dpi == 0 {
        return Err(Error::Invalid("invalid JPEG transformation options".into()));
    }
    let metadata = (options.exif_date || options.transformation == Transformation::Auto)
        .then(|| fv_metadata::read(path))
        .transpose()?;
    let transformation = match options.transformation {
        Transformation::Auto => metadata
            .as_ref()
            .and_then(|metadata| {
                metadata
                    .fields
                    .iter()
                    .find(|field| field.name == "Orientation")
            })
            .and_then(|field| orientation(field.value.as_str()))
            .unwrap_or(Transformation::None),
        value => value,
    };
    let output = temporary_path(path, "transform");
    let mut command = Command::new("jpegtran");
    command.arg("-copy").arg("all");
    match transformation {
        Transformation::None => {}
        Transformation::Vertical => {
            command.arg("-flip").arg("vertical");
        }
        Transformation::Horizontal => {
            command.arg("-flip").arg("horizontal");
        }
        Transformation::Rotate90 => {
            command.arg("-rotate").arg("90");
        }
        Transformation::Rotate180 => {
            command.arg("-rotate").arg("180");
        }
        Transformation::Rotate270 => {
            command.arg("-rotate").arg("270");
        }
        Transformation::Transpose => {
            command.arg("-transpose");
        }
        Transformation::Transverse => {
            command.arg("-transverse");
        }
        Transformation::Auto => unreachable!("resolved above"),
    }
    if options.optimize {
        command.arg("-optimize");
    }
    if options.progressive {
        command.arg("-progressive");
    }
    if options.perfect {
        command.arg("-perfect");
    }
    let process = command.arg("-outfile").arg(&output).arg(path).output();
    let process = match process {
        Ok(process) if process.status.success() => process,
        Ok(process) => {
            let _ = fs::remove_file(&output);
            return Err(Error::Encode(format!(
                "jpegtran failed for {}: {}",
                path.display(),
                String::from_utf8_lossy(&process.stderr).trim()
            )));
        }
        Err(error) => {
            let _ = fs::remove_file(&output);
            return Err(Error::Unsupported(format!(
                "jpegtran is unavailable: {error}"
            )));
        }
    };
    let _ = process;
    let bytes = fs::read(&output).map_err(|source| Error::Io {
        path: output.clone(),
        source,
    })?;
    let bytes = filter_markers(
        &bytes,
        options.marker_option,
        options.custom_markers,
        options.write_jfif || options.set_dpi,
        options.set_dpi.then_some(options.dpi),
    )?;
    fs::write(&output, bytes).map_err(|source| Error::Io {
        path: output.clone(),
        source,
    })?;
    replace_file(&output, path)?;
    if options.current_date {
        set_modified_time(path, SystemTime::now())?;
    } else if options.exif_date
        && let Some(date) = metadata.and_then(|metadata| {
            metadata
                .fields
                .iter()
                .find(|field| matches!(field.name.as_str(), "DateTimeOriginal" | "DateTime"))
                .and_then(|field| parse_exif_date(&field.value))
        })
    {
        set_modified_time(path, date)?;
    }
    Ok(())
}

fn orientation(value: &str) -> Option<Transformation> {
    let value = value.trim();
    if let Ok(number) = value.parse::<u8>() {
        return match number {
            1 => Some(Transformation::None),
            2 => Some(Transformation::Horizontal),
            3 => Some(Transformation::Rotate180),
            4 => Some(Transformation::Vertical),
            5 => Some(Transformation::Transpose),
            6 => Some(Transformation::Rotate90),
            7 => Some(Transformation::Transverse),
            8 => Some(Transformation::Rotate270),
            _ => None,
        };
    }
    match value.to_ascii_lowercase().as_str() {
        "top-left" | "top left" => Some(Transformation::None),
        "top-right" | "top right" => Some(Transformation::Horizontal),
        "bottom-right" | "bottom right" => Some(Transformation::Rotate180),
        "bottom-left" | "bottom left" => Some(Transformation::Vertical),
        "left-top" | "left top" => Some(Transformation::Transpose),
        "right-top" | "right top" => Some(Transformation::Rotate90),
        "right-bottom" | "right bottom" => Some(Transformation::Transverse),
        "left-bottom" | "left bottom" => Some(Transformation::Rotate270),
        _ => None,
    }
}

fn filter_markers(
    bytes: &[u8],
    marker_option: u8,
    custom_mask: u8,
    write_jfif: bool,
    dpi: Option<u32>,
) -> Result<Vec<u8>> {
    if !bytes.starts_with(&[0xff, 0xd8]) {
        return Err(Error::Decode("invalid JPEG output".into()));
    }
    let mut output = vec![0xff, 0xd8];
    let mut offset = 2_usize;
    let mut found_jfif = false;
    while offset < bytes.len() {
        if bytes[offset] != 0xff || offset + 4 > bytes.len() {
            return Err(Error::Decode("invalid JPEG marker boundary".into()));
        }
        let marker = bytes[offset + 1];
        if marker == 0xda || marker == 0xd9 {
            output.extend_from_slice(&bytes[offset..]);
            break;
        }
        if marker == 0x01 || (0xd0..=0xd7).contains(&marker) {
            output.extend_from_slice(&bytes[offset..offset + 2]);
            offset += 2;
            continue;
        }
        let length = u16::from_be_bytes([bytes[offset + 2], bytes[offset + 3]]) as usize;
        if length < 2 || offset + 2 + length > bytes.len() {
            return Err(Error::Decode("truncated JPEG marker".into()));
        }
        let end = offset + 2 + length;
        let payload = &bytes[offset + 4..end];
        let category = match marker {
            0xfe => 1,
            0xe1 if payload.starts_with(b"Exif\0\0") => 2,
            0xed if payload.starts_with(b"Photoshop 3.0") => 4,
            0xe0..=0xef => 8,
            _ => 16,
        };
        let is_jfif = marker == 0xe0 && payload.starts_with(b"JFIF\0");
        let keep = if is_jfif {
            write_jfif
        } else {
            match marker_option {
                0 => true,
                1 => category == 16,
                2 => custom_mask & category != 0 || category == 16,
                _ => return Err(Error::Invalid("invalid JPEG marker option".into())),
            }
        };
        if keep {
            let mut segment = bytes[offset..end].to_vec();
            if is_jfif {
                found_jfif = true;
                if let Some(dpi) = dpi {
                    if payload.len() < 12 {
                        return Err(Error::Decode("truncated JFIF segment".into()));
                    }
                    segment[11] = 1;
                    segment[12..14]
                        .copy_from_slice(&(dpi.min(u16::MAX as u32) as u16).to_be_bytes());
                    segment[14..16]
                        .copy_from_slice(&(dpi.min(u16::MAX as u32) as u16).to_be_bytes());
                }
            }
            output.extend_from_slice(&segment);
        }
        offset = end;
    }
    if write_jfif && !found_jfif {
        let dpi = dpi.unwrap_or(72).min(u16::MAX as u32) as u16;
        let mut segment = vec![0xff, 0xe0, 0, 16];
        segment.extend_from_slice(b"JFIF\0");
        segment.extend_from_slice(&[1, 1, 1]);
        segment.extend_from_slice(&dpi.to_be_bytes());
        segment.extend_from_slice(&dpi.to_be_bytes());
        segment.extend_from_slice(&[0, 0]);
        output.splice(2..2, segment);
    }
    Ok(output)
}

fn parse_exif_date(value: &str) -> Option<SystemTime> {
    let text = value.trim_matches(|character| character == '"' || character == ' ');
    let date = text.get(..19)?;
    let year = parse_number(&date[0..4])? as i64;
    let month = parse_number(&date[5..7])? as i64;
    let day = parse_number(&date[8..10])? as i64;
    let hour = parse_number(&date[11..13])? as i64;
    let minute = parse_number(&date[14..16])? as i64;
    let second = parse_number(&date[17..19])? as i64;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let adjusted_year = year - i64::from(month <= 2);
    let era = if adjusted_year >= 0 {
        adjusted_year
    } else {
        adjusted_year - 399
    } / 400;
    let year_of_era = adjusted_year - era * 400;
    let month_prime = month + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second;
    if seconds >= 0 {
        Some(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds as u64))
    } else {
        SystemTime::UNIX_EPOCH.checked_sub(Duration::from_secs(seconds.unsigned_abs()))
    }
}

fn parse_number(value: &str) -> Option<u32> {
    value.parse().ok()
}

fn set_modified_time(path: &Path, time: SystemTime) -> Result<()> {
    let file = fs::File::options()
        .write(true)
        .open(path)
        .map_err(|source| Error::Io {
            path: path.to_owned(),
            source,
        })?;
    file.set_times(fs::FileTimes::new().set_modified(time))
        .map_err(|source| Error::Io {
            path: path.to_owned(),
            source,
        })
}

fn temporary_path(path: &Path, role: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .expect("system clock after Unix epoch")
        .as_nanos();
    path.with_extension(format!("{role}-{}-{nonce}.tmp", std::process::id()))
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
                    "could not install transformed JPEG ({error}) or restore the original ({restore_error})"
                )));
            }
            Err(Error::Encode(error.to_string()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fv_core::Image;

    fn temp_file() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("iv-jpeg-{}-{nonce}.jpg", std::process::id()));
        fv_core::save(&path, &Image::solid(2, 1, [10, 20, 30, 255]).unwrap()).unwrap();
        path
    }

    #[test]
    fn rotation_is_lossless_and_changes_dimensions() {
        let path = temp_file();
        transform(
            &path,
            &JpegOptions {
                transformation: Transformation::Rotate90,
                ..JpegOptions::default()
            },
        )
        .unwrap();
        let image = fv_core::load(&path).unwrap();
        assert_eq!(image.dimensions(), (1, 2));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn custom_marker_filter_removes_unselected_application_data() {
        let path = temp_file();
        let mut bytes = fs::read(&path).unwrap();
        bytes.splice(2..2, [0xff, 0xef, 0, 4, b'x', b'y']);
        fs::write(&path, bytes).unwrap();
        transform(
            &path,
            &JpegOptions {
                marker_option: 2,
                custom_markers: 0,
                ..JpegOptions::default()
            },
        )
        .unwrap();
        let bytes = fs::read(&path).unwrap();
        assert!(!bytes.windows(2).any(|window| window == [0xff, 0xef]));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn unsupported_thumbnail_update_preserves_original() {
        let path = temp_file();
        let original = fs::read(&path).unwrap();
        assert!(
            transform(
                &path,
                &JpegOptions {
                    update_exif_thumbnail: true,
                    ..JpegOptions::default()
                }
            )
            .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), original);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn exif_date_conversion_handles_leap_day() {
        let date = parse_exif_date("2024:02:29 12:00:00").unwrap();
        assert_eq!(
            date.duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
            1_709_208_000
        );
    }
}
