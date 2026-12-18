//! HUD de serie propios de quien compila (`local/huds.json`, fuera de git): si el archivo
//! está, entran en el programa (`cfg(local_huds)`); si no, solo viene el básico. Con
//! `YAP_PUBLIC` (la pone `tools/installer.ps1`) no entran nunca: no van en el instalable.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(local_huds)");
    println!("cargo::rerun-if-changed=local/huds.json");
    println!("cargo::rerun-if-env-changed=YAP_PUBLIC");
    let public = std::env::var_os("YAP_PUBLIC").is_some();
    if !public && std::path::Path::new("local/huds.json").is_file() {
        println!("cargo::rustc-cfg=local_huds");
    }
}
