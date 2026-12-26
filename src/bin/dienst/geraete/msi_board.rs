//! MSI-Mainboards mit Mystic Light über USB. Nach OpenRGB. Die Effekte laufen im Chip und werden nicht dauerhaft gespeichert.
//! Es gibt vier Fassungen, erkennbar an der Länge des Berichts, den das Mainboard liefert.
use super::{Arbeiter, Treiber};
use crate::hid::Hid;
use crate::kanal::Erg;
use crate::system;
use gemeinsam::modell::{Effekt::*, *};
use gemeinsam::rechner::Bild;
use std::sync::Arc;

const EFFEKTE: [Effekt; 7] = [Aus, Statisch, Atmen, Welle, Regenbogen, Lauflicht, Blinken];
const EFFEKTE_NEU: [Effekt; 7] = [Aus, Statisch, Atmen, Welle, Farbwechsel, Regenbogen, Lauflicht];

/// Aufbau eines alten Berichts: jede Zone hat 10 Bytes. Die Anschlüsse für Corsair-Zubehör bleiben unverändert.
struct Aufbau {
    laenge: usize,
    /// Erste LED-Zone auf dem Mainboard
    haupt: usize,
    /// Anfang der übrigen LED-Zonen auf dem Mainboard
    board: &'static [usize],
    /// Anschlüsse für LED-Strips und Leuchtstreifen
    stecker: &'static [usize],
    /// Modi über dieser Nummer laufen nur gemeinsam
    einzeln_bis: u8,
}

const ALT: [Aufbau; 3] = [
    Aufbau { laenge: 185, haupt: 74, board: &[84, 94, 104, 114, 124, 134, 144, 154, 164], stecker: &[1, 11, 21, 31, 42, 174], einzeln_bis: 5 },
    Aufbau { laenge: 162, haupt: 41, board: &[51, 61, 71, 81, 91, 101, 111, 121, 131, 141], stecker: &[1, 11, 151], einzeln_bis: 4 },
    Aufbau { laenge: 112, haupt: 41, board: &[51, 61, 71, 81, 91, 101], stecker: &[1, 11], einzeln_bis: 4 },
];

/// Neue Mainboards, bei denen diese Fassung bestätigt ist: die Nummer steht im Namen, z. B. "(MS-7E51)".
const NEU: [&str; 32] = [
    "7C91", "7E20", "7E32", "7E34", "7E41", "7E47", "7E49", "7E50", "7E51", "7E53", "7E56", "7E57", "7E59", "7E61", "7E62", "7E66",
    "7E70", "7E71", "7E75", "7E76", "7E78", "7E79", "7E80", "7E81", "7E82", "7E83", "7E84", "7E85", "7E86", "7E87",
    "7E89", "7E97",
];

enum Board {
    Alt(Hid, &'static Aufbau),
    /// Zonen in diesem Bericht
    Neu(Hid, Vec<usize>),
}

fn stufe(l: &Licht) -> u8 {
    match l.tempo { 0..34 => 0, 34..67 => 1, _ => 2 }
}

/// Ändert nur die bekannten Zonen im Bericht, den das Mainboard gerade geliefert hat.
fn alt(p: &mut [u8], a: &Aufbau, effekt: Effekt, l: &Licht, dimmer: f64) {
    let modus = match effekt { Atmen => 2, Blinken => 3, Lauflicht => 7, Welle => 23, Regenbogen => 26, _ => 1 };
    let farbe = if effekt == Aus { [0; 3] } else { [l.farbe.r, l.farbe.g, l.farbe.b] };
    // Zehn Helligkeitsstufen. Feste Farben werden zusätzlich selbst gedimmt, wenn der Bildschirm aus ist
    let (hell, d) = if effekt.bunt() { (l.helligkeit as f64 * dimmer, 1.0) } else { (l.helligkeit as f64, dimmer) };
    let hell = if effekt == Aus { 0 } else { ((hell / 10.0).round() as u8).clamp(1, 10) };
    let einzeln = modus <= a.einzeln_bis;
    let zone = |p: &mut [u8], ab: usize| {
        let farbe = farbe.map(|k| (k as f64 * d) as u8);
        p[ab] = modus;
        p[ab + 1..ab + 4].copy_from_slice(&farbe);
        p[ab + 4] = hell << 2 | stufe(l);
        p[ab + 5..ab + 8].copy_from_slice(&farbe);
        // Oberstes Bit: eigene Farbe statt bunt
        p[ab + 8] = if effekt.bunt() { p[ab + 8] & 0x7F } else { p[ab + 8] | 0x80 };
        p[ab + 9] = 0;
        if a.laenge != 185 {
            // Gemeinsam mit den LEDs auf dem Mainboard
            p[ab + 4] |= if einzeln { 0 } else { 0x80 };
            p[ab + 8] = p[ab + 8] & !1 | !einzeln as u8;
        }
    };
    zone(p, a.haupt);
    a.stecker.iter().for_each(|ab| zone(p, *ab));
    if einzeln {
        a.board.iter().for_each(|ab| zone(p, *ab));
    }
    if a.laenge == 185 {
        p[a.haupt + 4] |= if einzeln { 0 } else { 0x80 };
        p[a.haupt + 8] = p[a.haupt + 8] & !0x30 | if einzeln { 0 } else { 0x30 };
    }
    // Letztes Byte: 1 hieße dauerhaft speichern
    p[a.laenge - 1] = 0;
}

/// Der Bericht der neuen Mainboards: 18 Zeilen zu 16 Bytes, eine je Zone.
fn neu(zonen: &[usize], effekt: Effekt, l: &Licht, dimmer: f64) -> [u8; 290] {
    let modus = match effekt { Aus => 0, Welle => 1, Atmen => 4, Farbwechsel | Regenbogen => 5, Lauflicht => 8, _ => 2 };
    let (hell, d) = if effekt.bunt() { (l.helligkeit as f64 * dimmer, 1.0) } else { (l.helligkeit as f64, dimmer) };
    let farbe = [l.farbe.r, l.farbe.g, l.farbe.b].map(|k| (k as f64 * d) as u8);
    let hell = ((hell / 20.0).round() as u8).clamp(1, 5);
    let mut p = [0; 290];
    p[0] = 0x50;
    for zeile in 0..18 {
        let z = &mut p[1 + zeile * 16..17 + zeile * 16];
        // Anzahl LEDs: 120 an den Anschlüssen, sonst 30
        (z[0], z[15]) = (0x09, if zeile < 4 { 0x78 } else { 0x1E });
        if zonen.contains(&zeile) {
            z[0] = modus;
            z[1..13].copy_from_slice(&[farbe; 4].concat());
            z[14] = if effekt.bunt() { 0 } else { 0x20 } | hell << 2 | stufe(l);
        }
    }
    p
}

/// Welche Zonen ein neues Mainboard hat. None: Dieses Mainboard hat noch niemand mit dieser Fassung bestätigt.
fn neue_zonen(board: &str) -> Option<Vec<usize>> {
    let nummer = board.to_uppercase().split_once("MS-")?.1.get(..4)?.to_string();
    if !NEU.contains(&nummer.as_str()) {
        return None;
    }
    // Die drei Anschlüsse für LED-Strips und der für Lüfter. Dazu bei manchen Leuchtstreifen (4, 6) oder ein 12-Volt-Anschluss (9)
    let mehr: &[usize] = match nummer.as_str() {
        "7E59" | "7E62" if board.contains("EDGE TI") => &[4],
        "7E85" => &[4, 6],
        "7E83" => &[9],
        _ => &[],
    };
    Some([&[0, 1, 2, 3], mehr].concat())
}

pub fn oeffne(a: &Arc<Arbeiter>) -> Erg<Box<dyn Treiber>> {
    let hid = Hid::aus_katalog(&a.eintrag)?;
    let frage = |daten: &[u8]| -> Erg<Option<Vec<u8>>> {
        let mut p = daten.to_vec();
        p.resize(63, 0);
        hid.schreibe(1, &[&p])?;
        hid.lies(200)
    };
    let laenge = hid.laenge_feature(0x52);
    let (board, effekte) = if let Some(aufbau) = ALT.iter().find(|a| laenge == Some(a.laenge) || laenge == Some(a.laenge + 1)) {
        // Bei diesem Mainboard ist die Beleuchtung erst ab Fassung 0.6 bekannt
        if a.eintrag.usb.as_deref() == Some("1462:7c56") && frage(&[&[0xB0][..], &[0xCC; 62]].concat())?.is_none_or(|b| b[2] < 6) {
            return Err("Die Firmware der Beleuchtung ist zu alt".into());
        }
        (Board::Alt(hid, aufbau), &EFFEKTE)
    } else {
        let name = system::mainboard();
        let zonen = neue_zonen(&name).ok_or_else(|| format!("Das Mainboard {name} ist noch nicht bekannt"))?;
        // Hauptschalter für die Beleuchtung im Chip
        if frage(&[0xBA])?.is_some_and(|b| b[1] == 0x5A && b[6] == 0) {
            frage(&[0xBB, 0, 0, 0, 0, 1])?;
        }
        // Die Anschlüsse auf das Verfahren stellen, das alle LED-Strips verstehen
        for anschluss in 0..4 {
            frage(&[0x84, 0, 0, 0, 0, anschluss])?;
        }
        (Board::Neu(hid, zonen), &EFFEKTE_NEU)
    };
    a.melde(|i| i.kann = Kann { licht: true, im_chip: true, effekte: effekte.to_vec(), ..Default::default() });
    Ok(Box::new(board))
}

impl Treiber for Board {
    fn zeige(&mut self, b: &Bild) -> Erg<()> {
        let l = b.licht;
        match self {
            Board::Alt(hid, a) => {
                let mut p = hid.hole_feature(0x52)?;
                if p.len() < a.laenge || p[0] != 0x52 {
                    return Err("Mainboard antwortet nicht".into());
                }
                p.truncate(a.laenge);
                p[a.laenge - 1] = 0;
                // MSI schickt immer erst den alten und dann den neuen Stand
                if a.laenge == 185 {
                    hid.sende_feature(&p)?;
                }
                alt(&mut p, a, l.effekt.oder(&EFFEKTE), l, b.dimmer);
                hid.sende_feature(&p)
            }
            Board::Neu(hid, zonen) => hid.sende_feature(&neu(zonen, l.effekt.oder(&EFFEKTE_NEU), l, b.dimmer)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alte_berichte_aendern_nur_bekannte_zonen() {
        let l = Licht { farbe: rgb(9, 8, 7), helligkeit: 100, tempo: 100, ..Licht::default() };
        for a in &ALT {
            // Die Zonen liegen im Bericht und überschneiden sich nicht
            let mut ab: Vec<usize> = a.stecker.iter().chain(a.board).copied().chain([a.haupt]).collect();
            ab.sort();
            assert!(ab.windows(2).all(|w| w[1] - w[0] >= 10) && ab[ab.len() - 1] + 11 == a.laenge);
            let mut p = vec![0x55; a.laenge];
            alt(&mut p, a, Statisch, &l, 1.0);
            let unveraendert = (0..a.laenge - 1).filter(|i| !ab.iter().any(|z| (*z..z + 10).contains(i)));
            assert!(unveraendert.into_iter().all(|i| p[i] == 0x55) && p[a.laenge - 1] == 0);
            assert_eq!((&p[1..9], p[10]), (&[1, 9, 8, 7, 10 << 2 | 2, 9, 8, 7][..], 0));
            assert_eq!(p[9] & 0x80, 0x80);
            alt(&mut p, a, Regenbogen, &l, 1.0);
            assert_eq!((p[a.haupt], p[a.haupt + 8] & 0x80, p[a.haupt + 4] & 0x80, p[a.board[0]]), (26, 0, 0x80, 1));
        }
    }

    #[test]
    fn neue_mainboards() {
        assert_eq!(neue_zonen("MAG X870 TOMAHAWK WIFI (MS-7E51)"), Some(vec![0, 1, 2, 3]));
        assert_eq!(neue_zonen("MPG B850 EDGE TI WIFI (MS-7E62)"), Some(vec![0, 1, 2, 3, 4]));
        assert_eq!((neue_zonen("MAG X999 (MS-7F01)"), neue_zonen("ROG STRIX Z370-E GAMING")), (None, None));
        let l = Licht { effekt: Statisch, farbe: rgb(9, 8, 7), helligkeit: 100, tempo: 0, ebenen: vec![] };
        let p = neu(&[0], Statisch, &l, 1.0);
        assert_eq!((&p[..5], &p[14..17]), (&[0x50, 2, 9, 8, 7][..], &[0, 0x20 | 5 << 2, 0x78][..]));
        // Alles andere bleibt aus, das letzte Byte hieße dauerhaft speichern
        assert!(p[17..289].chunks(16).all(|z| z[..15] == [9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]) && p[289] == 0);
    }
}
