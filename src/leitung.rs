//! Verbindung zum Hintergrunddienst: eine Zeile JSON hin, eine zurück.
use crate::NAME;
use crate::modell::{Anfrage, Antwort};
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Error, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::time::Duration;

pub fn pfad() -> String {
    format!(r"\\.\pipe\{NAME}")
}

/// Lesen und Schreiben, aber nicht das Recht, selbst eine Leitung mit diesem Namen zu öffnen.
pub const RECHTE: u32 = 0x12019B;

/// Wartet kurz, kann also nicht im Faden der Oberfläche laufen.
pub fn frage(a: &Anfrage) -> Result<Antwort, Error> {
    frage_an(&pfad(), a)
}

pub fn frage_an(pfad: &str, a: &Anfrage) -> Result<Antwort, Error> {
    let mut versuch = 0;
    let mut leitung = loop {
        match OpenOptions::new().access_mode(RECHTE).open(pfad) {
            Ok(l) => break l,
            // 231: Gerade spricht jemand anderes mit dem Dienst. 2: Der Dienst öffnet die nächste Leitung
            Err(e) if matches!(e.raw_os_error(), Some(231 | 2)) && versuch < 20 => {
                versuch += 1;
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => return Err(e),
        }
    };
    leitung.write_all((serde_json::to_string(a)? + "\n").as_bytes())?;
    let mut zeile = String::new();
    BufReader::new(leitung).read_line(&mut zeile)?;
    Ok(serde_json::from_str(&zeile)?)
}
