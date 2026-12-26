//! ASRock-Mainboards mit Polychrome über USB. Nach OpenRGB. Die Effekte laufen im Chip und werden nicht dauerhaft gespeichert.
use super::{Arbeiter, Treiber};
use crate::hid::Hid;
use crate::kanal::Erg;
use gemeinsam::modell::{Effekt::*, *};
use gemeinsam::rechner::Bild;
use std::sync::Arc;

struct Board {
    hid: Hid,
    /// Vorhandene Zonen, und ob dort Rot vor Grün kommt
    zonen: Vec<(u8, bool)>,
}

/// Wert für "diesen Anschluss gibt es nicht"
const FEHLT: u8 = 0x1E;

fn zonen(leds: &[u8], rot_zuerst: u8, da: u8) -> Vec<(u8, bool)> {
    (0..8).filter(|z| leds[*z as usize] != FEHLT && da >> z & 1 == 1).map(|z| (z, rot_zuerst >> z & 1 == 1)).collect()
}

/// Ein Paket ohne die führende Report-Nummer.
fn paket((zone, rot_zuerst): (u8, bool), l: &Licht, dimmer: f64) -> [u8; 64] {
    let modus = match l.effekt { Aus => 0, Statisch => 1, Atmen => 2, Blinken => 3, Farbwechsel => 4, Funkeln => 5, Welle => 7, Lauflicht => 0x0B, Regenbogen => 0x0E };
    let hell = l.helligkeit as f64 / 100.0 * dimmer;
    let [r, g, b] = [l.farbe.r, l.farbe.g, l.farbe.b].map(|k| (k as f64 * hell) as u8);
    let (eins, zwei) = if rot_zuerst { (r, g) } else { (g, r) };
    let mut p = [0; 64];
    p[..9].copy_from_slice(&[0x10, 0, zone, modus, eins, zwei, b, ((100 - l.tempo.min(100)) as u16 * 255 / 100) as u8, 0xFF]);
    p
}

pub fn oeffne(a: &Arc<Arbeiter>) -> Erg<Box<dyn Treiber>> {
    let mut b = Board { hid: Hid::aus_katalog(&a.eintrag)?, zonen: vec![] };
    let (leds, rot_zuerst, da) = (b.frage(&[0x14, 0, 2])?, b.frage(&[0x14, 0, 3])?, b.frage(&[0x14, 0, 1])?);
    // Byte 0 ist die Report-Nummer, die Werte beginnen beim fünften
    if leds.len() < 13 {
        return Err("Beleuchtungschip nicht erkannt".into());
    }
    b.zonen = zonen(&leds[5..13], rot_zuerst[5], da[5]);
    if b.zonen.is_empty() {
        return Err("Das Mainboard meldet keine Anschlüsse für LEDs".into());
    }
    a.melde(|i| i.kann = Kann { licht: true, im_chip: true, ..Default::default() });
    Ok(Box::new(b))
}

impl Board {
    fn frage(&self, daten: &[u8]) -> Erg<Vec<u8>> {
        self.hid.schreibe(0, &[daten])?;
        self.hid.lies(1000)?.ok_or("Mainboard antwortet nicht".into())
    }
}

impl Treiber for Board {
    fn zeige(&mut self, b: &Bild) -> Erg<()> {
        self.zonen.iter().try_for_each(|z| self.frage(&paket(*z, b.licht, b.dimmer)).map(drop))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zonen_und_farbfolge() {
        let z = zonen(&[1, FEHLT, 80, 80, 1, 1, FEHLT, 0], 0b10000, 0b110101);
        assert_eq!(z, [(0, false), (2, false), (4, true), (5, false)]);
        let l = Licht { effekt: Atmen, farbe: rgb(100, 50, 20), helligkeit: 50, tempo: 0, ebenen: vec![] };
        assert_eq!(paket(z[0], &l, 1.0)[..9], [0x10, 0, 0, 2, 25, 50, 10, 255, 0xFF]);
        assert_eq!(paket(z[2], &Licht { tempo: 100, ..l }, 1.0)[2..8], [4, 2, 50, 25, 10, 0]);
    }
}
