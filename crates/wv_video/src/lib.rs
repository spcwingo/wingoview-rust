use wv_core::{Error, Image, LoadOptions, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};

#[derive(Debug, Clone)]
pub struct ExportOptions {
    pub crf: u8,
    pub preset: &'static str,
    pub audio_bitrate_kbps: u32,
    pub dimensions: Option<(u32, u32)>,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            crf: 23,
            preset: "veryfast",
            audio_bitrate_kbps: 128,
            dimensions: None,
        }
    }
}

pub struct VideoPlayer {
    child: Child,
}

impl VideoPlayer {
    pub fn try_wait(&mut self) -> Result<Option<ExitStatus>> {
        self.child
            .try_wait()
            .map_err(|error| Error::Invalid(format!("could not inspect video player: {error}")))
    }
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
pub fn play(path: &Path) -> Result<VideoPlayer> {
    let title = format!(
        "WingoView - {}",
        path.file_name()
            .map(|name| name.to_string_lossy())
            .unwrap_or_else(|| "video".into())
    );
    let child = Command::new("ffplay")
        .arg("-v")
        .arg("error")
        .arg("-autoexit")
        .arg("-x")
        .arg("640")
        .arg("-y")
        .arg("480")
        .arg("-window_title")
        .arg(title)
        .arg(path)
        .spawn()
        .map_err(|error| Error::Unsupported(format!("FFplay is unavailable: {error}")))?;
    Ok(VideoPlayer { child })
}

pub fn probe_duration(path: &Path) -> Result<f64> {
    let output = Command::new("ffprobe")
        .arg("-v")
        .arg("error")
        .arg("-show_entries")
        .arg("format=duration")
        .arg("-of")
        .arg("default=noprint_wrappers=1:nokey=1")
        .arg(path)
        .output()
        .map_err(|error| Error::Unsupported(format!("FFprobe is unavailable: {error}")))?;
    if !output.status.success() {
        return Err(Error::Decode(format!(
            "FFprobe could not inspect {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    let duration = String::from_utf8_lossy(&output.stdout);
    duration
        .trim()
        .parse::<f64>()
        .map_err(|_| Error::Decode(format!("invalid video duration for {}", path.display())))
}

pub fn extract_frame(path: &Path, seconds: f64, options: &LoadOptions) -> Result<Image> {
    if !seconds.is_finite() || seconds < 0.0 {
        return Err(Error::Invalid(
            "video frame time must be finite and nonnegative".into(),
        ));
    }
    let output = Command::new("ffmpeg")
        .arg("-v")
        .arg("error")
        .arg("-ss")
        .arg(format!("{seconds}"))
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
    if !output.status.success() {
        return Err(Error::Decode(format!(
            "FFmpeg could not extract a frame from {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    if output.stdout.is_empty() {
        return Err(Error::Decode(format!(
            "no video frame at {seconds}s in {}",
            path.display()
        )));
    }
    wv_core::decode_with_options(&output.stdout, options)
}

pub fn export(input: &Path, output: &Path, options: &ExportOptions) -> Result<()> {
    if options.crf > 51 || options.audio_bitrate_kbps == 0 {
        return Err(Error::Invalid(
            "invalid video or audio encoding quality".into(),
        ));
    }
    if options
        .dimensions
        .is_some_and(|(width, height)| width == 0 || height == 0)
    {
        return Err(Error::Invalid("video dimensions must be positive".into()));
    }
    let mut command = Command::new("ffmpeg");
    command
        .arg("-v")
        .arg("error")
        .arg("-y")
        .arg("-i")
        .arg(input)
        .arg("-map")
        .arg("0:v:0")
        .arg("-map")
        .arg("0:a?")
        .arg("-c:v")
        .arg("libx264")
        .arg("-preset")
        .arg(options.preset)
        .arg("-crf")
        .arg(options.crf.to_string())
        .arg("-pix_fmt")
        .arg("yuv420p")
        .arg("-c:a")
        .arg("aac")
        .arg("-b:a")
        .arg(format!("{}k", options.audio_bitrate_kbps))
        .arg("-movflags")
        .arg("+faststart");
    if let Some((width, height)) = options.dimensions {
        command.arg("-vf").arg(format!("scale={width}:{height}"));
    }
    let process = command
        .arg(output)
        .output()
        .map_err(|error| Error::Unsupported(format!("FFmpeg is unavailable: {error}")))?;
    if !process.status.success() {
        return Err(Error::Encode(format!(
            "FFmpeg could not export {}: {}",
            output.display(),
            String::from_utf8_lossy(&process.stderr).trim()
        )));
    }
    let metadata = fs::metadata(output).map_err(|source| Error::Io {
        path: PathBuf::from(output),
        source,
    })?;
    if metadata.len() == 0 {
        return Err(Error::Encode("FFmpeg produced an empty video".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("iv-video-{}-{nonce}", std::process::id()));
        fs::create_dir(&path).unwrap();
        path
    }

    #[test]
    fn probe_extract_and_export_real_video() {
        let directory = temp_dir();
        let input = directory.join("input.mp4");
        let output = Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg("testsrc=size=16x16:rate=2")
            .args(["-t", "0.5", "-c:v", "libx264", "-pix_fmt", "yuv420p"])
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(probe_duration(&input).unwrap() >= 0.49);
        let frame = extract_frame(&input, 0.0, &LoadOptions::default()).unwrap();
        assert_eq!(frame.dimensions(), (16, 16));
        assert!(extract_frame(&input, 10.0, &LoadOptions::default()).is_err());
        let exported = directory.join("exported.mp4");
        export(
            &input,
            &exported,
            &ExportOptions {
                dimensions: Some((8, 8)),
                ..ExportOptions::default()
            },
        )
        .unwrap();
        assert!(probe_duration(&exported).unwrap() >= 0.49);
        assert_eq!(
            extract_frame(&exported, 0.0, &LoadOptions::default())
                .unwrap()
                .dimensions(),
            (8, 8)
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn invalid_video_and_options_are_rejected() {
        let directory = temp_dir();
        let input = directory.join("invalid.mp4");
        fs::write(&input, b"not video").unwrap();
        assert!(probe_duration(&input).is_err());
        assert!(extract_frame(&input, -1.0, &LoadOptions::default()).is_err());
        assert!(
            export(
                &input,
                &directory.join("output.mp4"),
                &ExportOptions {
                    crf: 52,
                    ..ExportOptions::default()
                }
            )
            .is_err()
        );
        fs::remove_dir_all(directory).unwrap();
    }
}
