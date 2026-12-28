fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--serve") {
        match cpz_beam::server::config_from_args(&args[1..]) {
            Ok(cfg) => std::process::exit(cpz_beam::server::run(cfg)),
            Err(message) => {
                println!("error {message}");
                std::process::exit(2);
            }
        }
    }
    gh0st_app::run(cpz_beam::app::App::new());
}
