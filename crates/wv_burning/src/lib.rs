use wv_core::{Error, Result};
use std::fs;
use std::path::Path;
use std::process::Command;

pub fn create_iso(output: &Path, inputs: &[std::path::PathBuf]) -> Result<()> {
    if inputs.is_empty() {
        return Err(Error::Invalid(
            "at least one file is required for a disc image".into(),
        ));
    }
    let output_result = Command::new("xorriso")
        .arg("-as")
        .arg("mkisofs")
        .arg("-r")
        .arg("-J")
        .arg("-joliet-long")
        .arg("-V")
        .arg("IRFANVIEW")
        .arg("-o")
        .arg(output)
        .args(inputs)
        .output()
        .map_err(|error| Error::Unsupported(format!("xorriso is unavailable: {error}")))?;
    if !output_result.status.success() {
        let _ = fs::remove_file(output);
        return Err(Error::Encode(format!(
            "could not create disc image: {}",
            String::from_utf8_lossy(&output_result.stderr).trim()
        )));
    }
    let metadata = fs::metadata(output).map_err(|source| Error::Io {
        path: output.to_owned(),
        source,
    })?;
    if metadata.len() == 0 {
        let _ = fs::remove_file(output);
        return Err(Error::Encode("xorriso produced an empty disc image".into()));
    }
    Ok(())
}

pub fn burn_iso(iso: &Path, device: &str, simulate: bool) -> Result<()> {
    if device.is_empty() || !device.starts_with("/dev/") || device.contains(['\0', '\r', '\n']) {
        return Err(Error::Invalid("a /dev/ optical drive is required".into()));
    }
    if !iso.is_file() {
        return Err(Error::Invalid(format!(
            "ISO image does not exist: {}",
            iso.display()
        )));
    }
    let mut command = Command::new("xorriso");
    command.arg("-as").arg("cdrecord").arg("-v");
    if simulate {
        command.arg("-dummy");
    }
    let output = command
        .arg(format!("dev={device}"))
        .arg("-eject")
        .arg(iso)
        .output()
        .map_err(|error| Error::Unsupported(format!("xorriso is unavailable: {error}")))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(Error::Encode(format!(
            "disc burning failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_contains_the_selected_files() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory =
            std::env::temp_dir().join(format!("iv-burning-{}-{nonce}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let first = directory.join("first.png");
        let second = directory.join("second.png");
        let output = directory.join("images.iso");
        fs::write(&first, b"first").unwrap();
        fs::write(&second, b"second").unwrap();
        create_iso(&output, &[first, second]).unwrap();
        let listing = Command::new("xorriso")
            .arg("-indev")
            .arg(&output)
            .arg("-ls")
            .arg("/")
            .output()
            .unwrap();
        assert!(listing.status.success());
        let listing = String::from_utf8_lossy(&listing.stdout);
        assert!(listing.contains("first.png"));
        assert!(listing.contains("second.png"));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn invalid_device_and_missing_iso_are_rejected() {
        assert!(burn_iso(Path::new("/tmp/missing.iso"), "not-a-device", true).is_err());
        assert!(burn_iso(Path::new("/tmp/missing.iso"), "/dev/sr0", true).is_err());
    }
}
