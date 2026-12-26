//! Corsair-Mäuse mit dem Protokoll der Sabre RGB Pro ("Bragi"). Befehle nach OpenLinkHub.
use super::{Arbeiter, Treiber};
use crate::hid::Hid;
use crate::kanal::{Erg, OHNE_ENDE};
use crate::zentrale::Nachricht;
use gemeinsam::modell::*;
use gemeinsam::rechner::Bild;
use std::sync::Arc;
use std::time::Duration;

const RATEN: [u32; 8] = [0, 125, 250, 500, 1000, 2000, 4000, 8000];
const RATE: u8 = 0x01;
const DPI_X: u8 = 0x21;
const DPI_Y: u8 = 0x22;

struct Maus {
    a: Arc<Arbeiter>,
    hid: Hid,
    knopf: Option<Arc<Hid>>,
    stufe: usize,
    hz: u32,
}

pub fn oeffne(a: &Arc<Arbeiter>) -> Erg<Box<dyn Treiber>> {
    let usb = a.eintrag.usb.as_deref().unwrap_or_default();
    let mut m = Maus { a: a.clone(), hid: Hid::oeffne(usb, "&mi_01")?, knopf: None, stufe: 0, hz: 0 };
    m.hz = m.lies_hz()?;
    let dpi = m.wert(DPI_X)?;
    m.frage(&[0x01, 0x03, 0x00, 0x02])?; // Software-Modus, sonst lassen sich keine Farben setzen
    if m.hz == 0 {
        m.hz = m.lies_hz()?;
    }
    m.frage(&[0x0D, 0x00, 0x01])?; // Beleuchtung öffnen
    // Alle sechs Tasten behalten ihre normale Funktion
    m.frage(&[0x0D, 0x01, 0x02])?;
    m.frage(&[0x06, 0x01, 6, 0, 0, 0, 1, 1, 1, 1, 1, 1])?;
    m.frage(&[0x05, 0x01, 0x01])?;
    // Im Software-Modus schaltet die Maus die DPI nicht mehr selbst um, deshalb wird die Taste hier abgefragt
    if let Ok(h) = Hid::oeffne(usb, "&mi_02") {
        let h = Arc::new(h);
        m.knopf = Some(h.clone());
        let a = a.clone();
        let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || horche(&h, &a));
    }
    a.melde(|i| {
        (i.hz, i.dpi) = (m.hz, dpi);
        i.kann = Kann { licht: true, ebenen: true, dpi: true, hz: RATEN[1..].to_vec(), ..Default::default() };
    });
    Ok(Box::new(m))
}

fn horche(h: &Hid, a: &Arbeiter) {
    let mut gedrueckt = false;
    // Endet, wenn die Maus abgesteckt oder neu verbunden wird
    while let Ok(b) = h.lies(OHNE_ENDE) {
        let Some(b) = b.filter(|b| b[2] == 0x02) else { continue };
        let jetzt = b[3] & 0x20 != 0;
        if jetzt && !gedrueckt {
            let _ = a.an.send(Nachricht::NaechsteStufe(a.eintrag.id.clone()));
        }
        gedrueckt = jetzt;
    }
}

impl Maus {
    fn frage(&self, befehl: &[u8]) -> Erg<Option<Vec<u8>>> {
        self.hid.schreibe(0, &[&[0x08], befehl])?;
        for _ in 0..4 {
            match self.hid.lies(150)? {
                None => return Ok(None),
                Some(a) if a[2] == befehl[0] => return Ok(Some(a)),
                _ => {}
            }
        }
        Ok(None)
    }

    fn wert(&self, feld: u8) -> Erg<u32> {
        Ok(self.frage(&[0x02, feld])?.filter(|a| a[3] == 0).map_or(0, |a| u16::from_le_bytes([a[4], a[5]]) as u32))
    }

    fn lies_hz(&self) -> Erg<u32> {
        Ok(RATEN.get(self.wert(RATE)? as usize).copied().unwrap_or(0))
    }
}

impl Treiber for Maus {
    fn einstellen(&mut self, w: &Wahl, _: &Einstellungen) -> Erg<()> {
        let jetzt = self.a.info().dpi;
        self.stufe = w.stufe.unwrap_or_else(|| w.dpi.iter().position(|d| *d == jetzt).unwrap_or(0));
        let dpi = if w.stufe.is_none() && jetzt > 0 { jetzt } else { w.dpi.get(self.stufe).copied().unwrap_or(800) };
        let [tief, hoch] = (dpi as u16).to_le_bytes();
        for achse in [DPI_X, DPI_Y] {
            self.frage(&[0x01, achse, 0x00, tief, hoch])?;
        }
        self.a.melde(|i| i.dpi = dpi);
        if let Some(nr) = RATEN.iter().position(|r| *r == w.hz)
            && nr > 0
            && self.a.neue_hz(w.hz, self.hz)
        {
            self.frage(&[0x01, RATE, 0x00, nr as u8])?;
            std::thread::sleep(Duration::from_millis(300));
            self.hz = self.lies_hz()?;
            self.a.melde(|i| i.hz = self.hz);
        }
        Ok(())
    }

    fn zeige(&mut self, b: &Bild) -> Erg<()> {
        // 5 LEDs: Logo, Mausrad, 3x DPI-Anzeige; Reihenfolge RRRRR GGGGG BBBBB
        let mut p = [0u8; 21];
        p[..3].copy_from_slice(&[0x06, 0x00, 15]);
        for i in (0..5).filter(|i| *i < 2 || i - 2 == self.stufe % 3) {
            let c = b.farbe(if i == 0 { 0.25 } else { 0.75 }, i as u32);
            (p[6 + i], p[11 + i], p[16 + i]) = (c.r, c.g, c.b);
        }
        self.frage(&p).map(|_| ())
    }

    /// Ohne Lebenszeichen fällt die Maus in den Hardware-Modus zurück.
    fn puls(&mut self) -> Erg<()> {
        self.frage(&[0x12]).map(|_| ())
    }

    fn schlafe(&mut self, e: &Einstellungen) -> Erg<()> {
        if e.alles_aus {
            return self.zeige(&Bild::neu(&Licht::aus(), 0.0, 1.0));
        }
        self.frage(&[0x01, 0x03, 0x00, 0x01]).map(|_| ())
    }
}

impl Drop for Maus {
    fn drop(&mut self) {
        if let Some(k) = &self.knopf {
            k.kanal.stopp();
        }
        let _ = self.hid.schreibe(0, &[&[0x08, 0x01, 0x03, 0x00, 0x01]]); // zurück in den Hardware-Modus
    }
}
