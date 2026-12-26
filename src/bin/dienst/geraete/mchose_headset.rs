//! MCHOSE-Funk-Headsets: Akkustand und Klangmodus über den USB-Stecker. Eine steuerbare Beleuchtung haben sie nicht.
use super::{Arbeiter, Treiber};
use crate::hid::Hid;
use crate::kanal::{Erg, OHNE_ENDE};
use gemeinsam::modell::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const BERICHT: u8 = 0x55;
const AKKU: u8 = 0x65;
const KLANG: u8 = 0x11;
const KLANG_SETZEN: u8 = 0x21;

struct Headset {
    a: Arc<Arbeiter>,
    hid: Arc<Hid>,
    antwort: Arc<AtomicBool>,
}

pub fn oeffne(a: &Arc<Arbeiter>) -> Erg<Box<dyn Treiber>> {
    let hid = Arc::new(Hid::oeffne(a.eintrag.usb.as_deref().unwrap_or_default(), "&mi_00&col05")?);
    let antwort = Arc::new(AtomicBool::new(false));
    a.melde(|i| {
        (i.schlaeft, i.akku, i.klang) = (true, None, None);
        i.kann = Kann { akku: true, klang: ["Spiel 1", "Spiel 2", "Musik"].map(String::from).to_vec(), ..Default::default() };
    });
    let (h, w, b) = (hid.clone(), antwort.clone(), a.clone());
    let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || {
        while let Ok(m) = h.lies(OHNE_ENDE) {
            if let Some(m) = m {
                deute(&m, &b, &w);
            }
        }
        if !h.kanal.gestoppt() {
            b.wecke(); // abgesteckt
        }
    });
    Ok(Box::new(Headset { a: a.clone(), hid, antwort }))
}

fn deute(m: &[u8], a: &Arbeiter, antwort: &AtomicBool) {
    if m[0] != BERICHT {
        return;
    }
    match m[1] {
        KLANG if m[2] <= 2 => {
            a.melde(|i| i.klang = Some(m[2]));
            if a.info().schlaeft {
                a.wecke(); // gerade eingeschaltet: gleich den Akku abfragen
            }
        }
        AKKU => {
            // Zustand: 2 = Akkubetrieb, 0 und 3 = lädt, 4 = voll am Kabel, 0x1A = aus
            a.melde(|i| {
                i.schlaeft = m[3] == 0x1A;
                i.akku = (!i.schlaeft).then_some(if m[3] == 4 { 100 } else { m[2].min(100) });
                i.laedt = matches!(m[3], 0 | 3 | 4);
            });
            antwort.store(true, Ordering::SeqCst);
        }
        _ => {}
    }
}

impl Headset {
    fn frage_akku(&self) -> Erg<bool> {
        self.antwort.store(false, Ordering::SeqCst);
        self.hid.schreibe(BERICHT, &[&[AKKU, 1]])?;
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(25));
            if self.antwort.load(Ordering::SeqCst) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl Treiber for Headset {
    fn pause(&self) -> Duration {
        Duration::from_secs(60)
    }

    fn einstellen(&mut self, _: &Wahl, _: &Einstellungen) -> Erg<()> {
        if self.a.info().akku.is_none() { self.puls() } else { Ok(()) }
    }

    fn puls(&mut self) -> Erg<()> {
        // Ein ausgeschaltetes Headset antwortet gar nicht
        if !self.frage_akku()? && !self.frage_akku()? {
            self.a.melde(|i| (i.schlaeft, i.akku, i.laedt, i.klang) = (true, None, false, None));
        }
        let i = self.a.info();
        if !i.schlaeft && i.klang.is_none() { self.hid.schreibe(BERICHT, &[&[KLANG]]) } else { Ok(()) }
    }

    fn befehl(&mut self, b: &Befehl) -> Erg<()> {
        let Befehl::Klang(modus @ 0..=2) = b else { return Err("Unbekannter Befehl".into()) };
        self.hid.schreibe(BERICHT, &[&[KLANG_SETZEN, 1, *modus]])?;
        self.hid.schreibe(BERICHT, &[&[KLANG]]) // das Headset bestätigt den neuen Modus
    }
}

impl Drop for Headset {
    fn drop(&mut self) {
        self.hid.kanal.stopp();
    }
}
