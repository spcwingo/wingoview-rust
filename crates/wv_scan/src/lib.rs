use wv_core::{Error, Result};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanDevice {
    pub id: String,
    pub description: String,
}

/// State of scan device enumeration
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanEnumerationState {
    Idle,
    Loading,
    Ready(Vec<ScanDevice>),
    Error(String),
}

impl Default for ScanEnumerationState {
    fn default() -> Self {
        Self::Idle
    }
}

/// Event for scan device enumeration completion
#[derive(Debug)]
pub struct ScanDevicesReady(pub Result<Vec<ScanDevice>, String>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanMode {
    Color,
    Gray,
    Lineart,
}

impl ScanMode {
    fn argument(self) -> &'static str {
        match self {
            Self::Color => "Color",
            Self::Gray => "Gray",
            Self::Lineart => "Lineart",
        }
    }
}

/// Scan options
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanOptions {
    pub device: String,
    pub mode: ScanMode,
    pub resolution: u32,
    pub area: Option<(u32, u32, u32, u32)>,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            device: String::new(),
            mode: ScanMode::Color,
            resolution: 300,
            area: None,
        }
    }
}

/// List available SANE devices
pub fn list_devices() -> Result<Vec<ScanDevice>> {
    let output = Command::new("scanimage")
        .arg("-L")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| Error::Io { path: PathBuf::from("scanimage"), source: e })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(Error::Invalid(format!("scanimage -L failed: {stderr}")));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_devices(&stdout))
}

/// Parse device list from scanimage -L output
fn parse_devices(output: &str) -> Vec<ScanDevice> {
    output
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if !line.starts_with("device `") {
                return None;
            }
            let tail = &line[8..]; // skip "device `"
            let end = tail.find("'")?;
            let id = tail[..end].to_owned();
            let tail = &tail[end + 1..];
            if !tail.starts_with(" is a ") {
                return None;
            }
            let description = tail[6..].trim().to_owned();
            Some(ScanDevice { id, description })
        })
        .collect()
}

/// Scan an image using SANE
pub fn scan<P: AsRef<Path>>(output_path: P, options: &ScanOptions) -> Result<()> {
    if options.device.is_empty() {
        return Err(Error::Invalid("No scan device specified".into()));
    }
    if options.resolution == 0 {
        return Err(Error::Invalid("Resolution must be > 0".into()));
    }

    let mut cmd = Command::new("scanimage");
    cmd.arg("--device-name").arg(&options.device);
    cmd.arg("--mode").arg(options.mode.argument());
    cmd.arg("--resolution").arg(options.resolution.to_string());
    cmd.arg("--format").arg("png");
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());

    let output = cmd.output().map_err(|e| Error::Io { path: PathBuf::from("scanimage"), source: e })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(Error::Invalid(format!("scanimage failed: {stderr}")));
    }

    fs::write(output_path, output.stdout).map_err(|e| Error::Io { path: PathBuf::from("output"), source: e })?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sane_device_listing_is_parsed() {
        let output = "noise\ndevice `v4l:/dev/video0' is a Noname virtual device\ndevice `airscan:e0:HP' is a HP scanner\n";
        let devices = parse_devices(output);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].id, "v4l:/dev/video0");
        assert_eq!(devices[1].description, "HP scanner");
    }

    #[test]
    fn scan_options_are_validated() {
        assert!(scan(Path::new("/tmp/invalid.png"), &ScanOptions::default()).is_err());
        assert!(
            scan(
                Path::new("/tmp/invalid.png"),
                &ScanOptions {
                    device: "v4l:/dev/video0".into(),
                    resolution: 0,
                    ..ScanOptions::default()
                }
            )
            .is_err()
        );
    }
}