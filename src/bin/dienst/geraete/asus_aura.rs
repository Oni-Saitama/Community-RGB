//! ASUS Aura: Beleuchtungschip auf dem Mainboard (über SMBus) und die adressierbaren Anschlüsse (über USB). Nach OpenRGB.
use super::{Arbeiter, Treiber, sperre};
use crate::hid::Hid;
use crate::kanal::Erg;
use crate::smbus::{Leitung, NCT6793, Smbus};
use crate::zentrale::daten_ordner;
use crate::system;
use gemeinsam::katalog;
use gemeinsam::modell::*;
use gemeinsam::rechner::Bild;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// Hier kann der Chip sitzen, je nach Mainboard
const ADRESSEN: [u8; 3] = [0x4E, 0x40, 0x4F];
/// LEDs 0–3 sitzen an der Anschlussblende, 4 und 5 sind die 12-Volt-Anschlüsse
const BLENDE: usize = 4;
const LEDS: usize = 6;

/// Mainboard und Strip teilen sich den Chip.
struct Chip {
    bus: Smbus,
    adr: u8,
    /// Farbregister für die direkte Steuerung und für die eingebauten Modi
    farben: (u16, u16),
    zuletzt: Vec<Option<Rgb>>,
}

/// Farbregister je nach Kennung des Chips. Nur diese sitzen auf Mainboards, die gleichen Chips auf RAM oder Grafikkarten heißen anders.
fn register(name: &str) -> Option<(u16, u16)> {
    match name {
        "LED-0116" | "AUMA0-E8K4-0101" => Some((0x8000, 0x8010)),
        "AUMA0-E6K5-0104" | "AUMA0-E6K5-0105" | "AUMA0-E6K5-0106" => Some((0x8100, 0x8160)),
        _ => None,
    }
}

/// Der Chip verrät sich durch eine feste Zahlenreihe. Es wird nur gelesen.
fn erkannt(bus: &Smbus, adr: u8) -> bool {
    (0..16).all(|i| bus.lies(adr, 0xA0 + i) == Some(i))
}

/// Sitzt irgendwo auf dem Mainboard ein solcher Chip?
pub fn chip_da() -> bool {
    Smbus::mainboard().iter().any(|bus| ADRESSEN.iter().any(|adr| erkannt(bus, *adr)))
}

fn chip(erwartet: &str) -> Erg<Arc<Mutex<Chip>>> {
    static CHIP: Mutex<Weak<Mutex<Chip>>> = Mutex::new(Weak::new());
    let mut merker = sperre(&CHIP);
    if let Some(c) = merker.upgrade() {
        return Ok(c);
    }
    let c = Chip { bus: Smbus::oeffne(NCT6793)?, adr: ADRESSEN[0], farben: register(erwartet).ok_or("Unbekannter Beleuchtungschip")?, zuletzt: vec![None; LEDS] };
    // Nur schreiben, wenn es eindeutig der bekannte Chip ist
    if !erkannt(&c.bus, c.adr) {
        return Err("Beleuchtungschip nicht gefunden".into());
    }
    let name = c.name();
    if name != erwartet {
        return Err(format!("Unbekannter Beleuchtungschip {name}"));
    }
    let c = Arc::new(Mutex::new(c));
    sperre(&c).direkt()?;
    *merker = Arc::downgrade(&c);
    Ok(c)
}

/// Der Chip auf einem ASUS-Mainboard, das nicht einzeln im Katalog steht.
fn unbekannter_chip() -> Erg<Chip> {
    let mut fehler = "Beleuchtungschip nicht gefunden".to_string();
    for bus in Smbus::mainboard() {
        let mut c = Chip { bus, adr: 0, farben: (0, 0), zuletzt: vec![] };
        for adr in ADRESSEN {
            c.adr = adr;
            if !erkannt(&c.bus, adr) {
                continue;
            }
            let name = c.name();
            let Some(farben) = register(&name) else {
                fehler = format!("Unbekannter Beleuchtungschip {name}");
                continue;
            };
            // Der ältere Chip hat Platz für 5 LEDs, der neuere für 10
            let platz = if farben.0 == 0x8000 { 5 } else { 10 };
            match c.lies(0x1C02) {
                Some(n) if (1..=platz).contains(&n) => {
                    (c.farben, c.zuletzt) = (farben, vec![None; n as usize]);
                    return Ok(c);
                }
                n => fehler = format!("{name} meldet eine unglaubwürdige Zahl von LEDs: {n:?}"),
            }
        }
    }
    Err(fehler)
}

impl Chip {
    fn name(&self) -> String {
        (0..16).map_while(|i| self.lies(0x1000 + i).filter(u8::is_ascii_graphic)).map(char::from).collect()
    }
    fn waehle(&self, reg: u16) -> Erg<()> {
        self.bus.schreibe_wort(self.adr, 0x00, reg.to_be_bytes())
    }
    fn lies(&self, reg: u16) -> Option<u8> {
        self.waehle(reg).ok()?;
        self.bus.lies(self.adr, 0x81)
    }
    fn schreibe(&self, reg: u16, wert: u8) -> Erg<()> {
        self.waehle(reg)?;
        self.bus.schreibe(self.adr, 0x01, wert)
    }
    fn reihe(&self, werte: &[(u16, u8)]) -> Erg<()> {
        werte.iter().try_for_each(|&(r, w)| self.schreibe(r, w))
    }
    /// Farben kommen als Rot, Blau, Grün.
    fn farbregister(&self, reg: u16, f: Rgb) -> Erg<()> {
        self.reihe(&[(reg, f.r), (reg + 1, f.b), (reg + 2, f.g)])
    }

    fn direkt(&mut self) -> Erg<()> {
        self.zuletzt.fill(None);
        // Steht der eingebaute Modus auf "aus", bleiben die LEDs auch bei direkter Steuerung dunkel
        self.reihe(&[(0x8021, 1), (0x80A0, 1), (0x8020, 1), (0x80A0, 1)])
    }

    fn farbe(&mut self, led: usize, f: Rgb) -> Erg<()> {
        if self.zuletzt[led] == Some(f) {
            return Ok(());
        }
        self.zuletzt[led] = None;
        self.farbregister(self.farben.0 + led as u16 * 3, f)?;
        self.zuletzt[led] = Some(f);
        Ok(())
    }

    /// Eingebauter Modus: feste Farbe oder aus.
    fn modus(&mut self, farbe: Option<Rgb>) -> Erg<()> {
        self.zuletzt.fill(None);
        if let Some(f) = farbe {
            (0..self.zuletzt.len() as u16).try_for_each(|i| self.farbregister(self.farben.1 + i * 3, f))?;
        }
        self.reihe(&[(0x8021, farbe.is_some() as u8), (0x8022, 0), (0x8023, 0), (0x80A0, 1), (0x8020, 0), (0x80A0, 1)])
    }

    /// Legt den aktuellen Modus dauerhaft im Chip ab, er gilt auch bei ausgeschaltetem PC.
    fn speichere(&self) -> Erg<()> {
        self.schreibe(0x80A0, 0xAA)?;
        std::thread::sleep(Duration::from_millis(200));
        Ok(())
    }
}

struct Mainboard {
    chip: Arc<Mutex<Chip>>,
    id: String,
    leds: usize,
    speichern: bool,
}

pub fn oeffne_mainboard(a: &Arc<Arbeiter>) -> Erg<Box<dyn Treiber>> {
    // Nur bei genau bekannten Mainboards wird etwas dauerhaft im Chip gespeichert und zwischen Blende und 12-Volt-Anschluss unterschieden
    let speichern = a.eintrag.chip.is_some();
    let (chip, leds) = match &a.eintrag.chip {
        Some(name) => (chip(name)?, BLENDE),
        None => {
            let c = unbekannter_chip()?;
            let n = c.zuletzt.len();
            (Arc::new(Mutex::new(c)), n)
        }
    };
    sperre(&chip).direkt()?; // nach dem Aufwachen hat der Chip alles vergessen
    a.melde(|i| i.kann = Kann { licht: true, pc_aus: speichern, ..Default::default() });
    Ok(Box::new(Mainboard { chip, id: a.eintrag.id.clone(), leds, speichern }))
}

impl Treiber for Mainboard {
    fn bildabstand(&self) -> Duration {
        Duration::from_millis(100)
    }

    fn einstellen(&mut self, _: &Wahl, e: &Einstellungen) -> Erg<()> {
        // Der Speicher im Chip verträgt nicht beliebig viele Schreibvorgänge, deshalb nur bei einer Änderung
        let merker = daten_ordner().join("mainboard-aus.txt");
        if !self.speichern || e.mainboard_aus == merker.exists() {
            return Ok(());
        }
        let mut c = sperre(&self.chip);
        c.modus((!e.mainboard_aus).then(|| e.licht(&self.id).farbe))?;
        c.speichere()?;
        c.direkt()?;
        let ok = if e.mainboard_aus { std::fs::write(&merker, "Im Mainboard ist \"aus\" gespeichert.") } else { std::fs::remove_file(&merker) };
        ok.map_err(|f| f.to_string())
    }

    fn zeige(&mut self, b: &Bild) -> Erg<()> {
        let mut c = sperre(&self.chip);
        (0..self.leds).try_for_each(|i| c.farbe(i, b.farbe(i as f64 / self.leds as f64, i as u32)))
    }

    fn schlafe(&mut self, e: &Einstellungen) -> Erg<()> {
        if e.mainboard_aus || e.alles_aus { sperre(&self.chip).modus(None) } else { Ok(()) }
    }
}

const ANSCHLUESSE: usize = 4;
const BERICHT: u8 = 0xEC;

struct Strip {
    usb: Hid,
    chip: Option<Arc<Mutex<Chip>>>,
    chip_zuletzt: Option<Instant>,
    leds: [u32; ANSCHLUESSE],
}

pub fn oeffne_strip(a: &Arc<Arbeiter>) -> Erg<Box<dyn Treiber>> {
    let usb = Hid::oeffne(a.eintrag.usb.as_deref().unwrap_or_default(), "")?;
    // Die 12-Volt-Anschlüsse hängen am Chip des Mainboards. Ist es unbekannt, gehen nur die adressierbaren
    let board = system::mainboard();
    let chip = katalog::alle().into_iter().find(|e| e.mainboard.as_ref() == Some(&board)).and_then(|e| chip(&e.chip?).ok());
    a.melde(|i| i.kann = Kann { licht: true, anschluesse: ANSCHLUESSE, ..Default::default() });
    Ok(Box::new(Strip { usb, chip, chip_zuletzt: None, leds: [0; ANSCHLUESSE] }))
}

/// Schickt die Farben aller LEDs an einem Anschluss, höchstens 20 je Paket.
fn strom(usb: &Hid, kanal: u8, leds: u32, b: &Bild, zufall: u32) -> Erg<()> {
    for ab in (0..leds).step_by(20) {
        let n = (leds - ab).min(20);
        let letztes = if ab + n >= leds { 0x80 } else { 0 };
        let mut p = vec![0x40, kanal | letztes, ab as u8, n as u8];
        for i in ab..ab + n {
            let f = b.farbe(i as f64 / leds as f64, zufall + i);
            p.extend([f.r, f.g, f.b]);
        }
        usb.schreibe(BERICHT, &[&p])?;
    }
    Ok(())
}

impl Strip {
    fn modus(&self, wert: u8) -> Erg<()> {
        (0..ANSCHLUESSE).filter(|k| self.leds[*k] > 0).try_for_each(|k| self.usb.schreibe(BERICHT, &[&[0x3B, k as u8, 0, wert]]))
    }
}

impl Treiber for Strip {
    fn einstellen(&mut self, w: &Wahl, _: &Einstellungen) -> Erg<()> {
        self.leds = std::array::from_fn(|k| w.leds.get(k).copied().unwrap_or(0).min(120));
        self.chip_zuletzt = None;
        self.modus(0xFF)
    }

    fn zeige(&mut self, b: &Bild) -> Erg<()> {
        if let Some(c) = &self.chip
            && self.chip_zuletzt.is_none_or(|z| z.elapsed() >= Duration::from_millis(100))
        {
            self.chip_zuletzt = Some(Instant::now());
            let mut c = sperre(c);
            (BLENDE..LEDS).try_for_each(|i| c.farbe(i, b.farbe((i - BLENDE) as f64 * 0.5, i as u32)))?;
        }
        for (k, &leds) in self.leds.iter().enumerate() {
            strom(&self.usb, k as u8, leds, b, k as u32 * 120)?;
        }
        Ok(())
    }

    fn schlafe(&mut self, e: &Einstellungen) -> Erg<()> {
        if !e.mainboard_aus && !e.alles_aus {
            return Ok(());
        }
        self.modus(0)?;
        self.chip.as_ref().map_or(Ok(()), |c| sperre(c).modus(None))
    }
}

/// Neuere ASUS-Mainboards (Intel und AMD): Ein USB-Chip steuert die festen LEDs, die 12-Volt- und die adressierbaren Anschlüsse.
struct Board {
    usb: Hid,
    fest: u32,
    effekte: Vec<u8>,
    leds: Vec<u32>,
}

pub fn oeffne_board(a: &Arc<Arbeiter>) -> Erg<Box<dyn Treiber>> {
    let usb = Hid::aus_katalog(&a.eintrag)?;
    let frage = |befehl: &[u8], antwort: u8| -> Erg<Option<Vec<u8>>> {
        usb.schreibe(BERICHT, &[befehl])?;
        for _ in 0..4 {
            match usb.lies(500)? {
                Some(b) if b.len() >= 64 && b[1] == antwort => return Ok(Some(b)),
                Some(_) => {}
                None => return Ok(None),
            }
        }
        Ok(None)
    };
    let tabelle = frage(&[0xB0], 0x30)?.ok_or("Das Mainboard verrät nicht, welche LEDs es hat")?;
    let (anschluesse, fest) = (tabelle[4 + 0x02], tabelle[4 + 0x1B]);
    if anschluesse > 8 || fest > 60 {
        return Err(format!("Unglaubwürdige Angaben vom Mainboard: {fest} LEDs, {anschluesse} Anschlüsse"));
    }
    let mut gemeldet = vec![];
    for k in 0..16 {
        usb.schreibe(BERICHT, &[&[0x31, k]])?;
        match frage(&[0xB1], 0x31)? {
            Some(b) if b[2] == k && b[3] != 0 => gemeldet.push((k, b[3])),
            _ => break,
        }
    }
    let effekte = effektkanaele(&gemeldet, fest, anschluesse);
    // Einfaches Protokoll der ersten Generation, das können alle
    usb.schreibe(BERICHT, &[&[0x52, 0x53, 0x00, 0x01]])?;
    let _ = usb.lies(100)?;
    std::thread::sleep(Duration::from_millis(50));
    let b = Board { usb, fest: fest as u32, effekte, leds: vec![0; anschluesse as usize] };
    b.direkt()?;
    a.melde(|i| i.kann = Kann { licht: true, anschluesse: anschluesse as usize, ..Default::default() });
    Ok(Box::new(b))
}

/// Welche Kanäle auf direkte Steuerung geschaltet werden müssen. Alte Firmware meldet das nicht, dann gilt die übliche Reihenfolge.
fn effektkanaele(gemeldet: &[(u8, u8)], fest: u8, anschluesse: u8) -> Vec<u8> {
    let hat = |typ| gemeldet.iter().any(|(_, t)| *t == typ);
    if !gemeldet.is_empty() && (fest == 0 || gemeldet.iter().any(|(_, t)| t & 0xF0 == 0x10)) && (0..anschluesse).all(|i| hat(0x20 | i)) {
        return gemeldet.iter().map(|g| g.0).collect();
    }
    // Die Reihenfolge ist je nach Firmware anders, die Nummern sind dieselben
    (0..anschluesse + (fest > 0) as u8).collect()
}

impl Board {
    fn direkt(&self) -> Erg<()> {
        self.effekte.iter().try_for_each(|k| self.usb.schreibe(BERICHT, &[&[0x35, *k, 0, 0, 0xFF]]))
    }
}

impl Treiber for Board {
    fn einstellen(&mut self, w: &Wahl, _: &Einstellungen) -> Erg<()> {
        self.leds.iter_mut().enumerate().for_each(|(k, n)| *n = w.leds.get(k).copied().unwrap_or(0).min(120));
        Ok(())
    }

    fn zeige(&mut self, b: &Bild) -> Erg<()> {
        strom(&self.usb, 4, self.fest, b, 1000)?;
        self.leds.iter().enumerate().try_for_each(|(k, n)| strom(&self.usb, k as u8, *n, b, k as u32 * 120))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kanaele_mit_und_ohne_angabe_der_firmware() {
        // Beispiel aus OpenRGB: AULA3-AR32-0304 meldet drei feste und drei adressierbare Kanäle
        let gemeldet = [(0, 0x10), (1, 0x11), (2, 0x12), (3, 0x20), (4, 0x21), (5, 0x22)];
        assert_eq!(effektkanaele(&gemeldet, 5, 3), [0, 1, 2, 3, 4, 5]);
        assert_eq!(effektkanaele(&gemeldet[..4], 5, 3), [0, 1, 2, 3]);
        assert_eq!(effektkanaele(&[], 5, 2), [0, 1, 2]);
        assert_eq!(effektkanaele(&[], 0, 2), [0, 1]);
        assert_eq!(register("AUMA0-E6K5-0104"), Some((0x8100, 0x8160)));
        assert_eq!(register("DIMM_LED-0102"), None);
    }
}
