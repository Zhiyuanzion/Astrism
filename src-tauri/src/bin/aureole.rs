fn main() {
    let result = if std::env::args().nth(1).as_deref() == Some("--worker") { astrism_lib::run_aureole_worker() } else { astrism_lib::run_aureole_tui() };
    if let Err(e) = result {
        eprintln!("Aureole: {}", e);
        std::process::exit(1);
    }
}
