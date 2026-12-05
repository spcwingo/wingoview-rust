use crate::{Error, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn apply_filter_via_wine(
    wine: &Path,
    runner: &Path,
    host: &Path,
    filter: &Path,
    input: &Path,
    output: &Path,
) -> Result<()> {
    let winepath = winepath_command(wine);
    let runner = windows_path(&winepath, runner)?;
    let host = windows_path(&winepath, host)?;
    let filter = windows_path(&winepath, filter)?;
    let input = windows_path(&winepath, input)?;
    let output = windows_path(&winepath, output)?;
    let result = Command::new(wine)
        .arg(runner)
        .arg(host)
        .arg(filter)
        .arg(input)
        .arg(output)
        .env("WINEDEBUG", "-all")
        .output()
        .map_err(|source| Error::Io {
            path: wine.to_owned(),
            source,
        })?;
    if result.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&result.stderr);
    if stderr.contains("8BF filter cancelled") {
        return Err(Error::Cancelled);
    }
    let stdout = String::from_utf8_lossy(&result.stdout);
    Err(Error::Invalid(format!(
        "Wine 8BF runner exited with {}: {}{}{}",
        result.status,
        stderr.trim(),
        if stderr.trim().is_empty() || stdout.trim().is_empty() {
            ""
        } else {
            "; "
        },
        stdout.trim()
    )))
}

fn winepath_command(wine: &Path) -> PathBuf {
    if wine.components().count() == 1 {
        return PathBuf::from("winepath");
    }
    wine.with_file_name("winepath")
}

fn windows_path(winepath: &Path, path: &Path) -> Result<std::ffi::OsString> {
    let absolute = std::path::absolute(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    let result = Command::new(winepath)
        .arg("-w")
        .arg(&absolute)
        .output()
        .map_err(|source| Error::Io {
            path: winepath.to_owned(),
            source,
        })?;
    if !result.status.success() {
        return Err(Error::Invalid(format!(
            "winepath failed for {}: {}",
            absolute.display(),
            String::from_utf8_lossy(&result.stderr).trim()
        )));
    }
    let converted = String::from_utf8(result.stdout)
        .map_err(|_| Error::Invalid("winepath returned non-UTF-8 output".into()))?;
    let converted = converted.trim_end_matches(['\r', '\n']);
    if converted.is_empty() {
        return Err(Error::Invalid(format!(
            "winepath returned an empty path for {}",
            absolute.display()
        )));
    }
    Ok(converted.into())
}
