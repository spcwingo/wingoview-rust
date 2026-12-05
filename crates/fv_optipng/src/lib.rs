use fv_core::{Error, Image, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(all(windows, feature = "legacy-export"))]
fv_plugin_api::export_get_plugin_info!("PNG");

pub fn optimize(path: &Path) -> Result<()> {
    if !path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
    {
        return Err(Error::Unsupported("OptiPNG requires a PNG input".into()));
    }
    let output = temporary_path(path);
    oxipng::optimize(
        &oxipng::InFile::Path(path.to_owned()),
        &oxipng::OutFile::Path {
            path: Some(output.clone()),
            preserve_attrs: true,
        },
        &oxipng::Options::default(),
    )
    .map_err(|error| Error::Encode(error.to_string()))?;
    replace_file(&output, path)
}

fn temporary_path(path: &Path) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock after Unix epoch")
        .as_nanos();
    path.with_extension(format!("optimized-{}-{nonce}.png", std::process::id()))
}

fn replace_file(output: &Path, destination: &Path) -> Result<()> {
    let backup = destination.with_extension(format!("backup-{}.png", std::process::id()));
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
                    "could not install optimized PNG ({error}) or restore the original ({restore_error})"
                )));
            }
            Err(Error::Encode(error.to_string()))
        }
    }
}

/// Optimize an Image and save to a file path
pub fn optimize_to_file(image: &Image, destination: &Path) -> Result<()> {
    let temp_dir = std::env::temp_dir();
    let temp_path = temp_dir.join(format!("fv-optipng-{}.png", std::process::id()));
    fv_core::save(&temp_path, image)?;
    optimize(&temp_path)?;
    std::fs::rename(&temp_path, destination).map_err(|e| Error::Io {
        path: destination.to_path_buf(),
        source: e,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fv_core::Image;

    #[test]
    fn optimization_preserves_every_pixel() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("iv-optipng-{}-{nonce}.png", std::process::id()));
        let image = Image::new(2, 1, vec![1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        fv_core::save(&path, &image).unwrap();
        optimize(&path).unwrap();
        assert_eq!(fv_core::load(&path).unwrap(), image);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn non_png_input_is_rejected() {
        assert!(optimize(Path::new("image.jpg")).is_err());
    }
}
