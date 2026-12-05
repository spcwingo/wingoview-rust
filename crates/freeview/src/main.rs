fn main() {
    std::process::exit(freeview::run(std::env::args_os().skip(1)));
}
