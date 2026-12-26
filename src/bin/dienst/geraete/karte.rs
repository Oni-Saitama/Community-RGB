//! Grafikkarten aller Marken mit Chips von AMD und NVIDIA. Jede Marke hat ihren eigenen Beleuchtungschip, die Befehle sind nach OpenRGB.
//! Die Effekte laufen im Chip. Die Befehle zum dauerhaften Speichern werden nie benutzt.
use super::msi_gpu::msi;
use super::{Arbeiter, Treiber};
use crate::{amd, nvidia};
use crate::kanal::Erg;
use gemeinsam::modell::{Effekt::*, *};
use gemeinsam::rechner::Bild;
use std::sync::Arc;
use std::thread::sleep;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Chip {
    Msi,
    SapphireV1,
    SapphireV3,
    AsusAlt,
    /// Anzahl LEDs
    Ene(u8),
    PowercolorV1,
    PowercolorV2,
    /// Vorhandene Kanäle als Bits
    Asrock(u16),
    Gigabyte,
    /// Erste Zone und Anzahl
    GigabyteNeu(u8, u8),
    /// Braucht dieser Chip acht statt vier Bytes je Befehl?
    GigabyteAlt(bool),
    MsiNeu,
    PalitV1,
    Palit,
    EvgaV2,
    /// Vorhandene Zonen als Bits
    EvgaV3(u8),
    Colorful,
    ColorfulNeu,
    Pny,
}
use Chip::*;

/// Die Leitung zum Beleuchtungschip.
enum Karte {
    Amd(amd::Karte),
    Nvidia(nvidia::Karte),
}

impl Karte {
    fn lies<const N: usize>(&self, adr: u8, reg: u8) -> Option<[u8; N]> {
        match self { Karte::Amd(k) => k.lies(adr, reg), Karte::Nvidia(k) => k.lies(adr, Some(reg)) }
    }
    /// Holt eine Antwort ab, ohne vorher ein Register zu nennen.
    fn antwort<const N: usize>(&self, adr: u8) -> Option<[u8; N]> {
        match self { Karte::Amd(k) => k.lies(adr, 0), Karte::Nvidia(k) => k.lies(adr, None) }
    }
    fn schreibe(&self, adr: u8, daten: &[u8]) -> Erg<()> {
        match self { Karte::Amd(k) => k.schreibe(adr, daten), Karte::Nvidia(k) => k.schreibe(adr, daten) }
    }
}

struct Beleuchtung {
    karte: Karte,
    adr: u8,
    chip: Chip,
    zuletzt: Vec<Vec<u8>>,
}

fn ms(n: u64) {
    sleep(Duration::from_millis(n));
}

/// Erkennt den Chip an seiner Antwort. "variante" aus dem Katalog nennt ihn und seine Adresse.
fn erkenne(k: &Karte, name: &str, adr: u8) -> Option<Chip> {
    let ist = |reg, wert| k.lies::<1>(adr, reg) == Some([wert]);
    match name {
        // Diese verraten sich nicht weiter. Sie müssen antworten, und das Kartenmodell passt genau
        "msi" => k.lies::<1>(adr, 0x22).map(|_| Msi),
        "msi-neu" => k.lies::<1>(adr, 0x22).map(|_| MsiNeu),
        "pny" => k.lies::<1>(adr, 2).map(|_| Pny),
        "palit-v1" => (k.lies(adr, 7) == Some(*b"PALIT")).then_some(PalitV1),
        "palit" => (ist(0, 0) && k.lies::<1>(adr, 0xE0).is_some_and(|b| b[0] < 5)).then_some(Palit),
        "evga-v2" => matches!(k.lies(adr, 0x60), Some([0 | 1 | 0x0F | 0x22])).then_some(EvgaV2),
        "evga-v3" => {
            // Das erste Byte nennt jeweils die Länge
            k.lies::<6>(adr, 0xB1).filter(|b| b[0] != 0xFF && b[4..] != [0xFF; 2])?;
            let b = k.lies::<10>(adr, 0xC0)?;
            let zonen = (0..4).filter(|z| (1..=60).contains(&b[5 + z])).fold(0, |m, z| m | 1 << z);
            (zonen != 0).then_some(EvgaV3(zonen))
        }
        "colorful" | "colorful-neu" => {
            k.schreibe(adr, &[0xAA, 0xEF, 0x81, 0x02, 0x1C, 0x02]).ok()?;
            k.antwort::<64>(adr).filter(|b| b[..3] == [0xAA, 0xEF, 0x81]).map(|_| if name == "colorful" { Colorful } else { ColorfulNeu })
        }
        "gigabyte-alt" => {
            // Dieser Chip will jedes Byte einzeln
            let lang = adr == 0x62;
            gigabyte_alt(lang, &[0xAB, 0, 0, 0]).iter().try_for_each(|p| k.schreibe(adr, p)).ok()?;
            let b: Vec<u8> = (0..4).filter_map(|_| k.antwort::<1>(adr)).map(|b| b[0]).collect();
            matches!(b[..], [0xAB, 0x10 | 0x11 | 0x12 | 0x14, ..]).then_some(GigabyteAlt(lang))
        }
        "sapphire-v1" => k.lies::<1>(adr, 0).map(|_| SapphireV1),
        "sapphire-v3" => k.lies::<1>(adr, 0).map(|_| SapphireV3),
        "asus-alt" => (ist(0x20, 0x15) && ist(0x21, 0x89)).then_some(AsusAlt),
        "asus" => {
            if !(0..16).all(|i| ist(0xA0 + i, i)) {
                return None;
            }
            let lies = |reg: u16| {
                k.schreibe(adr, &[&[0][..], &reg.to_be_bytes()].concat()).ok()?;
                k.lies::<1>(adr, 0x81).map(|b| b[0])
            };
            let name: String = (0..16).map_while(|i| lies(0x1000 + i).filter(u8::is_ascii_graphic)).map(char::from).collect();
            let n = lies(ene_leds(&name)?)?;
            (1..=32).contains(&n).then_some(Ene(n))
        }
        "powercolor-v1" => (k.lies(adr, 0x90) == Some([1, 5, 0])).then_some(PowercolorV1),
        "powercolor-v2" => matches!(k.lies(adr, 0x82), Some([1, 5 | 0x32, 0])).then_some(PowercolorV2),
        "asrock" => {
            k.schreibe(adr, &asrock(0x14, 1, &[])).ok()?;
            ms(20);
            let b = k.antwort::<32>(adr)?;
            let kanaele = u16::from_le_bytes([b[4], b[5]]);
            (kanaele != 0 && kanaele != 0xFFFF).then_some(Asrock(kanaele))
        }
        "gigabyte" => {
            k.schreibe(adr, &[0xAB, 0, 0, 0, 0, 0, 0, 0]).ok()?;
            // Ein Bus, der nur das Geschriebene zurückgibt, ist kein Beleuchtungschip
            k.antwort::<4>(adr).filter(|b| b[0] == 0xAB && b[1..] != [0xAB; 3]).map(|_| Gigabyte)
        }
        "gigabyte-neu" | "gigabyte-neu-1" | "gigabyte-neu-3" | "gigabyte-neu-4" => {
            k.schreibe(adr, &gigabyte_neu(&[0x10, 1])).ok()?;
            let (ab, zonen) = match name { "gigabyte-neu-1" => (0, 1), "gigabyte-neu-3" => (0, 3), "gigabyte-neu-4" => (1, 4), _ => (0, 6) };
            matches!(k.antwort::<4>(adr)?, [1, 1 | 2, 1, _]).then_some(GigabyteNeu(ab, zonen))
        }
        _ => None,
    }
}

/// Wo dieser Chip die Zahl seiner LEDs verrät. Unbekannte Fassungen werden nicht angerührt.
fn ene_leds(name: &str) -> Option<u16> {
    match name.strip_prefix("AUMA0-E6K5-")? {
        "0104" | "0105" | "0106" => Some(0x1C02),
        "0107" | "0008" | "1107" | "1110" | "1111" | "1113" | "1114" => Some(0x1C03),
        _ => None,
    }
}

fn asrock(befehl: u8, unter: u8, daten: &[u8]) -> Vec<u8> {
    let mut p = vec![befehl, 0, unter];
    p.extend(daten);
    p.resize(12, 0);
    p
}

/// So viele LEDs spricht OpenRGB bei PNY-Karten einzeln an.
const PNY_LEDS: u8 = 3;

/// Jedes Byte ist ein eigenes Paket.
fn gigabyte_alt(lang: bool, daten: &[u8; 4]) -> Vec<Vec<u8>> {
    daten.iter().chain([0; 4][..if lang { 4 } else { 0 }].iter()).map(|b| vec![*b]).collect()
}

/// Am Ende steht die Summe aller Bytes.
fn colorful(daten: &[u8]) -> Vec<u8> {
    let summe: u16 = daten.iter().map(|b| *b as u16).sum();
    [daten, &summe.to_le_bytes()].concat()
}

fn gigabyte_neu(daten: &[u8]) -> Vec<u8> {
    let mut p = daten.to_vec();
    p.resize(64, 0);
    p
}

impl Chip {
    fn effekte(self) -> Vec<Effekt> {
        let liste: &[Effekt] = match self {
            Msi => &[],
            MsiNeu => &[Aus, Statisch, Atmen, Welle, Farbwechsel, Regenbogen, Lauflicht, Blinken],
            PalitV1 | ColorfulNeu => &[Aus, Statisch],
            Palit => &[Aus, Statisch, Atmen, Farbwechsel, Blinken],
            EvgaV2 => &[Aus, Statisch, Atmen, Regenbogen],
            EvgaV3(_) => &[Aus, Statisch, Atmen, Welle, Farbwechsel, Regenbogen],
            Colorful => &[Aus, Statisch, Atmen, Farbwechsel],
            Pny => &[Aus, Statisch, Atmen, Farbwechsel, Regenbogen, Blinken],
            GigabyteAlt(_) => &[Aus, Statisch, Atmen, Farbwechsel, Blinken],
            SapphireV1 => &[Aus, Statisch, Regenbogen],
            SapphireV3 => &[Aus, Statisch, Farbwechsel, Regenbogen],
            AsusAlt => &[Aus, Statisch, Atmen, Farbwechsel, Blinken],
            Ene(_) => &[Aus, Statisch, Atmen, Farbwechsel, Regenbogen, Lauflicht, Blinken],
            PowercolorV1 => &[Aus, Statisch, Atmen, Welle, Farbwechsel, Regenbogen, Lauflicht, Blinken],
            PowercolorV2 => &[Aus, Statisch, Atmen, Welle, Farbwechsel, Regenbogen, Lauflicht],
            Asrock(_) => &[Aus, Statisch, Atmen, Welle, Farbwechsel, Regenbogen, Lauflicht, Funkeln, Blinken],
            Gigabyte | GigabyteNeu(..) => &[Aus, Statisch, Atmen, Farbwechsel, Regenbogen, Blinken],
        };
        liste.to_vec()
    }

    /// So lange braucht der Chip nach jedem Paket.
    fn pause(self) -> u64 {
        match self {
            PowercolorV1 => 32,
            PowercolorV2 => 50,
            Asrock(_) => 5,
            MsiNeu => 20,
            _ => 0,
        }
    }

    /// Alle Pakete für dieses Licht. `effekt` ist einer aus `effekte`.
    fn pakete(self, effekt: Effekt, l: &Licht, dimmer: f64) -> Vec<Vec<u8>> {
        let hell = l.helligkeit as f64 / 100.0 * dimmer;
        // Volle Farbe für Chips mit eigenem Helligkeitsregler, gedimmte für alle anderen
        let voll = if effekt == Aus { [0; 3] } else { [l.farbe.r, l.farbe.g, l.farbe.b] };
        let farbe = voll.map(|k| (k as f64 * hell) as u8);
        // Wert zwischen langsam und schnell
        let tempo = |langsam: f64, schnell: f64| (langsam + (schnell - langsam) * l.tempo as f64 / 100.0).round() as u8;
        let mit = |anfang: &[u8], [r, g, b]: [u8; 3]| [anfang, &[r, g, b]].concat();
        match self {
            Msi => msi(effekt, l, dimmer).into_iter().map(|p| p.to_vec()).collect(),
            SapphireV1 => {
                let modus = match effekt { Aus => 5, Regenbogen => 1, _ => 4 };
                let stufe = if effekt == Regenbogen { match hell { 0.0..0.34 => 2, 0.34..0.67 => 1, _ => 0 } } else { 0 };
                vec![vec![0x03, farbe[0]], vec![0x04, farbe[1]], vec![0x05, farbe[2]], vec![0x01, stufe], vec![0x00, modus]]
            }
            SapphireV3 => {
                let mut p = vec![vec![0x0F, 0]];
                p.extend(match effekt {
                    Regenbogen => vec![vec![0x15, tempo(10.0, 250.0)]],
                    Farbwechsel => vec![vec![0x13, tempo(30.0, 1.0)]],
                    _ => vec![vec![0x1A, farbe[0]], vec![0x1B, farbe[1]], vec![0x1C, farbe[2]]],
                });
                p.push(vec![0x10, match effekt { Aus => 7, Regenbogen => 0, Farbwechsel => 2, _ => 6 }]);
                p
            }
            AsusAlt => {
                let modus = match effekt { Atmen => 2, Blinken => 3, Farbwechsel => 4, _ => 1 };
                vec![vec![0x04, farbe[0]], vec![0x05, farbe[1]], vec![0x06, farbe[2]], vec![0x07, modus]]
            }
            Ene(leds) => {
                let modus = match effekt { Aus => 0, Atmen => 2, Blinken => 3, Farbwechsel => 4, Regenbogen => 5, Lauflicht => 9, _ => 1 };
                // Farben als Rot, Blau, Grün
                let farben = (0..leds as u16 * 3).map(|i| (0x8160 + i, [farbe[0], farbe[2], farbe[1]][i as usize % 3]));
                farben.chain([(0x8021, modus), (0x8022, tempo(4.0, 0.0)), (0x8023, 0), (0x80A0, 1), (0x8020, 0), (0x80A0, 1)])
                    .flat_map(|(reg, wert)| [mit_register(reg), vec![0x01, wert]]).collect()
            }
            PowercolorV1 => {
                let modus = match effekt { Aus => 0, Atmen => 2, Farbwechsel => 3, Blinken => 4, Regenbogen => 6, Lauflicht => 7, Welle => 8, _ => 1 };
                vec![vec![0x12, 0, 0, 0], vec![0x01, modus, (hell * 255.0) as u8, tempo(100.0, 0.0)], mit(&[0x0E], voll), mit(&[0x0F], voll)]
            }
            PowercolorV2 => {
                let modus = match effekt { Aus => 0, Atmen => 2, Farbwechsel => 6, Lauflicht => 7, Welle => 8, Regenbogen => 9, _ => 1 };
                vec![vec![0x04, 0, 0, 0], vec![0x01, modus, (hell * 255.0) as u8, tempo(255.0, 0.0)], mit(&[0x30], voll), mit(&[0x31], voll)]
            }
            Asrock(kanaele) => {
                let modus = match effekt { Aus => 0, Atmen => 2, Blinken => 3, Funkeln => 5, Welle => 7, Lauflicht => 0x0B, Farbwechsel => 0x0E, Regenbogen => 0x0F, _ => 1 };
                let daten = [&mit(&[modus], voll)[..], &[tempo(255.0, 0.0), (hell * 255.0) as u8, 0, 0x1A]].concat();
                (0..16).filter(|i| kanaele >> i & 1 == 1).map(|i| asrock(0x10, i, &daten)).collect()
            }
            Gigabyte => {
                let modus = match effekt { Atmen => 2, Farbwechsel => 3, Blinken => 4, Regenbogen => 7, _ => 1 };
                // Beim Atmen gilt nur volle Helligkeit, dort wird die Farbe gedimmt
                let (stufe, f) = if effekt == Atmen { (0x63, farbe) } else { ((hell * 99.0) as u8, voll) };
                (0..4).flat_map(|zone| {
                    let mut p = vec![vec![0x88, modus, tempo(0.0, 5.0), stufe, 0, zone + 1, 0, 0]];
                    if effekt != Farbwechsel {
                        p.push(match zone {
                            0 | 1 => [mit(&[0xB0, modus], f), f.to_vec()].concat(),
                            2 => [mit(&[0xB1, modus], f), vec![0; 3]].concat(),
                            _ => [mit(&[0x40], f), vec![zone + 1, 0, 0, 0]].concat(),
                        });
                    }
                    p
                }).collect()
            }
            GigabyteAlt(lang) => {
                let modus = match effekt { Atmen => 2, Blinken => 4, Farbwechsel => 0x11, _ => 1 };
                let mut p = gigabyte_alt(lang, &[&[0x40][..], &voll].concat().try_into().unwrap());
                p.extend(gigabyte_alt(lang, &[0x88, modus, tempo(0.0, 9.0), (hell * 99.0) as u8]));
                p
            }
            MsiNeu => {
                // Feste Farben werden gedimmt, bunte Effekte kennen nur fünf Stufen
                let f = voll.map(|k| (k as f64 * dimmer) as u8);
                let stufe = (((if effekt.bunt() { hell } else { l.helligkeit as f64 / 100.0 }) * 5.0).round() as u8).clamp(1, 5) * 20;
                let mut p = vec![vec![0x46, 0], vec![0x2E, 0], vec![0x22, 0x1C]];
                let modus = match effekt { Aus => 1, Blinken => 2, Atmen => 4, Farbwechsel => 7, Regenbogen => 8, Welle => 9, Lauflicht => 0x16, _ => 0x13 };
                match effekt {
                    Aus | Farbwechsel | Regenbogen => {}
                    Atmen => p.extend([vec![0x27, f[2], f[1], f[0]], vec![0x28, 0, 0, 0]]),
                    _ => p.extend([vec![0x30, f[0]], vec![0x31, f[1]], vec![0x32, f[2]]]),
                }
                if effekt != Aus {
                    p.push(vec![0x36, stufe]);
                }
                if effekt.animiert() {
                    p.push(vec![0x38, match l.tempo { 0..34 => 4, 34..67 => 2, _ => 1 }]);
                }
                p.push(vec![0x22, modus]);
                p
            }
            PalitV1 => vec![vec![0x03, farbe[0]], vec![0x04, farbe[1]], vec![0x05, farbe[2]], vec![0x06, 0xFF]],
            Palit => {
                let farben = |ab: u8, f: [u8; 3]| (0..3).map(move |i| vec![ab + i, f[i as usize]]);
                match effekt {
                    Aus => vec![vec![0xE0, 0], vec![0x60, 0]],
                    Atmen => {
                        let t = (0x1324 as f64 + (10.0 - 0x1324 as f64) * l.tempo as f64 / 100.0) as u16;
                        let [unten, oben] = t.to_le_bytes();
                        let mut p = vec![vec![0x62, unten], vec![0x63, oben], vec![0x64, unten], vec![0x65, oben]];
                        p.extend(farben(0x6C, farbe).chain([vec![0x6F, 100]]).chain(farben(0x70, [0; 3])));
                        p.extend([vec![0xE0, 0], vec![0x60, 0x22], vec![0xE2, 2]]);
                        p
                    }
                    Farbwechsel => vec![vec![0xE0, 1], vec![0x60, 1], vec![0xE2, tempo(100.0, 0.0)], vec![0xE1, 0]],
                    Blinken => farben(0xE4, farbe).chain([vec![0xE0, 2], vec![0x60, 1], vec![0xE2, tempo(15.0, 0.0)], vec![0xE1, 0]]).collect(),
                    _ => [vec![0xE0, 0], vec![0x60, 1]].into_iter().chain(farben(0x6C, voll)).chain([vec![0x6F, (hell * 100.0) as u8]]).collect(),
                }
            }
            EvgaV2 => {
                // Der Chip nimmt nur zwischen diesen beiden Befehlsfolgen etwas an
                let mut p = vec![vec![0x0E, 0xE5], vec![0x0E, 0xE9], vec![0x0E, 0xF5], vec![0x0E, 0xF9]];
                let stufe = (hell * 100.0) as u8;
                let farben = |ab: u8, f: [u8; 3]| (0..4).map(move |i| vec![ab + i, if i < 3 { f[i as usize] } else { stufe }]);
                p.push(vec![0x60, match effekt { Aus => 0, Atmen => 0x22, Regenbogen => 0x0F, _ => 1 }]);
                match effekt {
                    Aus => {}
                    Regenbogen => p.extend([vec![0x6F, stufe], vec![0x19, 0x11]]),
                    Atmen => {
                        p.extend(farben(0x6C, voll).chain(farben(0x70, [0; 3])));
                        let [unten, oben] = (tempo(125.0, 25.0) as u16 * 10).to_le_bytes();
                        p.extend([0x74, 0x64, 0x68, 0x62, 0x66].iter().flat_map(|r| [vec![*r, unten], vec![r + 1, oben]]));
                        p.extend([vec![0x61, 1], vec![0x6A, 0], vec![0x6B, 0]]);
                    }
                    _ => p.extend(farben(0x6C, voll)),
                }
                p.extend([vec![0x08, 1], vec![0x0E, 0xF0], vec![0x0E, 0xE0]]);
                p
            }
            EvgaV3(zonen) => {
                let modus = match effekt { Aus => 0, Atmen => 2, Farbwechsel => 3, Regenbogen => 5, Welle => 6, _ => 1u8 };
                let (langsam, schnell) = if matches!(effekt, Regenbogen | Welle) { (0x148 as f64, 10.0) } else { (20000.0, 1000.0) };
                let zeit = ((langsam + (schnell - langsam) * l.tempo as f64 / 100.0) as u16).to_le_bytes();
                let stufe = [(hell * 255.0) as u8];
                let daten = match effekt {
                    Aus => vec![],
                    Atmen => [&stufe[..], &voll, &[0; 3], &zeit].concat(),
                    Welle => [&stufe[..], &voll, &zeit].concat(),
                    Farbwechsel | Regenbogen => [&stufe[..], &zeit].concat(),
                    _ => [&stufe[..], &voll].concat(),
                };
                let auf = vec![0xB2, 4, 0xC6, 0xEB, 0xEA, 0x15];
                let mut p = vec![auf.clone()];
                if modus != 0 {
                    p.extend((0..4).filter(|z| zonen >> z & 1 == 1).map(|z| [&[0xC1 + (modus - 1) * 4 + z, daten.len() as u8][..], &daten].concat()));
                }
                p.extend([auf, vec![0xC0, 9, modus, modus, modus, modus, 0xFF, 0xFF, 0xFF, 0xFF, 1]]);
                p
            }
            Colorful => vec![colorful(&match effekt {
                Aus => vec![0xAA, 0xEF, 0x12, 3, 0],
                Atmen => {
                    let t = [[2, 3, 2, 3], [1, 2, 1, 2], [1, 1, 1, 1], [3, 2, 3, 2], [2, 1, 2, 1]][tempo(0.0, 4.0).min(4) as usize];
                    [&mit(&[0xAA, 0xEF, 0x12, 3, 2], farbe)[..], &[0, 0xFF, 0x78, 0, 0x78, 0], &t].concat()
                }
                Farbwechsel => vec![0xAA, 0xEF, 0x12, 3, 3, 0, 0, 0x68, 1, (hell * 255.0) as u8, 1, tempo(7.0, 3.0), 1],
                _ => mit(&[0xAA, 0xEF, 0x12, 3, 1, (hell * 255.0) as u8], voll),
            })],
            ColorfulNeu => vec![colorful(&[&[0xAA, 0xEF, 1, 4, 0x88, 0x26][..], &farbe.repeat(38)].concat())],
            Pny => {
                let stufe = (hell * 255.0) as u8;
                let p = |daten: [u8; 7]| [&[2][..], &daten].concat();
                match effekt {
                    Aus => vec![p([0; 7])],
                    Atmen => vec![p([2, 0xFF, tempo(25.0, 0.0), 1, farbe[0], farbe[1], farbe[2]])],
                    Farbwechsel => vec![p([3, stufe, tempo(178.0, 0.0), 0, 0xAA, 0, 0])],
                    Regenbogen => vec![p([4, stufe, tempo(191.0, 0.0), 0, 0xAA, 0, 0])],
                    Blinken => vec![p([5, stufe, tempo(77.0, 0.0), 0, voll[0], voll[1], voll[2]])],
                    _ => (0..PNY_LEDS).map(|led| p([6, 0xFF, led, 0, farbe[0], farbe[1], farbe[2]])).collect(),
                }
            }
            GigabyteNeu(ab, zonen) => {
                let modus = match effekt { Atmen => 2, Blinken => 3, Farbwechsel => 5, Regenbogen => 6, _ => 1 };
                let (stufe, f) = if effekt == Atmen { (10, farbe) } else { (((hell * 10.0).round() as u8).max(1), voll) };
                (ab..ab + zonen).map(|zone| gigabyte_neu(&[&mit(&[0x12, 1, modus, tempo(1.0, 6.0), stufe], f)[..], &[0, zone]].concat())).collect()
            }
        }
    }
}

fn mit_register(reg: u16) -> Vec<u8> {
    [&[0][..], &reg.to_be_bytes()].concat()
}

/// "gigabyte-neu@75 gigabyte@55": mögliche Chips mit ihrer Adresse.
fn varianten(text: &str) -> impl Iterator<Item = (&str, u8)> {
    text.split(' ').filter_map(|v| {
        let (name, adr) = v.split_once('@')?;
        Some((name, u8::from_str_radix(adr, 16).ok()?))
    })
}

pub fn oeffne(a: &Arc<Arbeiter>) -> Erg<Box<dyn Treiber>> {
    let alle = amd::karten().into_iter().map(|k| (k.pci.clone(), Karte::Amd(k))).chain(nvidia::karten().into_iter().map(|k| (k.pci.clone(), Karte::Nvidia(k))));
    let karte = alle.into_iter().find(|(pci, _)| Some(pci) == a.eintrag.pci.as_ref()).ok_or("Karte nicht gefunden")?.1;
    let (chip, adr) = varianten(&a.eintrag.variante).find_map(|(name, adr)| Some((erkenne(&karte, name, adr)?, adr))).ok_or("Beleuchtungschip nicht gefunden")?;
    a.melde(|i| i.kann = Kann { licht: true, im_chip: true, effekte: chip.effekte(), ..Default::default() });
    Ok(Box::new(Beleuchtung { karte, adr, chip, zuletzt: vec![] }))
}

impl Treiber for Beleuchtung {
    fn zeige(&mut self, b: &Bild) -> Erg<()> {
        let pakete = self.chip.pakete(b.licht.effekt.oder(&self.chip.effekte()), b.licht, b.dimmer);
        // Manche Chips speichern jede Änderung selbst, deshalb nichts doppelt schicken
        if pakete == self.zuletzt {
            return Ok(());
        }
        self.zuletzt.clear();
        for p in &pakete {
            self.karte.schreibe(self.adr, p)?;
            ms(self.chip.pause());
        }
        self.zuletzt = pakete;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gemeinsam::katalog;

    const LANGSAM_ROT: Licht = Licht { effekt: Statisch, farbe: rgb(200, 100, 50), helligkeit: 50, tempo: 0, ebenen: vec![] };

    #[test]
    fn pakete_wie_in_der_vorlage() {
        let p = |c: Chip, e| c.pakete(e, &LANGSAM_ROT, 1.0);
        assert_eq!(p(SapphireV3, Statisch), [vec![0x0F, 0], vec![0x1A, 100], vec![0x1B, 50], vec![0x1C, 25], vec![0x10, 6]]);
        assert_eq!(p(SapphireV3, Regenbogen), [[0x0F, 0], [0x15, 10], [0x10, 0]]);
        assert_eq!(p(AsusAlt, Aus), [[4, 0], [5, 0], [6, 0], [7, 1]]);
        assert_eq!(p(Ene(1), Statisch)[..6], [vec![0, 0x81, 0x60], vec![1, 100], vec![0, 0x81, 0x61], vec![1, 25], vec![0, 0x81, 0x62], vec![1, 50]]);
        assert_eq!(p(PowercolorV1, Atmen), [[0x12, 0, 0, 0], [1, 2, 127, 100], [0x0E, 200, 100, 50], [0x0F, 200, 100, 50]]);
        assert_eq!(p(PowercolorV2, Regenbogen)[1], [1, 9, 127, 255]);
        assert_eq!(p(Asrock(0b101), Statisch), [[0x10, 0, 0, 1, 200, 100, 50, 255, 127, 0, 0x1A, 0], [0x10, 0, 2, 1, 200, 100, 50, 255, 127, 0, 0x1A, 0]]);
        let g = p(Gigabyte, Statisch);
        assert_eq!((&g[0], &g[1], &g[7]), (&vec![0x88, 1, 0, 49, 0, 1, 0, 0], &vec![0xB0, 1, 200, 100, 50, 200, 100, 50], &vec![0x40, 200, 100, 50, 4, 0, 0, 0]));
        assert!(g.iter().all(|p| p.len() == 8) && p(Gigabyte, Farbwechsel).len() == 4);
        let n = p(GigabyteNeu(0, 6), Atmen);
        assert_eq!(p(GigabyteNeu(1, 4), Statisch).iter().map(|p| p[9]).collect::<Vec<_>>(), [1, 2, 3, 4]);
        let alt = p(GigabyteAlt(false), Statisch).concat();
        assert_eq!(alt, [0x40, 200, 100, 50, 0x88, 1, 0, 49]);
        assert!(p(GigabyteAlt(true), Aus).len() == 16 && p(GigabyteAlt(true), Aus).iter().all(|p| p.len() == 1));
        assert_eq!(p(MsiNeu, Statisch), [[0x46, 0], [0x2E, 0], [0x22, 0x1C], [0x30, 200], [0x31, 100], [0x32, 50], [0x36, 60], [0x22, 0x13]]);
        assert_eq!(p(MsiNeu, Atmen)[3..5], [[0x27, 50, 100, 200], [0x28, 0, 0, 0]]);
        assert_eq!(p(Palit, Statisch), [[0xE0, 0], [0x60, 1], [0x6C, 200], [0x6D, 100], [0x6E, 50], [0x6F, 50]]);
        assert_eq!(p(Palit, Atmen)[..4], [[0x62, 0x24], [0x63, 0x13], [0x64, 0x24], [0x65, 0x13]]);
        let e = p(EvgaV2, Statisch);
        assert_eq!((&e[4..9], &e[9]), (&[vec![0x60, 1], vec![0x6C, 200], vec![0x6D, 100], vec![0x6E, 50], vec![0x6F, 50]][..], &vec![0x08, 1]));
        let e = p(EvgaV3(0b101), Statisch);
        assert_eq!((e.len(), &e[1], &e[2]), (5, &vec![0xC1, 4, 127, 200, 100, 50], &vec![0xC3, 4, 127, 200, 100, 50]));
        assert_eq!((&p(EvgaV3(1), Atmen)[1][..2], p(EvgaV3(1), Regenbogen)[1].clone()), (&[0xC5, 9][..], vec![0xD1, 3, 127, 0x48, 1]));
        // Längen wie in OpenRGB, am Ende die Summe
        assert_eq!([Aus, Statisch, Atmen, Farbwechsel].map(|e| p(Colorful, e)[0].len()), [7, 11, 20, 15]);
        assert_eq!((p(Colorful, Aus)[0][5..].to_vec(), p(ColorfulNeu, Statisch)[0].len()), (vec![0xAE, 0x01], 122));
        assert_eq!(p(Pny, Statisch)[2], [2, 6, 0xFF, 2, 0, 100, 50, 25]);
        assert_eq!((n.len(), n[5].len(), &n[5][..11]), (6, 64, &[0x12, 1, 2, 1, 10, 100, 50, 25, 0, 5, 0][..]));
    }

    #[test]
    fn jede_karte_hat_einen_bekannten_chip() {
        let namen = ["msi", "sapphire-v1", "sapphire-v3", "asus-alt", "asus", "powercolor-v1", "powercolor-v2", "asrock", "gigabyte", "gigabyte-neu",
            "gigabyte-neu-1", "gigabyte-neu-3", "gigabyte-neu-4", "gigabyte-alt", "msi-neu", "palit-v1", "palit", "evga-v2", "evga-v3", "colorful", "colorful-neu", "pny"];
        for e in katalog::alle().iter().filter(|e| e.treiber == "karte") {
            let v: Vec<_> = varianten(&e.variante).collect();
            assert!(!v.is_empty() && v.len() == e.variante.split(' ').count() && v.iter().all(|(n, adr)| namen.contains(n) && *adr < 0x80), "{}: {}", e.id, e.variante);
            assert!(e.pci.as_ref().is_some_and(|p| ["1002:", "10de:"].contains(&&p[..5]) && *p == p.to_lowercase() && p.len() == 19), "{}", e.id);
        }
    }
}
