//! MSI-Grafikkarten der RTX-30-Reihe. Befehle nach OpenRGB. Die Effekte laufen im Chip der Karte, damit Spiele nicht ruckeln.
use super::{Arbeiter, Treiber};
use crate::kanal::Erg;
use crate::nvidia::{self, Karte};
use gemeinsam::modell::*;
use gemeinsam::rechner::Bild;
use std::sync::Arc;

struct Msi(Karte);

pub fn oeffne(a: &Arc<Arbeiter>) -> Erg<Box<dyn Treiber>> {
    let karte = nvidia::karten().into_iter().find(|k| Some(&k.pci) == a.eintrag.pci.as_ref()).ok_or("Karte nicht gefunden")?;
    a.melde(|i| i.kann = Kann { licht: true, im_chip: true, ..Default::default() });
    Ok(Box::new(Msi(karte)))
}

impl Treiber for Msi {
    fn zeige(&mut self, b: &Bild) -> Erg<()> {
        msi(b.licht.effekt, b.licht, b.dimmer).into_iter().try_for_each(|p| self.0.schreibe(0x68, &p))
    }
}

/// Register und Wert, der Reihe nach. AMD-Karten von MSI haben denselben Chip.
pub fn msi(effekt: Effekt, l: &Licht, dimmer: f64) -> Vec<[u8; 2]> {
    let modus = match effekt {
        Effekt::Aus => 0x01,
        Effekt::Blinken => 0x02,
        Effekt::Atmen => 0x04,
        Effekt::Farbwechsel => 0x07,
        Effekt::Regenbogen => 0x08,
        Effekt::Statisch => 0x13,
        Effekt::Lauflicht => 0x16,
        Effekt::Funkeln => 0x1A,
        Effekt::Welle => 0x1F,
    };
    let mut p = vec![];
    if effekt != Effekt::Aus {
        // Die Karte kennt nur fünf Helligkeitsstufen. Feste Farben werden deshalb zusätzlich selbst gedimmt
        let d = if effekt.bunt() { 1.0 } else { dimmer };
        let hell = if effekt.bunt() { l.helligkeit as f64 * dimmer } else { l.helligkeit as f64 };
        p.push([0x26, 0]);
        p.extend([(0x30, l.farbe.r), (0x31, l.farbe.g), (0x32, l.farbe.b)].map(|(reg, k)| [reg, (k as f64 * d) as u8]));
        p.push([0x36, ((hell / 20.0).round() as u8).clamp(1, 5) * 20]);
        if effekt.animiert() {
            p.push([0x38, match l.tempo { 0..34 => 4, 34..67 => 2, _ => 1 }]);
        }
    }
    p.push([0x22, modus]);
    p
}
