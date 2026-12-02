use wv_core::{Error, Result};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanDevice {
    pub id: String,
    pub description: String,
}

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

#[derive(Debug, Clone)]
pub struct ScanOptions {
    pub device: String,
    pub resolution: u32,
    pub mode: ScanMode,
    pub timeout: Duration,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            device: String::new(),
            resolution: 100,
            mode: ScanMode::Color,
            timeout: Duration::from_secs(60),
        }
    }
}

pub fn list_devices() -> Result<Vec<ScanDevice>> {
    let output = bounded(Command::new("scanimage").arg("-L"), Duration::from_secs(30))?;
    if !output.status.success() {
        return Err(Error::Unsupported(format!(
            "SANE could not enumerate scanners: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(parse_devices(&String::from_utf8_lossy(&output.stdout)))
}

pub struct ScanOutcome {
    pub path: PathBuf,
    pub ignored_options: Vec<&'static str>,
}

pub fn scan(output_path: &Path, options: &ScanOptions) -> Result<ScanOutcome> {
    validate(options)?;
    let mut include_resolution = true;
    let mut include_mode = true;
    let mut ignored_options = Vec::new();
    for _ in 0..3 {
        let output = match scan_attempt(output_path, options, include_resolution, include_mode) {
            Ok(output) => output,
            Err(error) => {
                let _ = fs::remove_file(output_path);
                return Err(error);
            }
        };
        if output.status.success() {
            let metadata = fs::metadata(output_path).map_err(|source| Error::Io {
                path: output_path.to_owned(),
                source,
            })?;
            if metadata.len() == 0 {
                let _ = fs::remove_file(output_path);
                return Err(Error::Decode("SANE produced an empty scan".into()));
            }
            return Ok(ScanOutcome {
                path: output_path.to_owned(),
                ignored_options,
            });
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        if include_resolution && stderr.contains("unrecognized option '--resolution'") {
            include_resolution = false;
            ignored_options.push("resolution");
            continue;
        }
        if include_mode && stderr.contains("unrecognized option '--mode'") {
            include_mode = false;
            ignored_options.push("mode");
            continue;
        }
        let _ = fs::remove_file(output_path);
        return Err(Error::Decode(format!(
            "SANE scan failed: {}",
            stderr.trim()
        )));
    }
    let _ = fs::remove_file(output_path);
    Err(Error::Decode(
        "SANE rejected all scan option variants".into(),
    ))
}

fn scan_attempt(
    output_path: &Path,
    options: &ScanOptions,
    include_resolution: bool,
    include_mode: bool,
) -> Result<std::process::Output> {
    let mut command = Command::new("scanimage");
    command.arg("-d").arg(&options.device).arg("--format=png");
    if include_resolution {
        command
            .arg("--resolution")
            .arg(options.resolution.to_string());
    }
    if include_mode {
        command.arg("--mode").arg(options.mode.argument());
    }
    command.arg("-o").arg(output_path);
    bounded(&mut command, options.timeout)
}

fn validate(options: &ScanOptions) -> Result<()> {
    if options.device.is_empty() || options.device.contains('\0') {
        return Err(Error::Invalid("a SANE device is required".into()));
    }
    if options.resolution == 0 || options.timeout.is_zero() {
        return Err(Error::Invalid(
            "scan resolution and timeout must be positive".into(),
        ));
    }
    Ok(())
}

fn bounded(command: &mut Command, timeout: Duration) -> Result<std::process::Output> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| Error::Unsupported(format!("SANE scanimage is unavailable: {error}")))?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|error| Error::Invalid(format!("could not wait for scanimage: {error}")))?
        {
            break status;
        }
        if start.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::Invalid("SANE scanimage timed out".into()));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    if let Some(mut pipe) = child.stdout.take() {
        pipe.read_to_end(&mut stdout)
            .map_err(|error| Error::Invalid(format!("could not read scanimage output: {error}")))?;
    }
    if let Some(mut pipe) = child.stderr.take() {
        pipe.read_to_end(&mut stderr)
            .map_err(|error| Error::Invalid(format!("could not read scanimage errors: {error}")))?;
    }
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

fn parse_devices(output: &str) -> Vec<ScanDevice> {
    output
        .lines()
        .filter_map(|line| {
            let start = line.find("device `")? + 8;
            let tail = &line[start..];
            let end = tail.find('\'')?;
            let id = tail[..end].to_owned();
            let description = tail[end + 1..]
                .trim_start()
                .strip_prefix("is a ")
                .unwrap_or_default()
                .to_owned();
            Some(ScanDevice { id, description })
        })
        .collect()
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
