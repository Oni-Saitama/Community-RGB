//! Razer-Geräte mit dem gemeinsamen Protokoll. Befehle nach OpenRGB und OpenRazer.
use super::{Arbeiter, Treiber};
use crate::hid::Hid;
use crate::kanal::Erg;
use gemeinsam::katalog::Eintrag;
use gemeinsam::modell::*;
use gemeinsam::rechner::Bild;
use std::sync::Arc;
use std::time::Duration;

struct Razer {
    hid: Hid,
    e: Eintrag,
}

/// Byte 0 ist die Report-Nummer, 89 die Prüfsumme.
fn bericht(nummer: u8, laenge: u8, klasse: u8, befehl: u8, daten: &[u8]) -> [u8; 91] {
    let mut b = [0; 91];
    b[2] = nummer;
    b[6..9].copy_from_slice(&[laenge, klasse, befehl]);
    b[9..9 + daten.len()].copy_from_slice(daten);
    b[89] = b[3..89].iter().fold(0, |a, x| a ^ x);
    b
}

/// Die Farben einer Reihe.
fn reihe(e: &Eintrag, nr: u8, farben: &[Rgb]) -> [u8; 91] {
    let letzte = farben.len() as u8 - 1;
    let rgb = farben.iter().flat_map(|f| [f.r, f.g, f.b]);
    let (klasse, befehl, kopf) = match e.variante.as_str() {
        "erweitert" => (0x0F, 0x03, vec![0, 0, nr, 0, letzte]),
        "standard" => (0x03, 0x0B, vec![0xFF, nr, 0, letzte]),
        _ => (0x03, 0x0C, vec![0, letzte]),
    };
    let daten: Vec<u8> = kopf.into_iter().chain(rgb).collect();
    let laenge = if e.variante == "linear" { 0x32 } else { daten.len() as u8 };
    bericht(e.nummer, laenge, klasse, befehl, &daten)
}

pub fn oeffne(a: &Arc<Arbeiter>) -> Erg<Box<dyn Treiber>> {
    let r = Razer { hid: Hid::aus_katalog(&a.eintrag)?, e: a.eintrag.clone() };
    // Nur eine Frage nach der Firmware: Bei Funk-Geräten antwortet sonst bloß der Empfänger
    r.sende(2, 0x00, 0x81, &[])?;
    if !r.antwortet()? {
        return Err("Das Gerät antwortet nicht. Ist es eingeschaltet?".into());
    }
    let hell = if r.e.variante == "erweitert" { (0x0F, 0x04) } else { (0x03, 0x03) };
    r.sende(3, hell.0, hell.1, &[0, r.e.led, 255])?;
    a.melde(|i| i.kann = Kann { licht: true, ebenen: true, ..Default::default() });
    Ok(Box::new(r))
}

impl Razer {
    fn schicke(&self, b: &[u8; 91]) -> Erg<()> {
        self.hid.sende_feature(b)?;
        std::thread::sleep(Duration::from_millis(1));
        Ok(())
    }
    fn sende(&self, laenge: u8, klasse: u8, befehl: u8, daten: &[u8]) -> Erg<()> {
        self.schicke(&bericht(self.e.nummer, laenge, klasse, befehl, daten))
    }
    fn antwortet(&self) -> Erg<bool> {
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(10));
            match self.hid.hole_feature(0)?.get(1) {
                Some(2) => return Ok(true),
                Some(3..=5) => return Ok(false),
                _ => {}
            }
        }
        Ok(false)
    }
}

impl Treiber for Razer {
    fn bildabstand(&self) -> Duration {
        Duration::from_millis(50)
    }

    fn zeige(&mut self, b: &Bild) -> Erg<()> {
        let (reihen, spalten) = (self.e.reihen as f64, self.e.spalten as f64);
        for z in 0..self.e.reihen {
            let farben: Vec<Rgb> = (0..self.e.spalten)
                .map(|s| b.farbe((s as f64 + 0.5 + z as f64 * 0.4) / (spalten + reihen * 0.4), z as u32 * self.e.spalten as u32 + s as u32)).collect();
            self.schicke(&reihe(&self.e, z, &farben))?;
        }
        if self.e.variante == "erweitert" { self.sende(12, 0x0F, 0x02, &[0, 0, 8]) } else { self.sende(2, 0x03, 0x0A, &[5, 0]) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn befehle_wie_in_openrgb() {
        let b = bericht(0x3F, 12, 0x0F, 0x02, &[0, 0, 8]);
        assert_eq!((b[2], &b[6..12], b[89]), (0x3F, &[12, 0x0F, 2, 0, 0, 8][..], 0x09));
        let f = [rgb(1, 2, 3); 25];
        for (variante, n, laenge, kopf) in [("erweitert", 25, 80, vec![0, 0, 4, 0, 24, 1, 2, 3]), ("standard", 22, 70, vec![0xFF, 4, 0, 21, 1, 2, 3]), ("linear", 16, 0x32, vec![0, 15, 1, 2, 3])] {
            let b = reihe(&Eintrag { variante: variante.into(), ..Default::default() }, 4, &f[..n]);
            assert_eq!((b[6], &b[9..9 + kopf.len()]), (laenge, &kopf[..]), "{variante}");
        }
    }
}
