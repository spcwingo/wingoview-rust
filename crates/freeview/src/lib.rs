pub mod cli;

use std::ffi::OsString;

pub fn run(arguments: impl IntoIterator<Item = OsString>) -> i32 {
    let arguments: Vec<OsString> = arguments.into_iter().collect();
    let silent = arguments.iter().any(|argument| argument == "/silent");
    match execute(arguments) {
        Ok(()) => 0,
        Err(error) => {
            if !silent {
                eprintln!("FreeView: {error}");
            }
            match error {
                fv_core::Error::Decode(_) | fv_core::Error::Io { .. } => 1,
                _ => 2,
            }
        }
    }
}

fn execute(arguments: Vec<OsString>) -> fv_core::Result<()> {
    let executable = std::env::current_exe().map_err(|source| fv_core::Error::Io {
        path: std::path::PathBuf::from("<current executable>"),
        source,
    })?;
    let Some(program) = fv_slideshow::EmbeddedProgram::read(&executable)? else {
        return cli::run(arguments);
    };
    let extracted = program.extract()?;
    cli::run(extracted.arguments())
}
