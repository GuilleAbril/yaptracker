fn main() {
    // `tauri_build` mete el icono en el `.exe`, pero solo vuelve a hacerlo si cambia
    // `tauri.conf.json`: sin esto, un icono nuevo no entra hasta compilar desde cero.
    println!("cargo::rerun-if-changed=icons");
    tauri_build::build();
}
