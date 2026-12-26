use std::{env, fmt::Write, fs, path::Path};

/// Alle *.json eines Ordners werden eingebaut. Wer ein Gerät beisteuert, legt nur seine Datei dazu.
fn sammle(ordner: &str, name: &str) -> String {
    println!("cargo:rerun-if-changed={ordner}");
    let mut dateien: Vec<_> = fs::read_dir(ordner).unwrap().map(|d| d.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    dateien.sort();
    let mut code = format!("pub const {name}: &[(&str, &str)] = &[\n");
    for d in dateien {
        let voll = fs::canonicalize(&d).unwrap();
        writeln!(code, "({:?}, include_str!({:?})),", d.file_stem().unwrap().to_str().unwrap(), voll.to_str().unwrap()).unwrap();
    }
    code + "];\n"
}

fn main() {
    let ziel = Path::new(&env::var("OUT_DIR").unwrap()).join("katalog.rs");
    fs::write(ziel, sammle("geraete", "GERAETE") + &sammle("geraete/familien", "FAMILIEN") + &sammle("geraete/tasten", "TASTEN")).unwrap();
    println!("cargo:rerun-if-changed=sprachen");
    let uebersetzt = slint_build::CompilerConfiguration::new().with_bundled_translations("sprachen").with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/app.slint", uebersetzt).unwrap();
    println!("cargo:rerun-if-changed=assets");
    // Bibliotheken nur aus System32: Die Einrichtung läuft mit Adminrechten aus dem Download-Ordner,
    // dort könnte eine untergeschobene DLL liegen
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    winresource::WindowsResource::new()
        .set_icon_with_id("assets/app.ico", "1")
        .set_manifest_file("assets/app.manifest")
        .set("FileDescription", "Community RGB")
        .set("ProductName", "Community RGB")
        .set("LegalCopyright", "GPL-3.0-or-later")
        .compile()
        .unwrap();
}
