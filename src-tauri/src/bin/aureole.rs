fn main() {
    if let Err(e) = astrism_lib::run_aureole_tui() {
        eprintln!("Aureole: {}", e);
        std::process::exit(1);
    }
}
