use fv_slideshow::{SlideshowOptions, create_standalone};
use std::path::PathBuf;

fn main() {
    if let Err(error) = run() {
        eprintln!("fv_slideshow_create: {error}");
        std::process::exit(2);
    }
}

fn run() -> fv_core::Result<()> {
    let arguments = std::env::args_os().skip(1).collect::<Vec<_>>();
    if arguments.len() < 6 {
        eprintln!(
            "Usage: fv_slideshow_create <player> <output> <interval_ms> <fullscreen:0|1> <close:0|1> <image>..."
        );
        std::process::exit(2);
    }
    let interval_ms = parse_number(&arguments[2], "interval")?;
    let fullscreen = parse_bool(&arguments[3], "fullscreen")?;
    let close_after = parse_bool(&arguments[4], "close")?;
    let inputs = arguments[5..].iter().map(PathBuf::from).collect::<Vec<_>>();
    create_standalone(
        &PathBuf::from(&arguments[0]),
        &inputs,
        &PathBuf::from(&arguments[1]),
        SlideshowOptions {
            interval_ms,
            fullscreen,
            close_after,
        },
    )
}

fn parse_number(value: &std::ffi::OsStr, name: &str) -> fv_core::Result<u64> {
    value
        .to_str()
        .and_then(|value| value.parse::<u64>().ok())
        .ok_or_else(|| fv_core::Error::Invalid(format!("invalid {name}")))
}

fn parse_bool(value: &std::ffi::OsStr, name: &str) -> fv_core::Result<bool> {
    match parse_number(value, name)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(fv_core::Error::Invalid(format!(
            "invalid {name}; expected 0 or 1"
        ))),
    }
}
