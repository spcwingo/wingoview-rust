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
/// host used as a compatibility reference for IrfanView's PsHost plugin (and FreeView).
#[cfg(windows)]
pub fn apply_filter(host: &Path, filter: &Path, input: &Path, output: &Path) -> Result<()> {
    windows::apply_filter(host, filter, input, output)
}

#[cfg(not(windows))]
pub fn apply_filter(host: &Path, filter: &Path, input: &Path, output: &Path) -> Result<()> {
    // Try to run via Wine if WINEPREFIX is set
    if std::env::var("WINEPREFIX").is_ok() {
        // Find wine binary
        let wine = std::env::var("WINE").unwrap_or_else(|_| "wine".to_string());
        let wine_path = Path::new(&wine);
        // Find runner (fv_8bf.exe)
        let runner = std::env::current_exe()
            .ok()
            .and_then(|p| p.with_file_name("fv_8bf.exe").into_os_string().into_string().ok())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("fv_8bf.exe"));
        
        return crate::process::apply_filter_via_wine(
            wine_path,
            &runner,
            host,
            filter,
            input,
            output,
        );
    }
    
    Err(Error::Unsupported(
        "8BF filters require the Windows fv_8bf executable, directly or through Wine (set WINEPREFIX)".into(),
    ))
}

use std::path::PathBuf;

pub fn run_from_args(arguments: impl IntoIterator<Item = OsString>) -> Result<()> {
    let arguments = arguments.into_iter().collect::<Vec<_>>();
    if arguments.len() != 4 {
        return Err(Error::Invalid(
            "usage: fv_8bf <pspiHost.dll> <filter.8bf> <input.bmp> <output.bmp>".into(),
        ));
    }
    apply_filter(
        Path::new(&arguments[0]),
        Path::new(&arguments[1]),
        Path::new(&arguments[2]),
        Path::new(&arguments[3]),
    )
}