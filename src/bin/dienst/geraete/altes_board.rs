//! Ältere Mainboards von ASRock, Gigabyte und MSI: Der Beleuchtungschip hängt an der SMBus-Leitung statt am USB. Nach OpenRGB.
//! Die Effekte laufen im Chip. Die Befehle zum dauerhaften Speichern werden nie benutzt.
use super::{Arbeiter, Treiber};
use crate::kanal::Erg;
use crate::smbus::{Leitung, Smbus};
use gemeinsam::modell::{Effekt::*, *};
use gemeinsam::rechner::Bild;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, PartialEq, Debug)]
enum Chip {
    /// Vor Polychrome, eine einzige Zone
    AsrockAsr,
    /// Vorhandene Zonen
    AsrockV1(Vec<u8>),
    /// Vorhandene LEDs
    AsrockV2(Vec<u8>),
    GigabyteAlt,
    /// Fusion 2.0 ohne USB
    Gigabyte,
    Msi,
}
use Chip::*;

enum Schritt {
    Byte(u8, u8),
    Wort(u8, [u8; 2]),
    Block(u8, Vec<u8>),
    Warte(u64),
}
use Schritt::*;

struct Board<L> {
    bus: L,
    adr: u8,
    chip: Chip,
    zuletzt: Option<(Licht, f64)>,
}

/// Erkennt den Chip durch reines Lesen. `variante` nennt die Technik, wo der Chip selbst nichts verrät.
fn erkenne(bus: &impl Leitung, variante: &str) -> Option<(u8, Chip)> {
    match variante {
        "asrock" => {
            let vorhanden = || bus.lies_block(0x6A, 0x33).filter(|b| b.len() == 6);
            let chip = match bus.lies_block(0x6A, 0x00)?[..] {
                [1, _] => AsrockAsr,
                [2, _] => AsrockV1(vorhanden()?.iter().zip(0..).filter(|(n, _)| **n > 0).map(|(_, z)| z).collect()),
                [3, _] => {
                    let n = vorhanden()?;
                    let mut leds: Vec<u8> = (0..n[..5].iter().map(|n| *n as u16).sum::<u16>().min(25) as u8).collect();
                    // Der Anschluss für adressierbare Streifen hat eine feste Nummer
                    leds.extend((n[5] > 0).then_some(0x19));
                    AsrockV2(leds)
                }
                _ => return None,
            };
            Some((0x6A, chip))
        }
        "gigabyte-alt" => (bus.lies(0x28, 0xF2)? == 0xC4).then_some((0x28, GigabyteAlt)),
        "gigabyte" => bus.antwortet(0x68).then_some((0x68, Gigabyte)),
        "msi" => (bus.lies(0x29, 0xF1)? == 0x78 && bus.lies(0x29, 0xF2)? == 0x0A).then_some((0x29, Msi)),
        _ => None,
    }
}

/// Sitzt auf einem Mainboard dieses Herstellers so ein Chip?
pub fn chip_da(variante: &str) -> bool {
    Smbus::mainboard().iter().any(|bus| erkenne(bus, variante).is_some())
}

impl Chip {
    fn effekte(&self) -> Vec<Effekt> {
        let liste: &[Effekt] = match self {
            AsrockAsr => &[Aus, Statisch, Atmen, Welle, Farbwechsel, Blinken],
            AsrockV1(_) | AsrockV2(_) => &[Aus, Statisch, Atmen, Welle, Farbwechsel, Regenbogen, Lauflicht, Blinken],
            GigabyteAlt => &[Aus, Statisch, Atmen, Blinken],
            Gigabyte => &[Aus, Statisch, Atmen, Farbwechsel, Blinken],
            Msi => &[Aus, Statisch, Atmen, Regenbogen, Blinken],
        };
        liste.to_vec()
    }

    fn schritte(&self, l: &Licht, dimmer: f64) -> Vec<Schritt> {
        let effekt = l.effekt.oder(&self.effekte());
        let hell = l.helligkeit as f64 / 100.0 * dimmer;
        let [r, g, b] = if effekt == Aus { [0; 3] } else { [l.farbe.r, l.farbe.g, l.farbe.b].map(|k| (k as f64 * hell) as u8) };
        let tempo = |langsam: f64, schnell: f64| (langsam + (schnell - langsam) * l.tempo as f64 / 100.0).round() as u8;
        match self {
            AsrockAsr | AsrockV1(_) | AsrockV2(_) => {
                let v1 = matches!(self, AsrockV1(_));
                let (modus, takt) = match effekt {
                    Aus => (0x10, 0),
                    Atmen => (0x12, if *self == AsrockAsr { tempo(5.0, 0.0) } else { tempo(10.0, 2.0) }),
                    Blinken => (0x13, if *self == AsrockAsr { tempo(5.0, 0.0) } else { tempo(160.0, 5.0) }),
                    Farbwechsel => (0x14, if *self == AsrockAsr { tempo(5.0, 0.0) } else { tempo(160.0, 10.0) }),
                    Welle => match self { AsrockAsr => (0x18, tempo(5.0, 0.0)), AsrockV1(_) => (0x18, tempo(6.0, 1.0)), _ => (0x17, tempo(6.0, 1.0)) },
                    Regenbogen => (if v1 { 0x20 } else { 0x1E }, tempo(18.0, 2.0)),
                    Lauflicht => (if v1 { 0x1D } else { 0x1B }, tempo(32.0, 2.0)),
                    _ => (0x11, 0),
                };
                // Bei den ersten beiden Arten gehören Farbe und Tempo zum Register des Effekts
                let farbe = match effekt {
                    Aus => vec![],
                    Statisch => vec![r, g, b],
                    Welle | Regenbogen => vec![takt],
                    _ => vec![r, g, b, takt],
                };
                let mut s = vec![];
                let mut block = |reg, daten: Vec<u8>| s.extend([Block(reg, daten), Warte(1)]);
                match self {
                    AsrockV2(leds) => {
                        block(0x30, vec![modus]);
                        if !matches!(effekt, Aus | Statisch) {
                            block(modus, vec![takt]);
                        }
                        if !matches!(effekt, Aus | Farbwechsel | Regenbogen) {
                            for led in leds {
                                block(0x31, vec![*led]);
                                block(0x34, vec![r, g, b]);
                            }
                        }
                    }
                    AsrockV1(zonen) => {
                        for z in zonen {
                            block(0x32, vec![0]);
                            block(0x31, vec![*z]);
                            block(0x30, vec![modus]);
                            if effekt != Aus {
                                block(modus, farbe.clone());
                            }
                        }
                    }
                    _ => {
                        block(0x30, vec![modus]);
                        if effekt != Aus {
                            block(0x31, vec![0]);
                            block(modus, farbe);
                        }
                    }
                }
                s
            }
            GigabyteAlt => {
                let modus = match effekt { Atmen => 0x11, Blinken => 0x12, _ => 0x10 };
                let (t0, t1) = match l.tempo { 0..34 => (0x01E0u16, 0x4000u16), 34..67 => (0x00F0, 0x2000), _ => (0x0078, 0x1000) };
                let mut s = vec![Byte(0xF0, 0), Byte(0x02, 0x09)];
                for kanal in [0x00, 0x10] {
                    s.push(Byte(kanal + 3, modus));
                    s.extend([t0.to_be_bytes(), t1.to_be_bytes()].concat().into_iter().zip(6..).map(|(w, reg)| Byte(kanal + reg, w)));
                }
                s.push(Byte(0xF0, 1));
                for kanal in [0, 8] {
                    s.extend([Byte(kanal, r), Byte(kanal + 1, g), Byte(kanal + 2, b), Byte(kanal + 3, 1)]);
                }
                // Die Farbe gilt erst, wenn der Modus noch einmal kommt
                s.extend([Byte(0xF0, 0), Byte(0x03, modus), Byte(0x13, modus)]);
                s
            }
            Gigabyte => {
                let takt = tempo(4.0, 1.0);
                let mut led = [0u8; 16];
                (led[1], led[2], led[4], led[5], led[6]) = (match effekt { Atmen => 1, Farbwechsel => 3, Blinken => 5, _ => 4 }, 100, b, g, r);
                match effekt {
                    Atmen => led[8..12].copy_from_slice(&[0x20 * takt, 3 * takt, 0x20 * takt, 3 * takt]),
                    Farbwechsel => (led[2], led[9], led[14]) = ((hell * 100.0) as u8, 3 * takt, 7),
                    Blinken => led[8..15].copy_from_slice(&[0x64, 0, 0xC8, 0, 0xD0, 7, 5 - takt]),
                    _ => {}
                }
                // Je zwei LEDs in einem Paket, zehn gibt es
                let mut s: Vec<_> = (0..5).map(|i| Block(0x20 + 2 * i, led.repeat(2))).collect();
                s.push(Wort(0x17, [0xFF, 0x01]));
                s
            }
            Msi => {
                const ALLE: u16 = 0x07FF;
                const ZONEN: u16 = 0x047F;
                let farbe = |zonen: u16, [r, g, b]: [u8; 3]| {
                    let [unten, oben] = zonen.to_le_bytes();
                    [Byte(0x80, unten), Byte(0x81, oben), Byte(0x82, 0), Byte(0x83, 0), Byte(0x88, r), Byte(0x89, g), Byte(0x8A, b)]
                };
                // Der Chip überhört einzelne Befehle, deshalb dreimal
                let befehl = |reg: u8, wert: u8| [(); 3].into_iter().flat_map(move |_| [Byte(reg, wert), Warte(30)]);
                let mut s = vec![];
                for (zonen, modus) in [(ALLE, 0), (ZONEN, 2)] {
                    s.extend(farbe(zonen, [0; 3]));
                    s.push(Warte(30));
                    s.extend(befehl(0x9F, modus));
                    s.extend(farbe(zonen, [0; 3]));
                }
                if effekt != Aus {
                    s.extend(farbe(ZONEN, [r, g, b]));
                }
                match effekt {
                    Atmen => {
                        s.extend([Byte(0xE0, 0), Byte(0xE1, 0x0D)]);
                        s.extend(befehl(0x90, 2));
                    }
                    Blinken => {
                        s.extend([Byte(0xE0, 0), Byte(0xE1, 0x32), Byte(0xE2, 0x64)]);
                        s.extend(befehl(0x91, 2));
                    }
                    Regenbogen => {
                        s.push(Byte(0xE1, 3));
                        s.extend(befehl(0x95, 0));
                    }
                    _ => {}
                }
                s
            }
        }
    }
}

pub fn oeffne(a: &Arc<Arbeiter>) -> Erg<Box<dyn Treiber>> {
    let (bus, (adr, chip)) = Smbus::mainboard().into_iter().find_map(|b| Some((erkenne(&b, &a.eintrag.variante)?, b))).map(|(c, b)| (b, c)).ok_or("Beleuchtungschip nicht gefunden")?;
    a.melde(|i| i.kann = Kann { licht: true, im_chip: true, effekte: chip.effekte(), ..Default::default() });
    Ok(Box::new(Board { bus, adr, chip, zuletzt: None }))
}

impl<L: Leitung + Send> Treiber for Board<L> {
    fn bildabstand(&self) -> Duration {
        Duration::from_millis(100)
    }

    fn zeige(&mut self, b: &Bild) -> Erg<()> {
        let neu = (b.licht.clone(), b.dimmer);
        if self.zuletzt.as_ref() == Some(&neu) {
            return Ok(());
        }
        self.zuletzt = None;
        for s in self.chip.schritte(b.licht, b.dimmer) {
            match s {
                Byte(reg, w) => self.bus.schreibe(self.adr, reg, w)?,
                Wort(reg, w) => self.bus.schreibe_wort(self.adr, reg, w)?,
                Block(reg, w) => self.bus.schreibe_block(self.adr, reg, &w)?,
                Warte(ms) => std::thread::sleep(Duration::from_millis(ms)),
            }
        }
        self.zuletzt = Some(neu);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::smbus::Nachbau;

    fn zeige(bus: Nachbau, variante: &str, l: &Licht) -> Vec<(u8, u8, Vec<u8>)> {
        let protokoll = bus.protokoll.clone();
        let (adr, chip) = erkenne(&bus, variante).unwrap();
        assert!(protokoll.borrow().is_empty(), "Erkennen darf nichts schreiben");
        let mut b = Board { bus, adr, chip, zuletzt: None };
        b.zeige(&Bild::neu(l, 0.0, 1.0)).unwrap();
        let n = protokoll.borrow().len();
        b.zeige(&Bild::neu(l, 9.0, 1.0)).unwrap();
        assert_eq!(n, protokoll.borrow().len(), "Unverändertes Licht darf nichts schreiben");
        protokoll.take()
    }

    #[test]
    fn asrock() {
        let l = Licht { effekt: Atmen, farbe: rgb(1, 2, 3), helligkeit: 100, tempo: 100, ebenen: vec![] };
        let bus = |art, zonen: [u8; 6]| {
            let b = Nachbau::default();
            b.bloecke.borrow_mut().extend([((0x6A, 0), vec![art, 5]), ((0x6A, 0x33), zonen.to_vec())]);
            b
        };
        assert!(erkenne(&bus(9, [1; 6]), "asrock").is_none());
        assert_eq!(zeige(bus(1, [0; 6]), "asrock", &l), [(0x6A, 0x30, vec![0x12]), (0x6A, 0x31, vec![0]), (0x6A, 0x12, vec![1, 2, 3, 0])]);
        let p = zeige(bus(2, [0, 1, 0, 0, 0, 30]), "asrock", &l);
        assert_eq!((p.len(), &p[5], &p[7]), (8, &(0x6A, 0x31, vec![5]), &(0x6A, 0x12, vec![1, 2, 3, 2])));
        let p = zeige(bus(3, [1, 1, 0, 0, 0, 30]), "asrock", &Licht { effekt: Statisch, ..l });
        assert_eq!((p.len(), &p[0], &p[5]), (7, &(0x6A, 0x30, vec![0x11]), &(0x6A, 0x31, vec![0x19])));
    }

    #[test]
    fn gigabyte_und_msi() {
        let l = Licht { effekt: Statisch, farbe: rgb(1, 2, 3), helligkeit: 100, tempo: 100, ebenen: vec![] };
        let bus = Nachbau::default();
        bus.setze(0x68, 0, &[0]);
        let p = zeige(bus, "gigabyte", &l);
        assert_eq!((p.len(), &p[4].2[16..24], &p[5]), (6, &[0, 4, 100, 0, 3, 2, 1, 0][..], &(0x68, 0x17, vec![0xFF, 1])));
        let bus = Nachbau::default();
        bus.setze(0x28, 0xF2, &[0xC4]);
        let p = zeige(bus, "gigabyte-alt", &Licht { effekt: Blinken, ..l.clone() });
        assert_eq!(p[2..7].iter().map(|p| (p.1, p.2[0])).collect::<Vec<_>>(), [(3, 0x12), (6, 0), (7, 0x78), (8, 0x10), (9, 0)]);
        assert_eq!(p.last().unwrap(), &(0x28, 0x13, vec![0x12]));
        let bus = Nachbau::default();
        bus.setze(0x29, 0xF1, &[0x78, 0x0A]);
        let p = zeige(bus, "msi", &l);
        assert_eq!(p[p.len() - 7..].iter().map(|p| (p.1, p.2[0])).collect::<Vec<_>>(), [(0x80, 0x7F), (0x81, 4), (0x82, 0), (0x83, 0), (0x88, 1), (0x89, 2), (0x8A, 3)]);
    }
}
