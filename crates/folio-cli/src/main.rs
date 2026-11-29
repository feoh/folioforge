use std::env;

fn main() {
    let mut args = env::args_os();
    let _program = args.next();

    match args.next().as_deref() {
        Some(arg) if arg == "--version" || arg == "-V" => {
            println!("folioforge {}", env!("CARGO_PKG_VERSION"));
        }
        Some(arg) if arg == "--help" || arg == "-h" => {
            println!(
                "folioforge {}\n\nUsage: folioforge [OPTIONS] [FILE]\n\nOptions:\n  -h, --help     Print help\n  -V, --version  Print version",
                env!("CARGO_PKG_VERSION")
            );
        }
        Some(_) => {
            eprintln!("conversion commands are not implemented yet; use --help");
            std::process::exit(2);
        }
        None => {
            eprintln!("no input specified; use --help");
            std::process::exit(2);
        }
    }
}
