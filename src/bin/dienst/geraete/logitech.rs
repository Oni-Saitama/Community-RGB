//! Logitech-Geräte ab etwa 2016 ("HID++ 2.0"). Jedes Gerät sagt selbst, was es kann: einzelne Tasten oder ganze Zonen.
//! Befehle nach OpenRGB, Akkustand nach Solaar.
use super::headset::{Akku, Stand, aus_spannung};
use super::{Arbeiter, Treiber, tastenlagen};
use crate::hid::Hid;
use crate::kanal::Erg;
use gemeinsam::modell::*;
use gemeinsam::rechner::Bild;
use std::sync::Arc;
use std::time::Duration;

const TASTEN_NEU: u16 = 0x8081;
const TASTEN_ALT: u16 = 0x8080;
const ZONEN_ALT: u16 = 0x8070;
const ZONEN_NEU: u16 = 0x8071;
/// Akku-Funktionen: neuere Prozente, ältere Prozente, zwei Arten Spannung (Mäuse, Headsets)
const AKKU: [(u16, u8); 4] = [(0x1004, 0x10), (0x1000, 0), (0x1001, 0), (0x1F20, 0)];
/// Kennt die Antworten auf unsere Fragen, 0 ist für das Gerät selbst reserviert
const ABSENDER: u8 = 0x0A;

enum Licht8 {
    /// Nur der Akku lässt sich abfragen
    Keins,
    /// Zonennummer und Lage
    Tasten(Vec<(u8, f64)>),
    /// Je Zone die Nummer des Effekts "feste Farbe"
    Zonen { neu: bool, zonen: Vec<(u8, u8)> },
    /// Tastennummer und Lage; geht nur über den langen Bericht 0x12
    TastenAlt { lang: Hid, tasten: Vec<(u8, f64)> },
}

struct Logitech {
    a: Arc<Arbeiter>,
    /// Merkmal, Nummer und Befehl der Akku-Funktion
    akku: Option<(u16, u8, u8)>,
    takt: Akku,
    hid: Hid,
    /// 0xFF = direkt angeschlossen, 1 bis 6 = am Empfänger
    ziel: u8,
    /// Nummer der Funktion, die das Licht steuert
    nr: u8,
    /// Nummer der Zonen-Funktion, über die die Steuerung übernommen wird
    zonen_nr: Option<(u16, u8)>,
    licht: Licht8,
}

/// HID-Tastennummer zur Zonennummer der neueren Tastaturen.
fn zone(taste: u8) -> u8 {
    match taste {
        0x64 => 97,
        0x65 => 98,
        0xE0..=0xE7 => 104 + (taste - 0xE0),
        n => n.saturating_sub(3),
    }
}

/// Je vier Tasten ein Paket: Zone, R, G, B
fn tastenpakete(tasten: &[(u8, Rgb)]) -> Vec<Vec<u8>> {
    tasten.chunks(4).map(|t| t.iter().flat_map(|(z, c)| [*z, c.r, c.g, c.b]).collect()).collect()
}

/// Je 14 Tasten der Art "Taste" (1): Tastennummer, R, G, B
fn tastenpakete_alt(tasten: &[(u8, Rgb)]) -> Vec<Vec<u8>> {
    tasten.chunks(14).map(|t| [0, 1, 0, t.len() as u8].into_iter().chain(t.iter().flat_map(|(z, c)| [*z, c.r, c.g, c.b])).collect()).collect()
}

fn akku(merkmal: u16, a: &[u8; 16]) -> Option<Stand> {
    let mv = u16::from_be_bytes([a[0], a[1]]);
    match merkmal {
        0x1004 | 0x1000 => (a[0] > 0).then_some(Stand::An { prozent: a[0], laedt: matches!(a[2], 1..=4) }),
        0x1001 => Some(Stand::An { prozent: aus_spannung(mv), laedt: a[2] & 0x80 != 0 }),
        // Ohne das unterste Bit ist das Headset selbst gerade aus
        _ => Some(if a[2] & 1 == 0 { Stand::Aus } else { Stand::An { prozent: aus_spannung(mv), laedt: a[2] & 2 != 0 } }),
    }
}

/// Feste Farbe für eine Zone, nur im Arbeitsspeicher des Geräts (letztes Byte 0)
fn zonenpaket(zone: u8, effekt: u8, c: Rgb) -> [u8; 13] {
    [zone, effekt, c.r, c.g, c.b, if c == Rgb::default() { 0 } else { 2 }, 0, 0, 0, 0, 0, 0, 0]
}

fn frage(hid: &Hid, ziel: u8, nr: u8, befehl: u8, daten: &[u8], ms: u32) -> Erg<Option<[u8; 16]>> {
    hid.schreibe(0x11, &[&[ziel, nr, befehl | ABSENDER], daten])?;
    // Dazwischen können Meldungen des Geräts kommen, etwa von Tasten
    for _ in 0..8 {
        let Some(a) = hid.lies(ms)? else { return Ok(None) };
        if a.len() < 20 || a[1] != ziel {
            continue;
        }
        if a[2] == nr && a[3] == befehl | ABSENDER {
            return Ok(a[4..20].try_into().ok());
        }
        // Fehlermeldung zu genau dieser Frage
        if matches!(a[2], 0x8F | 0xFF) && a[3] == nr {
            return Ok(None);
        }
    }
    Ok(None)
}

pub fn oeffne(a: &Arc<Arbeiter>) -> Erg<Box<dyn Treiber>> {
    let hid = Hid::aus_katalog(&a.eintrag)?;
    if hid.caps.OutputReportByteLength != 20 {
        return Err("Unerwartete Berichtslänge".into());
    }
    let suche = |ziel: u8, merkmal: u16| Ok::<_, String>(frage(&hid, ziel, 0, 0x00, &merkmal.to_be_bytes(), 300)?.map(|a| a[0]).filter(|n| *n != 0));
    for ziel in [0xFF, 1, 2, 3, 4, 5, 6] {
        // Ist da überhaupt jemand? Sonst dauert die Suche an einem leeren Empfänger ewig
        if frage(&hid, ziel, 0, 0x10, &[0, 0, 0x5A], 300)?.is_none() {
            continue;
        }
        let mut akku = None;
        for (m, befehl) in AKKU {
            if akku.is_none() {
                akku = suche(ziel, m)?.map(|n| (m, n, befehl));
            }
        }
        let takt = Akku::neu("");
        let mut zonen_nr = None;
        for m in [ZONEN_NEU, ZONEN_ALT] {
            if zonen_nr.is_none() {
                zonen_nr = suche(ziel, m)?.map(|n| (m, n));
            }
        }
        if let Some(nr) = suche(ziel, TASTEN_NEU)? {
            let lagen = tastenlagen(&a.eintrag);
            let mut tasten = vec![];
            for seite in 0..3u8 {
                let Some(b) = frage(&hid, ziel, nr, 0x00, &[0, seite, 0], 300)? else { continue };
                let da = (0..112u16).filter(|i| b[2 + *i as usize / 8] & 1 << (i % 8) != 0).map(|i| i + seite as u16 * 112).filter(|z| (1..=255).contains(z));
                tasten.extend(da.map(|z| (z as u8, lagen.iter().find(|t| zone(t.0) as u16 == z).map_or(0.5, |t| t.1))));
            }
            if !tasten.is_empty() {
                return fertige(a, Logitech { a: a.clone(), akku, takt, hid, ziel, nr, zonen_nr, licht: Licht8::Tasten(tasten) });
            }
        }
        if let Some(nr) = suche(ziel, TASTEN_ALT)? {
            // Windows zeigt den langen Bericht als eigene Schnittstelle
            let mut e = a.eintrag.clone();
            e.nutzung = Some("ff43:0604".into());
            if let Ok(lang) = Hid::aus_katalog(&e) {
                let tasten = tastenlagen(&a.eintrag);
                return fertige(a, Logitech { a: a.clone(), akku, takt, hid, ziel, nr, zonen_nr, licht: Licht8::TastenAlt { lang, tasten } });
            }
        }
        if let Some((merkmal, nr)) = zonen_nr {
            let neu = merkmal == ZONEN_NEU;
            let anzahl = if neu { frage(&hid, ziel, nr, 0x00, &[0xFF, 0xFF, 0], 300)?.map(|a| a[2]) } else { frage(&hid, ziel, nr, 0x00, &[], 300)?.map(|a| a[0]) };
            let mut zonen = vec![];
            for z in 0..anzahl.unwrap_or(0).min(16) {
                let effekte = if neu { frage(&hid, ziel, nr, 0x00, &[z, 0xFF], 300)?.map(|a| a[4]) } else { frage(&hid, ziel, nr, 0x10, &[z], 300)?.map(|a| a[3]) };
                for i in 0..effekte.unwrap_or(0).min(16) {
                    let info = frage(&hid, ziel, nr, if neu { 0x00 } else { 0x20 }, &[z, i, 0, 0], 300)?;
                    if info.is_some_and(|a| u16::from_be_bytes([a[2], a[3]]) == 1) {
                        zonen.push((z, i));
                        break;
                    }
                }
            }
            if !zonen.is_empty() {
                return fertige(a, Logitech { a: a.clone(), akku, takt, hid, ziel, nr, zonen_nr, licht: Licht8::Zonen { neu, zonen } });
            }
        }
        if akku.is_some() {
            return fertige(a, Logitech { a: a.clone(), akku, takt, hid, ziel, nr: 0, zonen_nr: None, licht: Licht8::Keins });
        }
    }
    Err("Das Gerät antwortet nicht. Ist es eingeschaltet?".into())
}

fn fertige(a: &Arc<Arbeiter>, l: Logitech) -> Erg<Box<dyn Treiber>> {
    l.steuerung(true)?;
    a.melde(|i| i.kann = Kann { licht: !matches!(l.licht, Licht8::Keins), ebenen: true, akku: l.akku.is_some(), ..Default::default() });
    Ok(Box::new(l))
}

impl Logitech {
    fn frage_akku(&mut self) -> Erg<()> {
        if let Some((merkmal, nr, befehl)) = self.akku.filter(|_| self.takt.faellig()) {
            match frage(&self.hid, self.ziel, nr, befehl, &[], 300)? {
                Some(a) => { if let Some(s) = akku(merkmal, &a) { s.melde(&self.a) } }
                None => Stand::Aus.melde(&self.a),
            }
        }
        Ok(())
    }

    fn frage(&self, nr: u8, befehl: u8, daten: &[u8]) -> Erg<Option<[u8; 16]>> {
        frage(&self.hid, self.ziel, nr, befehl, daten, 60)
    }

    /// Übernimmt das Licht vom Gerät oder gibt es zurück.
    fn steuerung(&self, an: bool) -> Erg<()> {
        match self.zonen_nr {
            Some((ZONEN_NEU, nr)) => self.frage(nr, 0x50, &if an { [1, 3, 5] } else { [1, 0, 0] })?,
            Some((_, nr)) if !matches!(self.licht, Licht8::TastenAlt { .. }) => self.frage(nr, 0x80, &[an as u8; 2])?,
            _ => None,
        };
        Ok(())
    }
}

impl Treiber for Logitech {
    fn bildabstand(&self) -> Duration {
        Duration::from_millis(match self.licht {
            Licht8::Zonen { .. } => 50,
            _ => 120,
        })
    }

    fn puls(&mut self) -> Erg<()> {
        self.frage_akku()
    }

    fn zeige(&mut self, b: &Bild) -> Erg<()> {
        self.frage_akku()?;
        let farben = |tasten: &[(u8, f64)]| tasten.iter().map(|(z, l)| (*z, b.farbe(*l, *z as u32))).collect::<Vec<_>>();
        let mut stumm = true;
        match &self.licht {
            Licht8::Keins => stumm = false,
            Licht8::Tasten(tasten) => {
                for p in tastenpakete(&farben(tasten)) {
                    stumm &= self.frage(self.nr, 0x10, &p)?.is_none();
                }
                stumm &= self.frage(self.nr, 0x70, &[])?.is_none();
            }
            Licht8::TastenAlt { lang, tasten } => {
                for p in tastenpakete_alt(&farben(tasten)) {
                    lang.schreibe(0x12, &[&[self.ziel, self.nr, 0x30 | ABSENDER], &p])?;
                    std::thread::sleep(Duration::from_millis(5));
                }
                stumm = self.frage(self.nr, 0x50, &[])?.is_none();
            }
            Licht8::Zonen { neu, zonen } => {
                for (i, (z, effekt)) in zonen.iter().enumerate() {
                    let c = b.farbe((i as f64 + 0.5) / zonen.len() as f64, i as u32);
                    stumm &= self.frage(self.nr, if *neu { 0x10 } else { 0x30 }, &zonenpaket(*z, *effekt, c))?.is_none();
                }
            }
        }
        // Ein Funkgerät ist eingeschlafen oder ausgeschaltet: neu verbinden, sobald es wieder da ist
        if stumm { Err("Das Gerät antwortet nicht. Ist es eingeschaltet?".into()) } else { Ok(()) }
    }

    fn schlafe(&mut self, e: &Einstellungen) -> Erg<()> {
        if e.alles_aus { self.zeige(&Bild::neu(&Licht::aus(), 0.0, 1.0)) } else { self.steuerung(false) }
    }
}

impl Drop for Logitech {
    fn drop(&mut self) {
        let _ = self.steuerung(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pakete_und_nummern_wie_in_openrgb() {
        // A, Enter, F1, Rollen, linke Strg- und rechte Alt-Taste, Taste neben der linken Umschalttaste
        assert_eq!([0x04, 0x28, 0x3A, 0x47, 0xE0, 0xE6, 0x64].map(zone), [1, 37, 55, 68, 104, 110, 97]);
        let t: Vec<_> = (1..=15).map(|i| (i, rgb(1, 2, i))).collect();
        assert_eq!((tastenpakete(&t).len(), &tastenpakete(&t)[0][..8]), (4, &[1, 1, 2, 1, 2, 1, 2, 2][..]));
        let alt = tastenpakete_alt(&t);
        assert_eq!((alt.len(), alt[0].len(), &alt[1][..]), (2, 60, &[0, 1, 0, 1, 15, 1, 2, 15][..]));
        assert_eq!(zonenpaket(1, 2, rgb(3, 4, 5))[..7], [1, 2, 3, 4, 5, 2, 0]);
        assert_eq!(zonenpaket(1, 2, rgb(0, 0, 0))[5], 0);
        let mut a = [0; 16];
        a[..3].copy_from_slice(&[55, 4, 1]);
        assert_eq!(akku(0x1004, &a), Some(Stand::An { prozent: 55, laedt: true }));
        a[..3].copy_from_slice(&[0x0E, 0xE3, 1]);
        assert_eq!(akku(0x1F20, &a), Some(Stand::An { prozent: 50, laedt: false }));
        a[2] = 0;
        assert_eq!(akku(0x1F20, &a), Some(Stand::Aus));
    }
}
