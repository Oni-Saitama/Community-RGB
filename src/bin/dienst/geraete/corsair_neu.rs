//! Neuere Corsair-Geräte ("Bragi"-Protokoll): Tastaturen ab K55 Pro und K65 Mini, kabellose Mäuse, MM700. Befehle nach OpenRGB.
use super::{Arbeiter, Treiber, tastenlagen};
use crate::hid::Hid;
use crate::kanal::Erg;
use gemeinsam::katalog::{self, Eintrag};
use gemeinsam::modell::*;
use gemeinsam::rechner::Bild;
use std::sync::Arc;
use std::time::Duration;

/// Beleuchtung mit eigenem Vorspann (0x22) oder als einfache Farbliste (0x01)
const LISTE: u8 = 0x01;
const TRIPEL: u8 = 0x22;

struct Neu {
    hid: Hid,
    /// 8 = am Kabel, 9 = über den Funkempfänger
    ziel: u8,
    weg: u8,
    /// Reihenfolge RRR GGG BBB statt RGB RGB
    getrennt: bool,
    lagen: Vec<f64>,
    zuletzt: Vec<u8>,
}

/// HID-Tastennummer zu LED-Nummer: Nur Umschalt, Strg und Co. liegen woanders.
fn led(taste: u8) -> usize {
    if taste >= 0xE0 { [105, 106, 107, 108, 109, 110, 111, 101][taste as usize & 7] } else { taste as usize }
}

fn lagen(e: &Eintrag) -> Vec<f64> {
    let n = e.led as usize;
    let mut l: Vec<f64> = (0..n).map(|i| if e.tasten.is_some() { 0.5 } else { (i as f64 + 0.5) / n as f64 }).collect();
    for (taste, lage) in tastenlagen(e) {
        if let Some(l) = l.get_mut(led(taste)) {
            *l = lage;
        }
    }
    l
}

fn daten(farben: &[Rgb], weg: u8, getrennt: bool) -> Vec<u8> {
    if weg == LISTE || getrennt {
        return farben.iter().map(|f| f.r).chain(farben.iter().map(|f| f.g)).chain(farben.iter().map(|f| f.b)).collect();
    }
    [0x12, 0].into_iter().chain(farben.iter().flat_map(|f| [f.r, f.g, f.b])).collect()
}

/// Teilt die Farben auf Berichte mit `platz` Bytes (ohne Report-Nummer) auf.
fn pakete(ziel: u8, platz: usize, d: &[u8]) -> Vec<Vec<u8>> {
    let (erstes, rest) = d.split_at(d.len().min(platz - 7));
    let [tief, hoch] = (d.len() as u16).to_le_bytes();
    let mut p = vec![[&[ziel, 0x06, 0x01, tief, hoch, 0, 0], erstes].concat()];
    p.extend(rest.chunks(platz - 3).map(|t| [&[ziel, 0x07, 0x01], t].concat()));
    p
}

pub fn oeffne(a: &Arc<Arbeiter>) -> Erg<Box<dyn Treiber>> {
    let e = &a.eintrag;
    let hid = Hid::aus_katalog(e)?;
    if hid.caps.OutputReportByteLength < 64 {
        return Err("Unerwartete Berichtslänge".into());
    }
    let mut n = Neu { hid, ziel: 8, weg: TRIPEL, getrennt: e.variante.contains("getrennt"), lagen: lagen(e), zuletzt: vec![] };
    if e.variante.contains("stumm") {
        (n.ziel, n.weg) = (0x80, LISTE);
    }
    if e.variante.contains("funk") {
        n.ziel = 9;
        if e.led == 0 {
            // Der Empfänger nennt das verbundene Gerät, dessen LEDs dann im Katalog stehen
            let p = n.frage(&[0x02, 0x12])?.map(|a| u16::from_le_bytes([a[4], a[5]])).filter(|p| *p != 0).ok_or("Kein Gerät mit dem Empfänger verbunden")?;
            let usb = format!("1b1c:{p:04x}");
            let g = katalog::alle().into_iter().find(|g| g.treiber == "corsair-neu" && g.usb.as_ref() == Some(&usb)).ok_or(format!("Das Gerät am Empfänger ({usb}) ist noch nicht bekannt"))?;
            n.lagen = lagen(&g);
        }
    }
    n.frage(&[0x01, 0x03, 0x00, 0x02])?; // Software-Modus
    n.frage(&[0x02, 0x5F])?;
    if !e.variante.contains("tripel") && !n.stumm() {
        // Nimmt das Gerät den neueren Weg nicht an, bleibt die einfache Liste
        if n.frage(&[0x0D, 0x00, TRIPEL])?.is_some_and(|a| a[3] > 0) {
            n.weg = LISTE;
        }
        n.frage(&[0x05, 0x01, 0x00])?;
    }
    a.melde(|i| i.kann = Kann { licht: true, ebenen: true, ..Default::default() });
    Ok(Box::new(n))
}

impl Neu {
    /// Die K57 antwortet nie.
    fn stumm(&self) -> bool {
        self.ziel == 0x80
    }

    fn frage(&self, befehl: &[u8]) -> Erg<Option<Vec<u8>>> {
        self.hid.schreibe(0, &[&[self.ziel], befehl])?;
        if self.stumm() {
            return Ok(None);
        }
        for _ in 0..4 {
            match self.hid.lies(150)? {
                None => return Ok(None),
                Some(a) if a[2] == befehl[0] => return Ok(Some(a)),
                _ => {}
            }
        }
        Ok(None)
    }

    fn sende(&self) -> Erg<()> {
        self.frage(&[0x0D, 0x01, self.weg])?;
        for p in pakete(self.ziel, self.hid.caps.OutputReportByteLength as usize - 1, &self.zuletzt) {
            self.hid.schreibe(0, &[&p])?;
            if self.stumm() { std::thread::sleep(Duration::from_millis(2)) } else { self.hid.lies(10)?; }
        }
        self.frage(&[0x05, 0x01, 0x00]).map(|_| ())
    }
}

impl Treiber for Neu {
    fn bildabstand(&self) -> Duration {
        Duration::from_millis(50)
    }

    fn zeige(&mut self, b: &Bild) -> Erg<()> {
        let farben: Vec<Rgb> = (0..).zip(&self.lagen).map(|(i, l)| b.farbe(*l, i)).collect();
        self.zuletzt = daten(&farben, self.weg, self.getrennt);
        self.sende()
    }

    /// Ohne Lebenszeichen fällt das Gerät in seinen eigenen Modus zurück.
    fn puls(&mut self) -> Erg<()> {
        if self.zuletzt.is_empty() { Ok(()) } else { self.sende() }
    }

    fn schlafe(&mut self, e: &Einstellungen) -> Erg<()> {
        if e.alles_aus {
            return self.zeige(&Bild::neu(&Licht::aus(), 0.0, 1.0));
        }
        self.frage(&[0x01, 0x03, 0x00, 0x01]).map(|_| ())
    }
}

impl Drop for Neu {
    fn drop(&mut self) {
        let _ = self.hid.schreibe(0, &[&[self.ziel, 0x01, 0x03, 0x00, 0x01]]); // zurück in den eigenen Modus
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn farben_wie_in_openrgb() {
        let f = [rgb(1, 2, 3), rgb(4, 5, 6)];
        assert_eq!(daten(&f, LISTE, false), [1, 4, 2, 5, 3, 6]);
        assert_eq!(daten(&f, TRIPEL, true), [1, 4, 2, 5, 3, 6]);
        assert_eq!(daten(&f, TRIPEL, false), [0x12, 0, 1, 2, 3, 4, 5, 6]);
        let d: Vec<u8> = (0..123 * 3).map(|i| i as u8).collect();
        let p = pakete(8, 64, &d);
        assert_eq!((&p[0][..8], p[0].len()), (&[8, 6, 1, 0x71, 1, 0, 0, 0][..], 64));
        assert_eq!((&p[1][..4], p.len()), (&[8, 7, 1, 57][..], 1 + (369usize - 57).div_ceil(61)));
        assert_eq!(pakete(8, 64, &[9]).len(), 1);
    }

    #[test]
    fn tasten_liegen_auf_ihren_leds() {
        for e in katalog::alle().iter().filter(|e| e.treiber == "corsair-neu" && !e.variante.contains("funk")) {
            let l = lagen(e);
            assert!(!l.is_empty(), "{}", e.id);
            if e.tasten.is_some() {
                assert!(l[41] < 0.1 && l[40] > 0.5 && l[105] < 0.2, "{}", e.id); // Esc, Enter, Strg
            }
        }
    }
}
