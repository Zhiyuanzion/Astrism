fn main() {
    println!("cargo:rerun-if-changed=tauri.conf.json");
    println!("cargo:rerun-if-changed=icons/icon-light.ico");
    println!("cargo:rerun-if-changed=icons/icon-light.png");
    tauri_build::build()
}
