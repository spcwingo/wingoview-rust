fn main() {
    if let Err(error) = fv_8bf::run_from_args(std::env::args_os().skip(1)) {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
