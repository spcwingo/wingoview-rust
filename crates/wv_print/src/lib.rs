use wv_core::{Error, Image, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone)]
pub struct PrintOptions {
    pub destination: Option<String>,
    pub copies: u16,
    pub fit_to_page: bool,
    pub hold: bool,
    pub title: String,
}

impl Default for PrintOptions {
    fn default() -> Self {
        Self {
            destination: None,
            copies: 1,
            fit_to_page: true,
            hold: false,
            title: "WingoView image".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintJob {
    pub id: String,
}

pub fn print_image(image: &Image, options: &PrintOptions) -> Result<PrintJob> {
    validate(options)?;
    let path = temporary_pdf_path();
    if let Err(error) = wv_document::write_pdf(&path, std::slice::from_ref(image)) {
        let _ = fs::remove_file(&path);
        return Err(error);
    }
    let result = submit(&path, options);
    let _ = fs::remove_file(&path);
    result
}

pub fn print_path(path: &Path, options: &PrintOptions) -> Result<PrintJob> {
    validate(options)?;
    submit(path, options)
}

pub fn cancel(job_id: &str) -> Result<()> {
    if job_id.is_empty() || job_id.contains(['\0', '\r', '\n']) {
        return Err(Error::Invalid("invalid CUPS job identifier".into()));
    }
    let output = Command::new("cancel")
        .arg(job_id)
        .output()
        .map_err(|error| Error::Unsupported(format!("CUPS cancel is unavailable: {error}")))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(Error::Invalid(format!(
            "could not cancel print job {job_id}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }
}

fn submit(path: &Path, options: &PrintOptions) -> Result<PrintJob> {
    let mut command = Command::new("lp");
    command
        .arg("-n")
        .arg(options.copies.to_string())
        .arg("-t")
        .arg(&options.title);
    if let Some(destination) = &options.destination {
        command.arg("-d").arg(destination);
    }
    if options.fit_to_page {
        command.arg("-o").arg("fit-to-page");
    }
    if options.hold {
        command.arg("-o").arg("hold");
    }
    let output = command
        .arg(path)
        .output()
        .map_err(|error| Error::Unsupported(format!("CUPS lp is unavailable: {error}")))?;
    if !output.status.success() {
        return Err(Error::Encode(format!(
            "CUPS could not print {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    let response = String::from_utf8_lossy(&output.stdout);
    let id = response
        .split("request id is ")
        .nth(1)
        .and_then(|tail| tail.split_whitespace().next())
        .filter(|id| !id.is_empty())
        .ok_or_else(|| Error::Encode(format!("could not parse CUPS response: {response}")))?;
    Ok(PrintJob { id: id.to_owned() })
}

fn validate(options: &PrintOptions) -> Result<()> {
    if options.copies == 0 {
        return Err(Error::Invalid("print copies must be positive".into()));
    }
    if options.title.contains(['\0', '\r', '\n'])
        || options
            .destination
            .as_deref()
            .is_some_and(|destination| destination.contains(['\0', '\r', '\n']))
    {
        return Err(Error::Invalid(
            "print fields cannot contain NUL or newlines".into(),
        ));
    }
    Ok(())
}

fn temporary_pdf_path() -> PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system clock after Unix epoch")
        .as_nanos();
    std::env::temp_dir().join(format!("iv-print-{}-{nonce}.pdf", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_copies_and_invalid_fields_are_rejected() {
        let image = Image::solid(1, 1, [0, 0, 0, 255]).unwrap();
        assert!(
            print_image(
                &image,
                &PrintOptions {
                    copies: 0,
                    ..PrintOptions::default()
                }
            )
            .is_err()
        );
        assert!(
            print_image(
                &image,
                &PrintOptions {
                    title: "bad\ntitle".into(),
                    ..PrintOptions::default()
                }
            )
            .is_err()
        );
        assert!(cancel("bad\njob").is_err());
    }
}
