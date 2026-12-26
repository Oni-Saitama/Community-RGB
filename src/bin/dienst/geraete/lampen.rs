//! Alle Geräte, die den offenen HID-Standard "LampArray" sprechen (in Windows: Dynamische Beleuchtung).
//! Sie beschreiben sich selbst, deshalb stehen sie nicht im Katalog. Aufbau nach der HID-Spezifikation und OpenRGB.
use super::{Arbeiter, Treiber};
use crate::hid::{self, Hid};
use crate::kanal::Erg;
use gemeinsam::katalog::{self, Eintrag};
use gemeinsam::modell::*;
use gemeinsam::rechner::Bild;
use std::sync::Arc;
use std::time::Duration;

const SEITE: u16 = 0x59;
/// So viele Lampen passen in einen Bericht
const JE_BERICHT: usize = 8;
const MAX_LAMPEN: u16 = 1024;

struct Lampen {
    hid: Hid,
    setzen: u8,
    steuern: u8,
    /// Lage jeder Lampe von links (0) nach rechts (1)
    lage: Vec<f64>,
    abstand: Duration,
}

/// Findet angeschlossene Geräte dieser Art. Es wird nur gelesen.
pub fn suche(pfade: &[String]) -> Vec<Eintrag> {
    let bekannt: Vec<String> = katalog::alle().iter().filter_map(|e| e.usb.as_deref().map(hid::kennung)).collect();
    let mut liste: Vec<Eintrag> = vec![];
    for pfad in pfade.iter().filter(|p| !bekannt.iter().any(|k| p.contains(k))) {
        let Some(usb) = kennung(pfad) else { continue };
        let id = format!("lampen-{}", usb.replace(':', "-"));
        if liste.iter().any(|e| e.id == id) {
            continue;
        }
        let Some(h) = Hid::mit_rechten(pfad, 0).ok().filter(|h| h.nutzung() == hid::LAMPEN) else { continue };
        let Some(b) = gruppe(&h.berichte(SEITE), 0x02).and_then(|r| h.hole_feature(r).ok()) else { continue };
        let (art, name) = (art(zahl(&b, 15, 4)), h.name());
        liste.push(Eintrag {
            id, name: if name.is_empty() { format!("Beleuchtetes Gerät {usb}") } else { name }, hersteller: "Windows-Standard".into(), art, treiber: "lampen".into(),
            usb: Some(usb), nutzung: Some(hid::LAMPEN.into()), ..Default::default()
        });
    }
    liste
}

/// "...vid_1b1c&pid_1b33..." wird zu "1b1c:1b33".
fn kennung(pfad: &str) -> Option<String> {
    let nach = |was: &str| pfad.split_once(was)?.1.get(..4);
    Some(format!("{}:{}", nach("vid_")?, nach("pid_")?))
}

fn art(kind: u32) -> Art {
    match kind {
        1 => Art::Tastatur,
        2 => Art::Maus,
        7 => Art::Mainboard,
        11 => Art::Headset,
        _ => Art::Zubehoer,
    }
}

fn gruppe(berichte: &[(u16, u8)], nutzung: u16) -> Option<u8> {
    berichte.iter().find(|b| b.0 == nutzung).map(|b| b.1)
}

/// Zahl aus einem Bericht, kleinstes Byte zuerst. Fehlende Bytes zählen als 0.
fn zahl(b: &[u8], ab: usize, n: usize) -> u32 {
    (0..n).map(|i| (b.get(ab + i).copied().unwrap_or(0) as u32) << (8 * i)).sum()
}

fn farbbericht(report: u8, ab: usize, farben: &[Rgb], letzter: bool) -> Vec<u8> {
    let mut b = vec![0; 3 + JE_BERICHT * 6];
    b[..3].copy_from_slice(&[report, farben.len() as u8, letzter as u8]);
    for (i, f) in farben.iter().enumerate() {
        b[3 + i * 2..5 + i * 2].copy_from_slice(&((ab + i) as u16).to_le_bytes());
        b[19 + i * 4..23 + i * 4].copy_from_slice(&[f.r, f.g, f.b, 255]);
    }
    b
}

pub fn oeffne(a: &Arc<Arbeiter>) -> Erg<Box<dyn Treiber>> {
    let hid = Hid::aus_katalog(&a.eintrag)?;
    let berichte = hid.berichte(SEITE);
    let r = |nutzung| gruppe(&berichte, nutzung).ok_or("Das Gerät beschreibt seine Lampen nicht vollständig");
    let (uebersicht, frage, antwort, setzen, steuern) = (r(0x02)?, r(0x20)?, r(0x22)?, r(0x50)?, r(0x70)?);
    let u = hid.hole_feature(uebersicht)?;
    let anzahl = zahl(&u, 1, 2) as u16;
    if anzahl == 0 || anzahl > MAX_LAMPEN {
        return Err(format!("Unglaubwürdige Anzahl Lampen: {anzahl}"));
    }
    let (breite, hoehe) = (zahl(&u, 3, 4) as f64, zahl(&u, 7, 4) as f64);
    hid.sende_feature(&[frage, 0, 0])?;
    // Das Gerät zählt nach jeder Antwort selbst zur nächsten Lampe weiter
    let lage = (0..anzahl).map(|_| {
        let l = hid.hole_feature(antwort)?;
        Ok(((zahl(&l, 3, 4) as f64 + zahl(&l, 7, 4) as f64 * 0.4) / (breite + hoehe * 0.4).max(1.0)).clamp(0.0, 1.0))
    }).collect::<Erg<Vec<f64>>>()?;
    hid.sende_feature(&[steuern, 0])?; // Das Gerät hört auf uns statt auf sein eigenes Programm
    a.melde(|i| i.kann = Kann { licht: true, ebenen: true, ..Default::default() });
    // Angabe in Mikrosekunden
    let abstand = Duration::from_micros(zahl(&u, 19, 4) as u64).clamp(Duration::from_millis(33), Duration::from_secs(1));
    Ok(Box::new(Lampen { hid, setzen, steuern, lage, abstand }))
}

impl Treiber for Lampen {
    fn bildabstand(&self) -> Duration {
        self.abstand
    }

    fn zeige(&mut self, b: &Bild) -> Erg<()> {
        let farben: Vec<Rgb> = self.lage.iter().enumerate().map(|(i, l)| b.farbe(*l, i as u32)).collect();
        let teile = farben.len().div_ceil(JE_BERICHT);
        farben.chunks(JE_BERICHT).enumerate().try_for_each(|(i, t)| self.hid.sende_feature(&farbbericht(self.setzen, i * JE_BERICHT, t, i + 1 == teile)))
    }
}

impl Drop for Lampen {
    fn drop(&mut self) {
        let _ = self.hid.sende_feature(&[self.steuern, 1]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn berichte_nach_standard() {
        let b = farbbericht(5, 256, &[rgb(1, 2, 3), rgb(4, 5, 6)], true);
        assert_eq!((b.len(), &b[..7], &b[19..27]), (51, &[5, 2, 1, 0, 1, 1, 1][..], &[1, 2, 3, 255, 4, 5, 6, 255][..]));
        assert_eq!(kennung(r"\\?\hid#vid_1b1c&pid_1b33&mi_01#8"), Some("1b1c:1b33".into()));
        assert_eq!(kennung(r"\\?\hid#vid_1b"), None);
        assert_eq!((zahl(&[0, 0x34, 0x12], 1, 2), zahl(&[1], 0, 4)), (0x1234, 1));
    }
}
