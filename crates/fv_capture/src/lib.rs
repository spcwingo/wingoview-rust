use fv_core::{Error, Image, LoadOptions, Result};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMode {
    FullScreen,
    ForegroundWindow,
    ForegroundClient,
    FixedRectangle {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    },
}

#[cfg(all(windows, feature = "legacy-export"))]
fv_plugin_api::export_get_plugin_info!("CAPTURE");

pub fn capture(mode: CaptureMode) -> Result<Image> {
    let mut command = Command::new("import");
    match mode {
        CaptureMode::FullScreen => {
            command.arg("-window").arg("root");
        }
        CaptureMode::ForegroundWindow | CaptureMode::ForegroundClient => {
            let window = active_window()?;
            command.arg("-window").arg(window);
            if mode == CaptureMode::ForegroundWindow {
                command.arg("-frame");
            }
        }
        CaptureMode::FixedRectangle {
            x,
            y,
            width,
            height,
        } => {
            if width == 0 || height == 0 {
                return Err(Error::Invalid("capture dimensions must be positive".into()));
            }
            command
                .arg("-window")
                .arg("root")
                .arg("-crop")
                .arg(format!("{width}x{height}{x:+}{y:+}"));
        }
    }
    let output = command.arg("png:-").output().map_err(|error| {
        Error::Unsupported(format!("ImageMagick import is unavailable: {error}"))
    })?;
    if !output.status.success() {
        return Err(Error::Unsupported(format!(
            "screen capture failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    fv_core::decode_with_options(&output.stdout, &LoadOptions::default())
}

fn active_window() -> Result<String> {
    let output = Command::new("xdotool")
        .arg("getactivewindow")
        .output()
        .map_err(|error| Error::Unsupported(format!("xdotool is unavailable: {error}")))?;
    if !output.status.success() {
        return Err(Error::Unsupported(format!(
            "could not find the active window: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    let window = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if window.is_empty() || !window.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(Error::Unsupported(
            "invalid active-window identifier".into(),
        ));
    }
    Ok(window)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_capture_has_exact_dimensions() {
        let image = capture(CaptureMode::FixedRectangle {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        })
        .unwrap();
        assert_eq!(image.dimensions(), (1, 1));
    }

    #[test]
    fn zero_sized_capture_is_rejected() {
        assert!(
            capture(CaptureMode::FixedRectangle {
                x: 0,
                y: 0,
                width: 0,
                height: 1,
            })
            .is_err()
        );
    }
}
