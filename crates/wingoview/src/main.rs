fn main() {
    std::process::exit(wingoview::run(std::env::args_os().skip(1)));
}
