pub mod cli;

use std::ffi::OsString;

pub fn run(arguments: impl IntoIterator<Item = OsString>) -> i32 {
    let arguments: Vec<OsString> = arguments.into_iter().collect();
    let silent = arguments.iter().any(|argument| argument == "/silent");
    match execute(arguments) {
        Ok(()) => 0,
        Err(error) => {
            if !silent {
                eprintln!("WingoView: {error}");
            }
            match error {
                wv_core::Error::Decode(_) | wv_core::Error::Io { .. } => 1,
                _ => 2,
            }
        }
    }
}

fn execute(arguments: Vec<OsString>) -> wv_core::Result<()> {
    let executable = std::env::current_exe().map_err(|source| wv_core::Error::Io {
        path: std::path::PathBuf::from("<current executable>"),
        source,
    })?;
    let Some(program) = wv_slideshow::EmbeddedProgram::read(&executable)? else {
        return cli::run(arguments);
    };
    let extracted = program.extract()?;
    cli::run(extracted.arguments())
}
