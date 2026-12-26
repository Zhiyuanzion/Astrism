#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

fn main() {
    if let Some(success) = astrism_lib::run_acp_sidecar() {
        std::process::exit(if success { 0 } else { 1 });
    }
    astrism_lib::run()
}
