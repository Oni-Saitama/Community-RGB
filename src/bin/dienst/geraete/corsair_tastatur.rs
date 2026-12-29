//! Corsair-Tastaturen der K65-, K68-, K70- und Strafe-Reihe mit dem älteren Protokoll. Befehle nach OpenRGB, OpenLinkHub und ckb-next.
use super::{Arbeiter, Treiber, sperre};
use crate::hid::Hid;
use crate::kanal::Erg;
use gemeinsam::katalog;
use gemeinsam::modell::*;
use gemeinsam::rechner::Bild;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Tastennummern, die es bei der jeweiligen Reihe nicht gibt, für US-Tastaturen und für europäische mit großer Enter-Taste
const LUECKEN_US: &[u8] = &[0x31, 0x3F, 0x41, 0x42, 0x51, 0x53, 0x55, 0x6F, 0x7E, 0x7F, 0x80, 0x81];
const LUECKEN_ISO: &[u8] = &[0x3F, 0x41, 0x42, 0x50, 0x53, 0x55, 0x6F, 0x78, 0x7E, 0x7F, 0x80, 0x81];
const LUECKEN_ISO_MK2: &[u8] = &[0x3F, 0x41, 0x42, 0x50, 0x53, 0x55, 0x6F, 0x78, 0x79, 0x7A, 0x7B, 0x7C, 0x7D, 0x7E, 0x7F, 0x80, 0x81];

/// So lange bekommt eine neu verbundene Tastatur nichts geschickt: Windows und Spiele fragen sie dann gerade ab, siehe `pruefe`.
const RUHE: Duration = Duration::from_secs(3);
/// Eine gesunde Tastatur antwortet in wenigen Millisekunden
const GEDULD: Duration = Duration::from_millis(250);
/// Hilft der Neustart nicht, soll die Tastatur wenigstens zum Tippen taugen
const NEUSTARTS_JE_MINUTE: usize = 6;
static NEUSTARTS: Mutex<Vec<Instant>> = Mutex::new(vec![]);

struct Tastatur {
    a: Arc<Arbeiter>,
    hid: Arc<Hid>,
    /// LED-Nummer und Lage
    tasten: Vec<(u8, f64)>,
    kanal: [Vec<u8>; 3],
    ruhe_bis: Instant,
    pruefe_ab: Instant,
    /// Das Bild in `kanal` ist noch nicht gesendet
    offen: bool,
    /// Die Tastatur nimmt schon Licht per Software an
    bereit: bool,
}

pub fn oeffne(a: &Arc<Arbeiter>) -> Erg<Box<dyn Treiber>> {
    let e = &a.eintrag;
    let hid = Hid::oeffne(e.usb.as_deref().unwrap_or_default(), "&mi_01")?;
    a.melde(|i| i.hz = 0);
    let freigabe = !e.variante.is_empty();
    let iso = lies_kennung(a, Duration::from_millis(if freigabe { 3000 } else { 300 }));
    if freigabe {
        // Diese Reihen geben im Software-Modus nur Tasten weiter, die vorher einzeln freigegeben wurden.
        // Ohne die Bauart zu kennen, blieben vielleicht Tasten tot
        let iso = iso.ok_or("Die Tastatur antwortet nicht. Bitte einmal neu einstecken")?;
        hid.schreibe(0, &[&[0x07, 0x04, 0x02]])?;
        hid.schreibe(0, &[&[0x07, 0x05, 0x02, 0x00, 0x03]])?;
        hid.schreibe(0, &[&[0x07, 0x05, 0x08, 0x00, 0x01]])?;
        let luecken = if !iso { LUECKEN_US } else if e.variante == "freigabe-mk2" { LUECKEN_ISO_MK2 } else { LUECKEN_ISO };
        for teil in freigaben(luecken).chunks(60) {
            hid.schreibe(0, &[&[0x07, 0x40, 0x1E, 0x00], teil])?;
        }
    }
    let k = katalog::tasten(e.tasten.as_deref().unwrap_or_default()).ok_or("Tastenanordnung fehlt")?;
    let leds = if e.variante == "freigabe-k95" { 168 } else { 144 };
    let tasten = k.tasten.iter().filter(|t| (t.led as usize) < leds).map(|t| (t.led, k.lage(t))).collect();
    a.melde(|i| {
        i.kann = Kann { licht: true, ebenen: true, speichern: true, hz: vec![125, 250, 500, 1000], ..Default::default() };
    });
    let jetzt = Instant::now();
    Ok(Box::new(Tastatur { a: a.clone(), hid: Arc::new(hid), tasten, kanal: std::array::from_fn(|_| vec![0; leds]), ruhe_bis: jetzt + RUHE, pruefe_ab: jetzt, offen: false, bereit: false }))
}

/// Die Tastatur antwortet darauf in Millisekunden oder, bis sie neu eingesteckt wird, gar nicht.
/// Windows wartet dann 10 Sekunden, so lange soll das Licht nicht dunkel bleiben.
/// Antwort: Hat die Tastatur die europäische Bauart mit der großen Enter-Taste?
fn lies_kennung(a: &Arc<Arbeiter>, geduld: Duration) -> Option<bool> {
    let (a, (fertig, warte)) = (a.clone(), std::sync::mpsc::channel());
    let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || {
        let kennung = Hid::oeffne(a.eintrag.usb.as_deref().unwrap_or_default(), "&mi_01").ok().and_then(|h| h.feature(&[0x0E, 0x01]));
        // Das Abtastintervall in ms steht in Byte 16 der Kennung
        if let Some(k) = kennung.filter(|k| matches!(k[17], 1 | 2 | 4 | 8)) {
            a.melde(|i| i.hz = 1000 / k[17] as u32);
        }
        // Byte 20 nennt die Geräteart (Tastatur), Byte 23 die Bauart
        let _ = fertig.send(kennung.filter(|k| k[21] == 0xC0).map(|k| k[24] == 1));
    });
    warte.recv_timeout(geduld).ok().flatten()
}

/// Je Taste ihre Nummer und "normal weitergeben", 120 Tasten in vier Paketen.
fn freigaben(luecken: &[u8]) -> Vec<u8> {
    (0..=u8::MAX).filter(|n| !luecken.contains(n)).take(120).flat_map(|n| [n, 0xC0]).collect()
}

/// Merkt sich einen Neustart, falls in der letzten Minute noch einer frei war.
fn neustart_frei(bisher: &mut Vec<Instant>, jetzt: Instant) -> bool {
    bisher.retain(|t| jetzt.duration_since(*t) < Duration::from_secs(60));
    let frei = bisher.len() < NEUSTARTS_JE_MINUTE;
    if frei {
        bisher.push(jetzt);
    }
    frei
}

impl Tastatur {
    /// Trifft ein Lichtpaket genau mit einer Abfrage eines anderen Programms zusammen, beantwortet die K70 LUX keine Abfrage mehr,
    /// bis sie neu startet. Windows wartet dann jedes Mal 5 Sekunden, Spiele starten dadurch minutenlang nicht.
    /// Verhindern lässt sich das nicht, aber Lichtpakete nimmt sie weiter an, auch den Befehl zum Neustart.
    fn pruefe(&mut self) -> Erg<()> {
        let jetzt = Instant::now();
        // Nur an geprüften Modellen ist bekannt, dass der Neustart klappt
        if !self.a.eintrag.geprueft || jetzt < self.pruefe_ab {
            return Ok(());
        }
        self.pruefe_ab = jetzt + Duration::from_millis(100);
        let (hid, (fertig, warte)) = (self.hid.clone(), std::sync::mpsc::channel());
        std::thread::Builder::new().stack_size(128 * 1024).spawn(move || fertig.send(hid.name())).map_err(|e| e.to_string())?;
        if warte.recv_timeout(GEDULD) != Err(RecvTimeoutError::Timeout) {
            return Ok(());
        }
        if !neustart_frei(&mut sperre(&NEUSTARTS), jetzt) {
            // Die hängende Abfrage braucht 5 Sekunden, vorher keine weitere stellen
            self.pruefe_ab = jetzt + Duration::from_secs(6);
            return Ok(());
        }
        self.hid.schreibe(0, &[&[0x07, 0x02, 0x01]])?; // schneller Neustart. 0xAA statt 0x01 wäre der Bootloader
        Err("Die Tastatur hat sich aufgehängt und startet neu".into())
    }

    fn sende(&mut self) -> Erg<()> {
        if !self.offen || Instant::now() < self.ruhe_bis {
            return Ok(());
        }
        if !self.bereit {
            self.hid.schreibe(0, &[&[0x07, 0x05, 0x02, 0x00, 0x03]])?; // Beleuchtung per Software, Tasten bleiben normal
            self.bereit = true;
        }
        for k in 0..3 {
            self.strom(k)?;
            self.hid.schreibe(0, &[&[0x07, 0x28, k as u8 + 1, 0x03, if k == 2 { 2 } else { 1 }]])?;
        }
        self.offen = false;
        Ok(())
    }

    fn strom(&self, k: usize) -> Erg<()> {
        for (nr, teil) in (1u8..).zip(self.kanal[k].chunks(60)) {
            self.hid.schreibe(0, &[&[0x7F, nr, teil.len() as u8, 0], teil])?;
        }
        Ok(())
    }
}

impl Treiber for Tastatur {
    fn einstellen(&mut self, w: &Wahl, _: &Einstellungen) -> Erg<()> {
        if matches!(w.hz, 125 | 250 | 500 | 1000) && self.a.neue_hz(w.hz, self.a.info().hz) {
            self.hid.schreibe(0, &[&[0x07, 0x0A, 0x00, 0x00, (1000 / w.hz) as u8]])?;
            self.a.melde(|i| i.hz = w.hz);
        }
        Ok(())
    }

    fn zeige(&mut self, b: &Bild) -> Erg<()> {
        let mitte = b.farbe(0.5, 0);
        for (kanal, wert) in self.kanal.iter_mut().zip([mitte.r, mitte.g, mitte.b]) {
            kanal.fill(wert);
        }
        for &(led, lage) in &self.tasten {
            let f = b.farbe(lage, led as u32);
            for (kanal, wert) in self.kanal.iter_mut().zip([f.r, f.g, f.b]) {
                kanal[led as usize] = wert;
            }
        }
        self.offen = true;
        self.sende()?;
        self.pruefe()
    }

    fn puls(&mut self) -> Erg<()> {
        self.sende()?;
        self.pruefe()
    }

    fn pause(&self) -> Duration {
        Duration::from_secs(1)
    }

    fn befehl(&mut self, b: &Befehl) -> Erg<()> {
        if *b != Befehl::Speichern {
            return Err("Unbekannter Befehl".into());
        }
        for k in 0..3 {
            self.strom(k)?;
            self.hid.schreibe(0, &[&[0x07, 0x14, 0x03, 0x01, 0x01, 0x01, k as u8 + 1]])?;
        }
        Ok(())
    }
}

impl Drop for Tastatur {
    fn drop(&mut self) {
        if !self.a.eintrag.variante.is_empty() {
            let _ = self.hid.schreibe(0, &[&[0x07, 0x04, 0x01]]); // zurück in den eigenen Modus, sonst fehlen Sondertasten
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn begrenzt_die_neustarts() {
        let (mut bisher, start) = (vec![], Instant::now());
        assert!((0..NEUSTARTS_JE_MINUTE).all(|_| neustart_frei(&mut bisher, start)));
        assert!(!neustart_frei(&mut bisher, start + Duration::from_secs(59)));
        assert!(neustart_frei(&mut bisher, start + Duration::from_secs(60)));
    }

    #[test]
    fn gibt_genau_120_tasten_frei() {
        for l in [LUECKEN_US, LUECKEN_ISO, LUECKEN_ISO_MK2] {
            let f = freigaben(l);
            assert_eq!((f.len(), &f[..4]), (240, &[0, 0xC0, 1, 0xC0][..]));
            assert!(f.chunks(2).all(|t| !l.contains(&t[0])));
        }
    }
}
