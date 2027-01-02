fn main() {
    let result = match std::env::args().nth(1).as_deref() { Some("--model-worker")=>aureole_core::model_worker::run_stdio(),Some("--worker")=>astrism_lib::run_aureole_worker(),_=>astrism_lib::run_aureole_tui() };
    if let Err(e) = result {
        eprintln!("Aureole: {}", e);
        std::process::exit(1);
    }
}
