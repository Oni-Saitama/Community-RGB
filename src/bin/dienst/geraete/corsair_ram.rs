//! Corsair Vengeance RGB der ersten Generation (DDR4, eine Farbe je Riegel). Befehle nach OpenRGB.
use super::ram_schutz::{self, Schutz};
use super::{Arbeiter, Treiber};
use crate::kanal::Erg;
use crate::smbus::{Leitung, Smbus};
use gemeinsam::modell::*;
use gemeinsam::rechner::Bild;
use std::sync::Arc;
use std::time::Duration;

struct Ram {
    bus: Smbus,
    riegel: Vec<(u8, Option<Rgb>)>,
    schutz: Schutz,
}

pub fn oeffne(a: &Arc<Arbeiter>) -> Erg<Box<dyn Treiber>> {
    let (bus, schutz) = ram_schutz::oeffne()?;
    // Der Beleuchtungschip sitzt 8 Adressen über dem Speicher des Riegels. Nur lesen, bis er eindeutig erkannt ist
    let riegel: Vec<_> = (0x58..=0x5F).filter(|&adr| (0xA0..0xB0).all(|reg| bus.lies(adr, reg) == Some(0xBA))).map(|adr| (adr, None)).collect();
    if riegel.is_empty() {
        return Err("RAM-Beleuchtung nicht gefunden".into());
    }
    a.melde(|i| i.kann = Kann { licht: true, ..Default::default() });
    Ok(Box::new(Ram { bus, riegel, schutz }))
}

impl Treiber for Ram {
    fn bildabstand(&self) -> Duration {
        Duration::from_millis(125)
    }

    fn zeige(&mut self, b: &Bild) -> Erg<()> {
        self.schutz.vor_bild()?;
        let n = self.riegel.len() as f64;
        for (i, (adr, zuletzt)) in self.riegel.iter_mut().enumerate() {
            let f = b.farbe(i as f64 / n, i as u32);
            if *zuletzt == Some(f) {
                continue;
            }
            *zuletzt = None;
            for (reg, wert) in [(0xA4, 0), (0xB0, f.r), (0xB1, f.g), (0xB2, f.b), (0xA6, 0)] {
                self.bus.schreibe(*adr, reg, wert)?;
            }
            *zuletzt = Some(f);
        }
        self.schutz.nach_bild(&self.bus)
    }
}
