use wv_core::{Error, Result};
use std::path::Path;
use std::process::Command;

pub fn recognize(path: &Path, language: &str) -> Result<String> {
    validate_language(language)?;
    let output = Command::new("tesseract")
        .arg(path)
        .arg("stdout")
        .arg("-l")
        .arg(language)
        .output()
        .map_err(|error| Error::Unsupported(format!("Tesseract is unavailable: {error}")))?;
    if !output.status.success() {
        return Err(Error::Unsupported(format!(
            "Tesseract could not read {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn languages() -> Result<Vec<String>> {
    let output = Command::new("tesseract")
        .arg("--list-langs")
        .output()
        .map_err(|error| Error::Unsupported(format!("Tesseract is unavailable: {error}")))?;
    if !output.status.success() {
        return Err(Error::Unsupported(format!(
            "Tesseract could not list languages: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("List of available languages"))
        .map(str::to_owned)
        .collect())
}

fn validate_language(language: &str) -> Result<()> {
    if language.is_empty()
        || language.len() > 64
        || !language.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '+')
        })
    {
        return Err(Error::Invalid("invalid OCR language identifier".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_languages_are_rejected_before_process_launch() {
        assert!(recognize(Path::new("image.png"), "eng;rm").is_err());
        assert!(recognize(Path::new("image.png"), "").is_err());
    }

    #[test]
    fn missing_image_returns_tesseract_error() {
        let path = std::env::temp_dir().join(format!("iv-ocr-missing-{}.png", std::process::id()));
        assert!(recognize(&path, "eng").is_err());
    }

    #[test]
    fn installed_languages_are_enumerated() {
        assert!(
            languages()
                .unwrap()
                .iter()
                .any(|language| language == "eng")
        );
    }
}
