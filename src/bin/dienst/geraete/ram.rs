//! RAM-Riegel vieler Marken. Jede Marke hat ihren eigenen Beleuchtungschip, die Befehle sind nach OpenRGB.
//! Alles bleibt im Arbeitsspeicher der Chips, dauerhaft gespeichert wird nichts. Der Speicher mit den Riegeldaten (0x50 bis 0x57) wird höchstens gelesen.
use super::ram_schutz::{self, Schutz};
use super::{Arbeiter, Treiber};
use crate::kanal::Erg;
use crate::smbus::Leitung;
use gemeinsam::modell::*;
use gemeinsam::rechner::Bild;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Chip {
    /// Läuft die Zählung der LEDs von oben nach unten?
    Corsair { umgekehrt: bool },
    /// Erstes Farbregister
    Ene(u16),
    Xtreem,
    Crucial,
    Fury,
    /// Alle Riegel hängen an einem Chip, hier das erste Farbregister dieses Riegels
    HyperX(u8),
    Viper,
    ViperSteel,
    Gigabyte,
}
use Chip::*;

struct Riegel {
    adr: u8,
    chip: Chip,
    zuletzt: Vec<Option<Rgb>>,
}

struct Ram<L> {
    bus: L,
    riegel: Vec<Riegel>,
    schutz: Schutz,
}

fn warte(ms: u64) {
    if !cfg!(test) {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

/// Prüfsumme über Daten von Corsair (CRC-8 mit 0x07)
fn crc8(daten: &[u8]) -> u8 {
    daten.iter().fold(0, |c, b| (0..8).fold(c ^ b, |c: u8, _| if c & 0x80 != 0 { c << 1 ^ 7 } else { c << 1 }))
}

/// Chips von ENE und ähnliche haben 16-Bit-Register hinter zwei Befehlen. Dazwischen darf kein anderes Programm ein Register wählen.
fn waehle(bus: &impl Leitung, adr: u8, reg: u16) -> Erg<()> {
    bus.schreibe_wort(adr, 0x00, reg.to_be_bytes())
}
fn lies16(bus: &impl Leitung, adr: u8, reg: u16) -> Option<u8> {
    bus.am_stueck(|| {
        waehle(bus, adr, reg)?;
        Ok(bus.lies(adr, 0x81))
    }).ok()?
}
fn schreibe16(bus: &impl Leitung, adr: u8, reg: u16, werte: &[u8]) -> Erg<()> {
    bus.am_stueck(|| {
        waehle(bus, adr, reg)?;
        // Mehrere Werte am Stück nur als Block, dabei zählt der Chip selbst weiter
        if let [w] = werte { bus.schreibe(adr, 0x01, *w) } else { bus.schreibe_block(adr, 0x03, werte) }
    })
}
fn text(bus: &impl Leitung, adr: u8, reg: u16) -> String {
    (0..16).map_while(|i| lies16(bus, adr, reg + i).filter(u8::is_ascii_graphic)).map(char::from).collect()
}

/// Nach dem Einschalten sitzen alle Riegel auf derselben Adresse. Jeder bekommt der Reihe nach eine eigene, freie.
/// `ist_chip` prüft durch reines Lesen, ob dort wirklich so ein Chip sitzt.
fn verteile(bus: &impl Leitung, gemeinsam: u8, frei: &[u8], ist_chip: impl Fn(u8) -> bool, zuweisen: impl Fn(u8, u8) -> Erg<()>) -> Erg<()> {
    let mut frei = frei.iter();
    for platz in 0..8 {
        if !ist_chip(gemeinsam) {
            break;
        }
        let Some(adr) = frei.find(|a| !bus.antwortet(**a)) else { break };
        zuweisen(platz, adr << 1)?;
        warte(1);
    }
    Ok(())
}

fn corsair(bus: &impl Leitung) -> Erg<Vec<Riegel>> {
    let mut gefunden = vec![];
    for adr in (0x58..=0x5F).chain(0x18..=0x1F) {
        if !matches!(bus.lies(adr, 0x43), Some(0x1A..=0x1C)) || !matches!(bus.lies(adr, 0x44), Some(1 | 3 | 4)) {
            continue;
        }
        bus.schreibe(adr, 0x61, 0)?;
        bus.schreibe(adr, 0x21, 0)?;
        let info: Vec<u8> = (0..32).map_while(|_| bus.lies(adr, 0x40)).collect();
        if info.len() < 32 || bus.lies(adr, 0x42) != Some(crc8(&info)) || info[..2] != [0x1C, 0x1B] {
            continue;
        }
        if info[28] < 4 {
            return Err("Die Firmware dieser Riegel ist zu alt. Corsair iCUE kann sie einmalig aktualisieren".into());
        }
        let (leds, umgekehrt) = match info[3] {
            1 | 3 | 7 | 9 | 0x0A => (10, false),
            2 | 6 | 8 => (12, true),
            4 | 0x0B => (6, false),
            n => return Err(format!("Unbekannter Corsair-RAM {n:02X}{:02X}", info[2])),
        };
        gefunden.push(Riegel { adr, chip: Corsair { umgekehrt }, zuletzt: vec![None; leds] });
    }
    Ok(gefunden)
}

// 0x4F fehlt hier, dort kann der Chip eines ASUS-Mainboards sitzen
const ENE_FREI: [u8; 15] = [0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x78, 0x66, 0x67, 0x39, 0x3A, 0x3B, 0x3C, 0x3D];

fn ist_ene(bus: &impl Leitung, adr: u8) -> bool {
    bus.antwortet(adr) && (0..16).all(|i| bus.lies(adr, 0xA0 + i) == Some(i))
}

fn ene_ddr4(bus: &impl Leitung) -> Erg<Vec<Riegel>> {
    verteile(bus, 0x77, &ENE_FREI, |adr| ist_ene(bus, adr), |platz, adr| {
        schreibe16(bus, 0x77, 0x80F8, &[platz])?;
        schreibe16(bus, 0x77, 0x80F9, &[adr])
    })?;
    ene(bus, ENE_FREI.into_iter().chain([0x77]))
}

/// DDR5-Riegel haben ab dem Einschalten feste Adressen, verteilt wird deshalb nichts. Andere Adressen bleiben unberührt:
/// Schon das Abfragen kann dort den PC anhalten, siehe https://gitlab.com/CalcProgrammer1/OpenRGB/-/issues/4934
fn ene_ddr5(bus: &impl Leitung) -> Erg<Vec<Riegel>> {
    ene(bus, 0x70..=0x77)
}

fn ene(bus: &impl Leitung, adressen: impl Iterator<Item = u8>) -> Erg<Vec<Riegel>> {
    let mut gefunden = vec![];
    for adr in adressen.filter(|a| ist_ene(bus, *a)) {
        // Crucial verwendet einen Chip, der sich genauso meldet, aber andere Befehle hat
        if text(bus, adr, 0x1030) == "Micron" {
            continue;
        }
        let name = text(bus, adr, 0x1000);
        let (farben, platz) = match name.as_str() {
            "LED-0116" | "DIMM_LED-0102" | "DIMM_LED-0103" | "AUMA0-E8K4-0101" => (0x8000, 5),
            "AUDA0-E6K5-0101" | "AUMA0-E6K5-0104" | "AUMA0-E6K5-0105" | "AUMA0-E6K5-0106" => (0x8100, 10),
            n => return Err(format!("Unbekannter Beleuchtungschip {n}")),
        };
        let Some(leds @ 1..) = lies16(bus, adr, 0x1C02).filter(|n| *n <= platz) else { continue };
        gefunden.push(Riegel { adr, chip: Ene(farben), zuletzt: vec![None; leds as usize] });
    }
    // Erst umschalten, wenn alle Riegel erkannt sind. Ein unbekannter bricht vorher ab
    for r in &gefunden {
        for (reg, wert) in [(0x8021, 1), (0x80A0, 1), (0x8020, 1), (0x80A0, 1)] {
            schreibe16(bus, r.adr, reg, &[wert])?;
        }
    }
    Ok(gefunden)
}

fn xtreem(bus: &impl Leitung) -> Erg<Vec<Riegel>> {
    let frei: Vec<u8> = ENE_FREI.into_iter().filter(|a| !matches!(a, 0x66 | 0x67)).collect();
    let da = |adr| bus.antwortet(adr) && (0x90..=0xA0).all(|i| bus.lies(adr, i) == Some(i - 0x80));
    verteile(bus, 0x77, &frei, da, |platz, adr| {
        schreibe16(bus, 0x77, 0xE0F8, &[platz])?;
        schreibe16(bus, 0x77, 0xE0F9, &[adr])
    })?;
    let gefunden: Vec<_> = frei.into_iter().filter(|a| da(*a)).map(|adr| Riegel { adr, chip: Xtreem, zuletzt: vec![None; 15] }).collect();
    for r in &gefunden {
        schreibe16(bus, r.adr, 0xE020, &[1])?;
        schreibe16(bus, r.adr, 0xE02F, &[1])?;
    }
    Ok(gefunden)
}

fn crucial(bus: &impl Leitung) -> Erg<Vec<Riegel>> {
    const FREI: [u8; 8] = [0x39, 0x3A, 0x3B, 0x3C, 0x20, 0x21, 0x22, 0x23];
    let da = |adr| {
        bus.antwortet(adr) && (0..16).all(|i| bus.lies(adr, 0xA0 + i) == Some(i)) && [0x1025, 0x1030].iter().any(|r| text(bus, adr, *r) == "Micron")
    };
    let befehl = |adr, reg: u16, werte: &[u8]| werte.iter().enumerate().try_for_each(|(i, w)| schreibe16(bus, adr, reg + i as u16, &[*w]));
    verteile(bus, 0x27, &FREI, da, |platz, neu| befehl(0x27, 0x82EE, &[platz, neu, 0xF0]))?;
    let gefunden: Vec<_> = FREI.into_iter().filter(|a| da(*a)).map(|adr| Riegel { adr, chip: Crucial, zuletzt: vec![None; 8] }).collect();
    for r in &gefunden {
        befehl(r.adr, 0x820F, &[0xCF])?;
        befehl(r.adr, 0x82EE, &[0, 0x10, 0x84])?;
    }
    Ok(gefunden)
}

/// Kingston FURY: DDR4 ab Adresse 0x58, DDR5 ab 0x60
fn fury(bus: &impl Leitung, erste: u8) -> Erg<Vec<Riegel>> {
    let (leds, modelle): (_, &[u8]) = if erste == 0x58 { (10, &[0x21, 0x23]) } else { (12, &[0x10, 0x11, 0x12, 0x15]) };
    let mut gefunden = vec![];
    for adr in (erste..erste + 8).filter(|a| bus.antwortet(*a)) {
        // Erst nach diesem Befehl gibt sich der Chip zu erkennen
        if bus.schreibe(adr, 0x08, 0x53).is_err() {
            continue;
        }
        warte(10);
        let lies = |reg| bus.lies_wort(adr, reg).map(|w| w[1]);
        let echt = (1..5).map_while(lies).eq(*b"FURY") && lies(6).is_some_and(|m| modelle.contains(&m));
        bus.schreibe(adr, 0x08, 0x44)?;
        warte(10);
        if echt {
            gefunden.push(Riegel { adr, chip: Fury, zuletzt: vec![None; leds] });
        }
    }
    let n = gefunden.len().min(4) as u8;
    for (reg, wert) in [(0x08, 0x53), (0x09, 0x10), (0x20, 100), (0x27, n), (0x08, 0x44)] {
        gefunden.iter().try_for_each(|r| bus.schreibe(r.adr, reg, wert))?;
        warte(10);
    }
    Ok(gefunden)
}

fn oeffne_chips<L: Leitung>(bus: L, variante: &str) -> Erg<Ram<L>> {
    let fest = |adr, chip, leds| Riegel { adr, chip, zuletzt: vec![None; leds] };
    let riegel = match variante {
        "corsair" => corsair(&bus)?,
        "ene" => ene_ddr4(&bus)?,
        "ene-ddr5" => ene_ddr5(&bus)?,
        // Dieselbe Marke hat zwei verschiedene Chips
        "ene-xtreem" => match xtreem(&bus)? {
            r if r.is_empty() => ene_ddr4(&bus)?,
            r => r,
        },
        "crucial" => crucial(&bus)?,
        "fury-ddr4" => fury(&bus, 0x58)?,
        "fury-ddr5" => fury(&bus, 0x60)?,
        "hyperx" if bus.antwortet(0x27) => {
            let r: Vec<_> = (0..4).filter(|i| bus.antwortet(0x50 + i)).map(|i| fest(0x27, HyperX(0x11 + 0x30 * i), 5)).collect();
            [(0xE1, 1), (0xE5, 0x21), (0xE1, 2), (0xE1, 3)].iter().try_for_each(|(reg, w)| bus.schreibe(0x27, *reg, *w))?;
            r
        }
        // Alle Riegel hören auf dieselbe Adresse und zeigen dasselbe
        "viper" if bus.antwortet(0x77) => {
            [(0xFF, [0xFF; 3]), (0x01, [4, 0, 0]), (0x03, [7, 0, 0])].iter().try_for_each(|(reg, w)| viper(&bus, *reg, *w))?;
            vec![fest(0x77, Viper, 5)]
        }
        "viper-steel" if bus.antwortet(0x77) => vec![fest(0x77, ViperSteel, 5)],
        "gigabyte" if bus.antwortet(0x67) => {
            bus.schreibe(0x67, 0xE1, 1)?;
            let echt = bus.lies_wort(0x67, 0xED) == Some([0x82, 0x32]) && bus.lies_wort(0x67, 0xEB) == Some([0x00, 0x08]);
            if echt { vec![fest(0x67, Gigabyte, 6)] } else { vec![] }
        }
        _ => vec![],
    };
    if riegel.is_empty() {
        return Err("Kein Beleuchtungschip gefunden. Wahrscheinlich hat dieser RAM kein Licht".into());
    }
    Ok(Ram { bus, riegel, schutz: Schutz::default() })
}

/// Patriot schickt drei Werte in zwei Befehlen.
fn viper(bus: &impl Leitung, reg: u8, [a, b, c]: [u8; 3]) -> Erg<()> {
    bus.schreibe(0x77, reg, a)?;
    bus.schreibe(0x77, c, b)
}

fn gigabyte(led: usize, f: Rgb) -> [u8; 32] {
    let mut p = [0; 32];
    p[0] = 1 << led;
    (p[9], p[10], p[12], p[13], p[14]) = (2, 100, f.b, f.g, f.r);
    (p[16], p[22], p[29], p[30]) = (1, 2, 1, 1);
    p
}

pub fn oeffne(a: &Arc<Arbeiter>) -> Erg<Box<dyn Treiber>> {
    let (bus, schutz) = ram_schutz::oeffne()?;
    let r = Ram { schutz, ..oeffne_chips(bus, &a.eintrag.variante)? };
    r.schutz.vergleiche(&r.bus)?;
    a.melde(|i| i.kann = Kann { licht: true, ebenen: true, ..Default::default() });
    Ok(Box::new(r))
}

impl<L: Leitung> Ram<L> {
    /// Schickt nur, was sich geändert hat: Die Leitung ist langsam und andere Programme brauchen sie auch.
    fn schreibe(&self, r: &Riegel, farben: &[Rgb]) -> Erg<()> {
        let (bus, adr) = (&self.bus, r.adr);
        let neu = || farben.iter().copied().enumerate().filter(|(i, f)| r.zuletzt[*i] != Some(*f));
        match r.chip {
            Corsair { umgekehrt } => {
                let mut p = vec![farben.len() as u8];
                let rgb = |f: &Rgb| [f.r, f.g, f.b];
                if umgekehrt { p.extend(farben.iter().rev().flat_map(rgb)) } else { p.extend(farben.iter().flat_map(rgb)) }
                p.push(crc8(&p));
                p.chunks(32).enumerate().try_for_each(|(i, t)| bus.schreibe_block(adr, 0x31 + i as u8, t))
            }
            // Farben als Rot, Blau, Grün
            Ene(erstes) => neu().try_for_each(|(i, f)| schreibe16(bus, adr, erstes + 3 * i as u16, &[f.r, f.b, f.g])),
            // Die LEDs sind abwechselnd von beiden Enden her nummeriert
            Xtreem => neu().try_for_each(|(i, f)| schreibe16(bus, adr, 0xE100 + 3 * if i % 2 == 0 { i / 2 } else { 14 - i / 2 } as u16, &[f.r, f.b, f.g])),
            Crucial => {
                let farbe = |f: fn(&Rgb) -> u8| farben.iter().map(f).collect::<Vec<_>>();
                schreibe16(bus, adr, 0x8300, &farbe(|f| f.r))?;
                schreibe16(bus, adr, 0x8340, &farbe(|f| f.g))?;
                schreibe16(bus, adr, 0x8380, &farbe(|f| f.b))
            }
            Fury => {
                bus.schreibe(adr, 0x08, 0x53)?;
                warte(10);
                for (i, f) in neu() {
                    let reg = 0x50 + 3 * i as u8;
                    for (reg, wert) in [(reg, f.r), (reg + 1, f.g), (reg + 2, f.b)] {
                        bus.schreibe(adr, reg, wert)?;
                    }
                    warte(10);
                }
                bus.schreibe(adr, 0x08, 0x44)?;
                warte(10);
                Ok(())
            }
            HyperX(erstes) => {
                bus.schreibe(adr, 0xE1, 1)?;
                for (i, f) in neu() {
                    let reg = erstes + 3 * i as u8;
                    for (reg, wert) in [(reg, f.r), (reg + 1, f.g), (reg + 2, f.b), (reg + 0x10, 100)] {
                        bus.schreibe(adr, reg, wert)?;
                    }
                }
                bus.schreibe(adr, 0xE1, 2)?;
                bus.schreibe(adr, 0xE1, 3)
            }
            Viper => neu().try_for_each(|(i, f)| viper(bus, 0x3B + i as u8, [f.r, f.b, f.g])),
            ViperSteel => neu().try_for_each(|(i, f)| viper(bus, 0x17 + i as u8, [f.r, f.b, f.g])),
            Gigabyte => neu().try_for_each(|(i, f)| {
                // Nach dem ersten Mal reicht der Anfang des Pakets
                let p = gigabyte(i, f);
                bus.schreibe_block(adr, 0x20, if r.zuletzt[i].is_some() { &p[..15] } else { &p })?;
                bus.schreibe(adr, 0x28, 0x0F)
            }),
        }
    }
}

impl<L: Leitung + Send> Treiber for Ram<L> {
    fn bildabstand(&self) -> Duration {
        Duration::from_millis(if self.riegel[0].chip == Fury { 500 } else { 150 })
    }

    fn zeige(&mut self, b: &Bild) -> Erg<()> {
        self.schutz.vor_bild()?;
        let n = self.riegel.len();
        for i in 0..n {
            let leds = self.riegel[i].zuletzt.len();
            // Die Welle läuft über alle Riegel hinweg
            let farben: Vec<Rgb> = (0..leds).map(|l| b.farbe((i as f64 + l as f64 / leds as f64) / n as f64, (i * leds + l) as u32)).collect();
            if self.riegel[i].zuletzt.iter().zip(&farben).any(|(a, b)| *a != Some(*b)) {
                self.schreibe(&self.riegel[i], &farben)?;
                self.riegel[i].zuletzt = farben.into_iter().map(Some).collect();
            }
        }
        self.schutz.nach_bild(&self.bus)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::smbus::Nachbau;

    fn zeige(r: &mut Ram<Nachbau>, f: Rgb) -> Vec<(u8, u8, Vec<u8>)> {
        r.bus.protokoll.borrow_mut().clear();
        r.zeige(&Bild::neu(&Licht { farbe: f, ..Licht::default() }, 0.0, 1.0)).unwrap();
        r.bus.protokoll.take()
    }

    #[test]
    fn ohne_passenden_chip_wird_nichts_geschrieben() {
        for v in ["corsair", "ene", "ene-ddr5", "ene-xtreem", "crucial", "fury-ddr4", "fury-ddr5", "hyperx", "viper", "viper-steel", "gigabyte"] {
            // Nur der Speicher mit den Riegeldaten und ein Temperaturfühler antworten
            let bus = Nachbau::default();
            for adr in [0x50, 0x52, 0x18, 0x1A] {
                bus.setze(adr, 0, &[0; 256]);
            }
            let protokoll = bus.protokoll.clone();
            assert!(oeffne_chips(bus, v).is_err(), "{v}");
            assert!(protokoll.borrow().is_empty(), "{v}: {:?}", protokoll.borrow());
        }
    }

    #[test]
    fn corsair_paket_mit_pruefsumme() {
        assert_eq!(crc8(b"123456789"), 0xF4);
        let mut info = [0u8; 32];
        (info[0], info[1], info[3], info[28]) = (0x1C, 0x1B, 4, 4);
        let bus = Nachbau::default();
        bus.setze(0x59, 0x43, &[0x1B, 4]);
        bus.setze(0x59, 0x42, &[crc8(&info)]);
        bus.reihe.borrow_mut().insert((0x59, 0x40), info.to_vec().into());
        let mut r = oeffne_chips(bus, "corsair").unwrap();
        let p = zeige(&mut r, rgb(1, 2, 3));
        assert_eq!((p.len(), p[0].1, &p[0].2[..7]), (1, 0x31, &[6, 1, 2, 3, 1, 2, 3][..]));
        assert_eq!(p[0].2[19], crc8(&p[0].2[..19]));
        // Gleiches Bild: nichts zu tun
        assert!(zeige(&mut r, rgb(1, 2, 3)).is_empty());
    }

    #[test]
    fn ene_riegel_bekommen_eigene_adressen() {
        let bus = Nachbau::default();
        bus.setze(0x77, 0xA0, &std::array::from_fn::<u8, 16, _>(|i| i as u8));
        bus.namen.borrow_mut().insert(0x77, ("DIMM_LED-0103".into(), 5));
        bus.riegel.set(2);
        let mut r = oeffne_chips(bus, "ene").unwrap();
        assert_eq!(r.riegel.iter().map(|r| (r.adr, r.chip, r.zuletzt.len())).collect::<Vec<_>>(), [(0x70, Ene(0x8000), 5), (0x71, Ene(0x8000), 5)]);
        let p = zeige(&mut r, rgb(1, 2, 3));
        // Register 0x8003 ist die zweite LED, Farben als Rot, Blau, Grün
        assert_eq!(p[2..4], [(0x70, 0, vec![0x80, 0x03]), (0x70, 3, vec![1, 3, 2])]);
        assert_eq!(p.len(), 20);
        assert!(p.iter().all(|p| p.0 == 0x70 || p.0 == 0x71));
    }

    #[test]
    fn ddr5_spricht_nur_die_festen_adressen_an() {
        let bus = Nachbau::default();
        // Zwei Riegel, dazu ein gleicher Chip außerhalb des Bereichs und der Speicher mit den Riegeldaten
        for adr in [0x71, 0x73, 0x78] {
            bus.setze(adr, 0xA0, &std::array::from_fn::<u8, 16, _>(|i| i as u8));
            bus.namen.borrow_mut().insert(adr, ("AUDA0-E6K5-0101".into(), 8));
        }
        bus.setze(0x51, 0, &[0; 256]);
        let gefragt = bus.gefragt.clone();
        let mut r = oeffne_chips(bus, "ene-ddr5").unwrap();
        assert_eq!(r.riegel.iter().map(|r| (r.adr, r.chip, r.zuletzt.len())).collect::<Vec<_>>(), [(0x71, Ene(0x8100), 8), (0x73, Ene(0x8100), 8)]);
        assert!(r.bus.protokoll.borrow().iter().all(|p| p.0 == 0x71 || p.0 == 0x73));
        assert!(!zeige(&mut r, rgb(1, 2, 3)).is_empty());
        assert_eq!(gefragt.borrow().iter().copied().collect::<Vec<_>>(), (0x70..=0x77).collect::<Vec<_>>());
    }

    #[test]
    fn unbekannter_chip_bricht_vor_dem_umschalten_ab() {
        let bus = Nachbau::default();
        for (adr, name) in [(0x71, "AUDA0-E6K5-0101"), (0x73, "FREMD-0001")] {
            bus.setze(adr, 0xA0, &std::array::from_fn::<u8, 16, _>(|i| i as u8));
            bus.namen.borrow_mut().insert(adr, (name.into(), 8));
        }
        let protokoll = bus.protokoll.clone();
        assert!(oeffne_chips(bus, "ene-ddr5").is_err_and(|f| f.contains("FREMD-0001")));
        // Befehl 0 wählt nur das Register zum Lesen, verändert wird nichts
        assert!(protokoll.borrow().iter().all(|p| p.1 == 0));
    }

    #[test]
    fn ddr5_ist_im_katalog_richtig_eingetragen() {
        for e in gemeinsam::katalog::alle().iter().filter(|e| e.treiber == "ram") {
            let ddr5 = e.ram.as_deref().is_some_and(|r| ["F5-", "AX5U", "KD5", "TEAMGROUP-UD5"].contains(&r));
            assert_eq!(e.variante == "ene-ddr5", ddr5, "{}", e.id);
        }
    }

    #[test]
    fn fury_und_gigabyte() {
        let bus = Nachbau::default();
        // Gelesen wird ein Wort, der Wert steht im zweiten Byte
        bus.setze(0x61, 0, &[0, 0, b'F', b'U', b'R', b'Y', 0, 0x10]);
        let mut r = oeffne_chips(bus, "fury-ddr5").unwrap();
        let p = zeige(&mut r, rgb(1, 2, 3));
        assert_eq!((p.len(), &p[0], &p[4]), (38, &(0x61, 8, vec![0x53]), &(0x61, 0x53, vec![1])));

        let bus = Nachbau::default();
        bus.setze(0x67, 0xEB, &[0, 8, 0x82, 0x32]);
        let mut r = oeffne_chips(bus, "gigabyte").unwrap();
        let lang = zeige(&mut r, rgb(1, 2, 3));
        assert_eq!((lang.len(), lang[2].2.len(), &lang[2].2[..15]), (12, 32, &[2, 0, 0, 0, 0, 0, 0, 0, 0, 2, 100, 0, 3, 2, 1][..]));
        assert_eq!(zeige(&mut r, rgb(9, 2, 3))[0].2.len(), 15);
    }
}
