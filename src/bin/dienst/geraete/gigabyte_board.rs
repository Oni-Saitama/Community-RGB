//! Gigabyte-Mainboards mit RGB Fusion 2 über USB. Nach OpenRGB. Die Effekte laufen im Chip und werden nicht dauerhaft gespeichert.
use super::{Arbeiter, Treiber};
use crate::hid::Hid;
use crate::kanal::Erg;
use gemeinsam::modell::{Effekt::*, *};
use gemeinsam::rechner::Bild;
use std::sync::Arc;
use std::thread::sleep;
use std::time::Duration;

const REPORT: u8 = 0xCC;
const EFFEKTE: [Effekt; 6] = [Aus, Statisch, Atmen, Farbwechsel, Regenbogen, Blinken];

struct Board {
    hid: Hid,
    /// Zonen, die der Chip kennt. 0 heißt: Er kennt nur alle zusammen
    zonen: u8,
    /// Letztes Byte beim Übernehmen, nötig für den Chip mit elf Zonen
    mehr: u8,
}

/// Ein Effekt für eine Zone, None = alle Zonen auf einmal.
fn paket(zone: Option<u8>, alle: u32, effekt: Effekt, l: &Licht, dimmer: f64) -> [u8; 64] {
    let hell = l.helligkeit as f64 / 100.0 * dimmer;
    let langsam = (100 - l.tempo.min(100)) as u16 * 9 / 100;
    // Zeiten in Millisekunden und zwei Zusatzwerte je Effekt
    let (modus, zeiten, zusatz) = match effekt {
        Atmen => {
            let t = if langsam <= 6 { 400 + langsam * 100 } else { 1000 + (langsam - 6) * 200 };
            (2, [t, t, 200], [0, 0])
        }
        Blinken => (3, [100, 100, langsam * 200 + 700], [0, 0]),
        Farbwechsel => {
            let t = langsam * 100 + 300 + if langsam > 8 { 1300 } else { 0 };
            (4, [t, t - 200, 0], [7, 0])
        }
        Regenbogen => (6, [((langsam + 1) * (langsam + 1) + langsam + 11) * 5 / 2, 0, 0], [7, 1]),
        _ => (1, [0; 3], [0, 0]),
    };
    let mut p = [0; 64];
    let (befehl, maske) = match zone {
        None => (0x20, alle),
        Some(z @ 0..8) => (0x20 + z, 1 << z),
        Some(z) => (0x90 + z - 8, 1 << z),
    };
    p[..2].copy_from_slice(&[REPORT, befehl]);
    p[2..6].copy_from_slice(&maske.to_le_bytes());
    p[11] = modus;
    // Beim Atmen verträgt der Chip höchstens 100
    p[12] = (hell * if effekt == Atmen { 100.0 } else { 255.0 }) as u8;
    if effekt != Aus {
        p[14..17].copy_from_slice(&[l.farbe.b, l.farbe.g, l.farbe.r]);
    }
    for (i, t) in zeiten.iter().enumerate() {
        p[22 + i * 2..24 + i * 2].copy_from_slice(&t.to_le_bytes());
    }
    p[30..32].copy_from_slice(&zusatz);
    p
}

pub fn oeffne(a: &Arc<Arbeiter>) -> Erg<Box<dyn Treiber>> {
    let hid = Hid::aus_katalog(&a.eintrag)?;
    let sende = |daten: &[u8]| hid.sende_feature(&[&[REPORT][..], daten].concat());
    sende(&[0x60])?;
    let info = hid.hole_feature(REPORT)?;
    // Ohne Namen und Fassung antwortet hier etwas anderes als der Beleuchtungschip
    if info.len() < 64 || info[0] != REPORT || info[4..8] == [0; 4] || !info[12].is_ascii_graphic() {
        return Err("Beleuchtungschip nicht erkannt".into());
    }
    let (zonen, mehr) = match a.eintrag.usb.as_deref() {
        Some("0414:a100") => (0, 0),
        Some("048d:5711") => (11, 7),
        _ => (8, 0),
    };
    if info[11] & 2 != 0 {
        sende(&[0x48, 0])?; // sonst steuert Windows die Lampen
    }
    for reg in (0x20..0x28).chain(if zonen == 11 { 0x90..0x93 } else { 0..0 }) {
        sende(&[reg])?;
    }
    sende(&[0x28, 0xFF, mehr])?;
    sende(&[0x31, 0])?; // nicht im Takt der Musik
    sende(&[0x32, 0])?; // auch die LED-Strips folgen dem Effekt
    sleep(Duration::from_millis(50));
    a.melde(|i| i.kann = Kann { licht: true, im_chip: true, effekte: EFFEKTE.to_vec(), ..Default::default() });
    Ok(Box::new(Board { hid, zonen, mehr }))
}

impl Board {
    fn alle(&self) -> u32 {
        if self.mehr != 0 { 0x7FF } else { 0xFF }
    }
    fn uebernimm(&self) -> Erg<()> {
        self.hid.sende_feature(&[&[REPORT, 0x28][..], &self.alle().to_le_bytes()].concat())
    }
}

impl Treiber for Board {
    fn zeige(&mut self, b: &Bild) -> Erg<()> {
        let effekt = b.licht.effekt.oder(&EFFEKTE);
        let p = |zone, effekt| self.hid.sende_feature(&paket(zone, self.alle(), effekt, b.licht, b.dimmer));
        if self.zonen == 0 {
            p(None, effekt)?;
        } else if effekt == Regenbogen {
            // Der Regenbogen läuft über das ganze Mainboard und hängt an einer einzigen Zone
            p(None, Aus)?;
            self.uebernimm()?;
            p(Some(2), effekt)?;
        } else {
            (0..self.zonen).try_for_each(|z| p(Some(z), effekt))?;
        }
        self.uebernimm()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paket_wie_in_der_vorlage() {
        let l = Licht { farbe: rgb(1, 2, 3), helligkeit: 100, tempo: 100, ..Licht::default() };
        let p = paket(Some(9), 0x7FF, Atmen, &l, 1.0);
        assert_eq!((&p[..6], &p[11..17], &p[22..28]), (&[0xCC, 0x91, 0, 2, 0, 0][..], &[2, 100, 0, 3, 2, 1][..], &[0x90, 1, 0x90, 1, 200, 0][..]));
        let p = paket(None, 0xFF, Aus, &l, 1.0);
        assert_eq!((&p[..6], &p[11..17]), (&[0xCC, 0x20, 0xFF, 0, 0, 0][..], &[1, 255, 0, 0, 0, 0][..]));
        // Langsamster Farbwechsel und Regenbogen: 9 * 100 + 300 + 1300 und (100 + 10 + 10) * 5 / 2
        let l = Licht { tempo: 0, ..l };
        assert_eq!(paket(Some(0), 0, Farbwechsel, &l, 1.0)[22..24], 2500u16.to_le_bytes());
        assert_eq!(paket(Some(0), 0, Regenbogen, &l, 1.0)[22..24], 300u16.to_le_bytes());
    }
}
