//! Der Hintergrunddienst. Mit --tray ist er das Symbol neben der Uhr, mit --einrichten und --entfernen das Setup.
#![windows_subsystem = "windows"]
mod amd;
mod dienst;
mod einrichten;
mod geraete;
mod hid;
mod kanal;
mod nvidia;
mod probe;
mod smbus;
mod system;
mod tray;
mod zentrale;

use std::path::PathBuf;
use std::time::Duration;

pub fn programmordner() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| Some(p.parent()?.to_path_buf())).unwrap_or_default()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        // Zum Testen ohne Installation: läuft die angegebene Zahl an Sekunden
        Some("--konsole") => {
            let z = zentrale::Zentrale::starte();
            std::thread::sleep(Duration::from_secs(args.get(1).and_then(|s| s.parse().ok()).unwrap_or(3600)));
            z.beende();
        }
        // Nur nachsehen, was im PC steckt. Schreibt nichts an die Geräte
        Some("--geraete") => {
            let karten: Vec<String> = nvidia::karten().into_iter().map(|k| k.pci).chain(amd::karten().into_iter().map(|k| k.pci)).collect();
            let b = serde_json::json!({ "version": gemeinsam::VERSION, "mainboard": system::mainboard(), "board_hersteller": system::mainboard_hersteller(), "ram": system::ram(), "grafik": karten, "usb": hid::bericht() });
            println!("{b:#}");
        }
        Some("--tray") => tray::starte(),
        Some("--einrichten") => einrichten::fuehre_aus(einrichten::einrichten()),
        Some("--entfernen") => einrichten::fuehre_aus(einrichten::entfernen()),
        _ => _ = dienst::starte(),
    }
}
