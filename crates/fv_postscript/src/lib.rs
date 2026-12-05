use fv_core::{Error, Image, LoadOptions, Result};
use fv_plugin_api::{Codec, DecodeOptions};
use std::io::Write;
use std::process::{Command, Stdio};

pub struct PostscriptCodec;

impl Codec for PostscriptCodec {
    fn name(&self) -> &'static str {
        "PostScript"
    }

    fn formats(&self) -> &'static str {
        "PS EPS"
    }

    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        let page = options
            .page
            .checked_add(1)
            .ok_or_else(|| Error::Invalid("PostScript page index overflow".into()))?;
        let executable = if cfg!(windows) { "gswin64c" } else { "gs" };
        let mut child = Command::new(executable)
            .arg("-q")
            .arg("-dSAFER")
            .arg("-dNOPAUSE")
            .arg("-dBATCH")
            .arg("-dEPSCrop")
            .arg("-sDEVICE=pngalpha")
            .arg("-r72")
            .arg(format!("-dFirstPage={page}"))
            .arg(format!("-dLastPage={page}"))
            .arg("-sOutputFile=%stdout")
            .arg("-")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| Error::Unsupported(format!("Ghostscript is unavailable: {error}")))?;
        let write_result = child
            .stdin
            .take()
            .expect("piped Ghostscript stdin")
            .write_all(input);
        let output = child
            .wait_with_output()
            .map_err(|error| Error::Decode(format!("could not wait for Ghostscript: {error}")))?;
        write_result
            .map_err(|error| Error::Decode(format!("could not send PostScript: {error}")))?;
        if !output.status.success() {
            return Err(Error::Decode(format!(
                "Ghostscript could not render PostScript: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        fv_core::decode_with_options(
            &output.stdout,
            &LoadOptions {
                page: 0,
                allow_alpha: options.allow_alpha,
                background: options.background,
            },
        )
    }
}

#[cfg(all(windows, feature = "legacy-export"))]
fv_plugin_api::export_get_plugin_info!("PS EPS");

#[cfg(test)]
mod tests {
    use super::*;

    const DOCUMENT: &[u8] = b"%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 2 1\n%%Pages: 2\n%%Page: 1 1\n1 0 0 setrgbcolor 0 0 2 1 rectfill showpage\n%%Page: 2 2\n0 0 1 setrgbcolor 0 0 2 1 rectfill showpage\n%%EOF\n";

    #[test]
    fn selected_postscript_pages_render_at_72_dpi() {
        let first = PostscriptCodec
            .decode(DOCUMENT, &DecodeOptions::default())
            .unwrap();
        let second = PostscriptCodec
            .decode(
                DOCUMENT,
                &DecodeOptions {
                    page: 1,
                    ..DecodeOptions::default()
                },
            )
            .unwrap();
        assert_eq!(first.dimensions(), (2, 1));
        assert_eq!(second.dimensions(), (2, 1));
        assert!(
            first
                .as_rgba()
                .chunks_exact(4)
                .all(|pixel| pixel == [255, 0, 0, 255])
        );
        assert!(
            second
                .as_rgba()
                .chunks_exact(4)
                .all(|pixel| pixel == [0, 0, 255, 255])
        );
    }

    #[test]
    fn invalid_postscript_reports_an_error() {
        assert!(
            PostscriptCodec
                .decode(b"not PostScript", &DecodeOptions::default())
                .is_err()
        );
    }
}
