mod bmp;
#[cfg(not(windows))]
mod process;
#[cfg(windows)]
mod windows;

pub use bmp::{BmpImage, decode_bmp, encode_bmp, read_bmp, write_bmp};
#[cfg(not(windows))]
pub use process::apply_filter_via_wine;

use std::ffi::OsString;
use std::path::Path;

#[derive(Debug)]
pub enum Error {
    Io {
        path: std::path::PathBuf,
        source: std::io::Error,
    },
    Invalid(String),
    Unsupported(String),
    Host {
        operation: &'static str,
        code: i32,
    },
    Cancelled,
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io { path, source } => write!(formatter, "{}: {source}", path.display()),
            Self::Invalid(message) => write!(formatter, "invalid input: {message}"),
            Self::Unsupported(message) => write!(formatter, "unsupported: {message}"),
            Self::Host { operation, code } => {
                write!(
                    formatter,
                    "8BF host operation {operation} failed with code {code}"
                )
            }
            Self::Cancelled => formatter.write_str("8BF filter cancelled"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Apply one Photoshop 8BF filter to an uncompressed 24-bit or 32-bit BMP.
///
/// The filter's own Windows dialog is shown when it requests one. Cancellation
/// leaves the output path untouched. The pspiHost backend is the MIT-licensed
/// host used as a compatibility reference for IrfanView's PsHost plugin (and WingoView).
#[cfg(windows)]
pub fn apply_filter(host: &Path, filter: &Path, input: &Path, output: &Path) -> Result<()> {
    windows::apply_filter(host, filter, input, output)
}

#[cfg(not(windows))]
pub fn apply_filter(_host: &Path, _filter: &Path, _input: &Path, _output: &Path) -> Result<()> {
    Err(Error::Unsupported(
        "8BF filters require the Windows wv_8bf executable, directly or through Wine".into(),
    ))
}

pub fn run_from_args(arguments: impl IntoIterator<Item = OsString>) -> Result<()> {
    let arguments = arguments.into_iter().collect::<Vec<_>>();
    if arguments.len() != 4 {
        return Err(Error::Invalid(
            "usage: wv_8bf <pspiHost.dll> <filter.8bf> <input.bmp> <output.bmp>".into(),
        ));
    }
    apply_filter(
        Path::new(&arguments[0]),
        Path::new(&arguments[1]),
        Path::new(&arguments[2]),
        Path::new(&arguments[3]),
    )
}
