//! Akkustand von Funk-Headsets verschiedener Hersteller. Abfragen nach HeadsetControl. Es wird nur gefragt, nie etwas verstellt.
use super::{Arbeiter, Treiber};
use crate::hid::Hid;
use crate::kanal::Erg;
use gemeinsam::modell::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Was ein Funkgerät über sich meldet.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Stand {
    Aus,
    An { prozent: u8, laedt: bool },
}

impl Stand {
    pub fn melde(self, a: &Arbeiter) {
        a.melde(|i| {
            i.kann.akku = true;
            (i.schlaeft, i.akku, i.laedt) = match self {
                Stand::Aus => (true, None, false),
                Stand::An { prozent, laedt } => (false, Some(prozent.min(100)), laedt),
            }
        });
    }
}

/// Grobe Schätzung aus der Spannung, für Geräte, die keine Prozente nennen (Kurve nach Solaar).
pub fn aus_spannung(mv: u16) -> u8 {
    const KURVE: [(u16, u8); 13] =
        [(4186, 100), (4067, 90), (3989, 80), (3922, 70), (3859, 60), (3811, 50), (3778, 40), (3751, 30), (3717, 20), (3671, 10), (3646, 5), (3579, 2), (3500, 0)];
    let Some(i) = KURVE.iter().position(|k| mv >= k.0) else { return 0 };
    if i == 0 {
        return 100;
    }
    let ((oben, viel), (unten, wenig)) = (KURVE[i - 1], KURVE[i]);
    wenig + ((mv - unten) as u32 * (viel - wenig) as u32 / (oben - unten) as u32) as u8
}

/// Schickt ein Paket (Byte 0 = Report-Nummer) und liefert die Antwort, die mit dem zweiten Wert beginnt.
type Frage<'a> = &'a mut dyn FnMut(&[u8], &[u8]) -> Erg<Option<Vec<u8>>>;

/// None: Das Gerät hat nichts Brauchbares geantwortet.
fn stand(variante: &str, frage: Frage) -> Erg<Option<Stand>> {
    let stufen = |n: u8, von: u8| (n.min(von) as u16 * 100 / von as u16) as u8;
    let an = |prozent: u8, laedt: bool| Some(Stand::An { prozent, laedt });
    /// Beendet die Abfrage, wenn keine Antwort kommt.
    macro_rules! hole {
        ($paket:expr, $anfang:expr) => {
            match frage(&$paket, &$anfang)? { Some(a) => a, None => return Ok(None) }
        };
    }
    Ok(match variante {
        "arctis1" => { let a = hole!([6, 0x12], [6]); if a[2] == 1 { Some(Stand::Aus) } else { an(a[3], false) } }
        "arctis7" => { let a = hole!([6, 0x18], [6]); an(a[2], false) }
        "arctis7-plus" => { let a = hole!([0, 0xB0], [0]); if a[2] == 1 { Some(Stand::Aus) } else { an(stufen(a[3], 4), a[4] == 1) } }
        "arctis9" => { let a = hole!([0, 0x20], [0]); if a[4] < 0x64 { Some(Stand::Aus) } else { an(stufen(a[4] - 0x64, 0x36), a[5] == 1) } }
        "arctis-pro" => {
            if hole!([0, 0x41, 0xAA], [0])[1] == 2 { Some(Stand::Aus) } else { an(stufen(hole!([0, 0x40, 0xAA], [0])[1], 4), false) }
        }
        "nova5" => { let a = hole!([0, 0xB0], [0]); if a[2] == 2 { Some(Stand::Aus) } else { an(a[4], a[5] == 1) } }
        "nova7" | "nova7-stufen" => {
            let a = hole!([0, 0xB0], [0]);
            if a[4] == 0 { Some(Stand::Aus) } else { an(if variante == "nova7" { a[3] } else { stufen(a[3], 4) }, matches!(a[4], 1 | 2)) }
        }
        "nova-pro" => { let a = hole!([6, 0xB0], [6]); if a[15] == 1 { Some(Stand::Aus) } else { an(stufen(a[6], 8), a[15] == 2) } }
        // Das oberste Bit sagt nur, ob das Mikrofon hochgeklappt ist
        "void" => { let a = hole!([0xC9, 0x64], [0x64]); match a[4] { 0 => Some(Stand::Aus), 1 | 2 => an(a[2] & 0x7F, false), 4 | 5 => an(a[2] & 0x7F, true), _ => None } }
        "cloud2" => {
            let prozent = hole!([6, 0xFF, 0xBB, 2], [6, 0xFF, 0xBB, 2])[7];
            an(prozent, hole!([6, 0xFF, 0xBB, 3], [6, 0xFF, 0xBB, 3])[4] == 1)
        }
        "cloud2-kingston" => {
            let paket = |befehl| [6, 0, 2, 0, 0x9A, 0, 0, 0x68, 0x4A, 0x8E, 0x0A, 0, 0, 0, 0xBB, befehl];
            let (akku, laden) = (hole!(paket(2), [0x0B]), hole!(paket(3), [0x0B]));
            if akku[2..4] == [0xBB, 2] && laden[2..4] == [0xBB, 3] { an(akku[7], laden[4] == 1) } else { None }
        }
        "cloud3s" => {
            let paket = |befehl| [0x0C, 2, 3, 1, 0, befehl];
            if hole!(paket(2), paket(2)[..1])[6] != 2 {
                Some(Stand::Aus)
            } else {
                let prozent = hole!(paket(6), paket(6)[..1])[6];
                an(prozent, hole!(paket(0x48), paket(0x48)[..1])[6] == 1).filter(|_| prozent <= 100)
            }
        }
        "cloud-alpha" => {
            if hole!([0x21, 0xBB, 3], [0x21])[3] == 1 { Some(Stand::Aus) } else {
                let laedt = hole!([0x21, 0xBB, 0x0C], [0x21])[3] == 1;
                an(hole!([0x21, 0xBB, 0x0B], [0x21])[3], laedt)
            }
        }
        "cloud-flight" => { let a = hole!([0x21, 0xFF, 5], [0x21]); let mv = u16::from_be_bytes([a[3], a[4]]); if mv == 0 { Some(Stand::Aus) } else { an(aus_spannung(mv), mv > 0x100B) } }
        _ => None,
    })
}

pub fn gibt_es(variante: &str) -> bool {
    let mut gefragt = false;
    let _ = stand(variante, &mut |_, _| {
        gefragt = true;
        Ok(None)
    });
    gefragt
}

/// Fragt etwa einmal in der Minute, egal wie oft es aufgerufen wird.
pub struct Akku {
    variante: String,
    wieder: Instant,
}

impl Akku {
    pub fn neu(variante: &str) -> Akku {
        Akku { variante: variante.into(), wieder: Instant::now() }
    }

    pub fn faellig(&mut self) -> bool {
        let jetzt = Instant::now();
        let ja = jetzt >= self.wieder;
        if ja {
            self.wieder = jetzt + Duration::from_secs(58);
        }
        ja
    }

    pub fn frage(&self, hid: &Hid) -> Erg<Option<Stand>> {
        stand(&self.variante, &mut |paket, anfang| {
            // Alte Meldungen, etwa vom Lautstärkerad, sind keine Antwort
            for _ in 0..32 {
                if hid.lies(1)?.is_none() {
                    break;
                }
            }
            if self.variante == "cloud2-kingston" {
                hid.wecke_mit_eingabe(6);
            }
            hid.schreibe(paket[0], &[&paket[1..]])?;
            for _ in 0..5 {
                match hid.lies(500)? {
                    Some(mut a) if a.starts_with(anfang) => {
                        a.resize(a.len().max(16), 0);
                        return Ok(Some(a));
                    }
                    Some(_) => {}
                    None => break,
                }
            }
            Ok(None)
        })
    }
}

struct Headset {
    a: Arc<Arbeiter>,
    hid: Hid,
    akku: Akku,
}

pub fn oeffne(a: &Arc<Arbeiter>) -> Erg<Box<dyn Treiber>> {
    let hid = Hid::aus_katalog(&a.eintrag)?;
    a.melde(|i| i.kann = Kann { akku: true, ..Default::default() });
    Ok(Box::new(Headset { a: a.clone(), hid, akku: Akku::neu(&a.eintrag.variante) }))
}

impl Treiber for Headset {
    fn pause(&self) -> Duration {
        Duration::from_secs(60)
    }

    fn einstellen(&mut self, _: &Wahl, _: &Einstellungen) -> Erg<()> {
        self.puls()
    }

    fn puls(&mut self) -> Erg<()> {
        if self.akku.faellig() {
            // Viele Stecker schweigen, solange das Headset aus ist
            self.akku.frage(&self.hid)?.unwrap_or(Stand::Aus).melde(&self.a);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gemeinsam::katalog;

    /// Ein Headset, das auf jede Frage der Reihe nach diese Antworten gibt.
    fn frage(variante: &str, antworten: &[&[u8]]) -> Option<Stand> {
        let mut n = 0;
        stand(variante, &mut |_, anfang| {
            let mut a = antworten.get(n).map(|a| a.to_vec()).unwrap_or_default();
            n += 1;
            a.resize(64, 0);
            Ok(a.starts_with(anfang).then_some(a))
        }).unwrap()
    }

    #[test]
    fn deutet_antworten_wie_headsetcontrol() {
        let an = |prozent, laedt| Some(Stand::An { prozent, laedt });
        assert_eq!(frage("arctis1", &[&[6, 0x12, 3, 85]]), an(85, false));
        assert_eq!(frage("arctis1", &[&[6, 0x12, 1, 85]]), Some(Stand::Aus));
        assert_eq!(frage("nova7", &[&[0, 0xB0, 0, 73, 3]]), an(73, false));
        assert_eq!(frage("nova7-stufen", &[&[0, 0xB0, 0, 3, 1]]), an(75, true));
        assert_eq!(frage("nova-pro", &[&[6, 0xB0, 0, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 8]]), an(50, false));
        assert_eq!(frage("arctis9", &[&[0, 0, 0, 0, 0x9A, 1]]), an(100, true));
        assert_eq!(frage("void", &[&[0x64, 0, 0x80 | 42, 177, 1]]), an(42, false));
        assert_eq!(frage("void", &[&[0x65, 1]]), None);
        assert_eq!(frage("cloud2", &[&[6, 0xFF, 0xBB, 2, 0, 0, 0, 60], &[6, 0xFF, 0xBB, 3, 1]]), an(60, true));
        assert_eq!(frage("cloud3s", &[&[0x0C, 2, 3, 1, 0, 2, 1]]), Some(Stand::Aus));
        assert_eq!(frage("cloud-alpha", &[&[0x21, 0xBB, 3, 2], &[0x21, 0xBB, 0x0C, 0], &[0x21, 0xBB, 0x0B, 88]]), an(88, false));
        assert_eq!([5000, 4186, 3811, 3600, 3000].map(aus_spannung), [100, 100, 50, 2, 0]);
    }

    #[test]
    fn jeder_eintrag_hat_eine_abfrage() {
        let mut n = 0;
        for e in katalog::alle().into_iter().filter(|e| e.treiber == "headset") {
            n += 1;
            assert!(gibt_es(&e.variante), "{}: Variante {} gibt es nicht", e.id, e.variante);
        }
        assert!(n > 40, "{n}");
    }
}
