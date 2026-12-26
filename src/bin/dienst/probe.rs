//! Absturzschutz. Solange etwas Ungeprüftes frisch läuft, liegt dafür eine Merkdatei auf der Platte.
//! Ist sie beim nächsten Start noch da, ist der PC oder der Dienst dabei stehen geblieben, und es wird nicht noch einmal versucht.
use crate::kanal::Erg;
use crate::zentrale::daten_ordner;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// So lange nach jeder Änderung gilt ein Gerät als frisch.
/// shortcut: ein PC, der erst später einfriert, fällt nicht auf, verlängern falls das jemand meldet
const DAUER: Duration = Duration::from_secs(60);

fn ordner() -> PathBuf {
    daten_ordner().join("probe")
}

pub struct Probe {
    datei: PathBuf,
    bis: Option<Instant>,
}

impl Probe {
    pub fn neu(id: &str) -> Probe {
        Probe { datei: ordner().join(id), bis: None }
    }

    /// Erst wenn die Merkdatei sicher auf der Platte liegt, darf etwas ans Gerät.
    pub fn beginne(&mut self) -> Erg<()> {
        if self.bis.is_none() {
            std::fs::create_dir_all(ordner()).and_then(|_| std::fs::File::create(&self.datei)?.sync_all()).map_err(|_| "Der Absturzschutz lässt sich nicht speichern")?;
        }
        self.bis = Some(Instant::now() + DAUER);
        Ok(())
    }

    /// Wie lange es noch dauert, bis das Gerät als überstanden gilt.
    pub fn rest(&mut self) -> Option<Duration> {
        let rest = self.bis?.saturating_duration_since(Instant::now());
        if rest.is_zero() {
            self.beende();
            return None;
        }
        Some(rest)
    }

    pub fn beende(&mut self) {
        if self.bis.take().is_some() {
            let _ = std::fs::remove_file(&self.datei);
        }
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        self.beende();
    }
}

/// Was beim letzten Mal nicht ordentlich zu Ende kam.
pub fn reste() -> Vec<String> {
    std::fs::read_dir(ordner()).into_iter().flatten().flatten().filter_map(|d| d.file_name().into_string().ok()).collect()
}

/// Nach dem Auswerten und bei jedem ordentlichen Ende.
pub fn raeume_auf() {
    let _ = std::fs::remove_dir_all(ordner());
}

/// Die Suche nach dem Chip eines unbekannten Mainboards läuft ohne Rückfrage bei jedem Start.
/// Blieb der PC dabei stehen, unterbleibt sie, bis eine neue Version eingerichtet wird.
pub fn einmalig<T>(suche: impl FnOnce() -> Option<T>) -> Option<T> {
    let datei = daten_ordner().join("chipsuche");
    if datei.exists() || std::fs::File::create(&datei).and_then(|f| f.sync_all()).is_err() {
        return None;
    }
    let ergebnis = suche();
    let _ = std::fs::remove_file(datei);
    ergebnis
}
