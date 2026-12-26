//! Geräte mit einem einfachen Protokoll: ein paar feste Pakete zum Start, dann je Bild die Farben.
//! Mit der Variante "frei" stehen die Pakete in der Gerätedatei, so lassen sich neue Geräte ohne Programmieren hinzufügen.
//! SteelSeries, HyperX, Corsair Void und Intel Arc. Befehle nach OpenRGB.
use super::headset::Akku;
use super::{Arbeiter, Treiber, tastenlagen};
use crate::hid::Hid;
use crate::kanal::Erg;
use gemeinsam::katalog::Eintrag;
use gemeinsam::modell::*;
use gemeinsam::rechner::Bild;
use std::sync::Arc;
use std::time::Duration;

/// Ein Bericht, Byte 0 ist die Report-Nummer. Der Rest wird beim Senden mit Nullen aufgefüllt.
#[derive(Debug, PartialEq)]
enum P {
    Aus(Vec<u8>),
    Feature(Vec<u8>),
}
use P::*;

/// Welche Tasten die SteelSeries-Apex-Reihe kennt (HID-Nummern)
const APEX: &[(u8, u8)] = &[(0x04, 0x64), (0x87, 0x8B), (0xE0, 0xE7), (0xF0, 0xF0), (0xFB, 0xFB)];
const RIVAL650: [u8; 8] = [0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17];

/// Plätze der Tasten in den drei Farblisten von Alloy FPS und Alloy Elite
fn alloy_plaetze() -> impl Iterator<Item = usize> {
    (8..0x96).filter(|i| ![0x1F, 0x25, 0x35, 0x36, 0x3D, 0x40, 0x42, 0x43, 0x46, 0x47, 0x50, 0x52, 0x53, 0x56, 0x57, 0x5D, 0x60, 0x62, 0x63, 0x66, 0x67, 0x6D, 0x70, 0x71, 0x72, 0x73, 0x76, 0x77, 0x80, 0x82, 0x83, 0x86, 0x87, 0x90, 0x92, 0x93].contains(i))
}

/// LED-Nummern der Intel Arc A770 und A750 von Intel: zwei Lüfter, Rückseite, Ring, Schriftzug
fn arc_leds() -> Vec<u8> {
    let schritt = |von: u8, n: u8| (0..n).map(move |i| von + i * 3);
    schritt(1, 16).chain(schritt(0x31, 16)).chain(schritt(2, 8)).chain(schritt(0, 50)).chain([0x96]).collect()
}

/// Übersetzt "out 00 08 01 R1 G1 B1" in ein Paket. R1 ist der Rotwert der ersten LED, für Einstellungen steht "feature" am Anfang.
fn paket(text: &str, f: &[Rgb]) -> Erg<P> {
    let falsch = |t: &str| format!("Fehler im Paket \"{text}\" bei \"{t}\"");
    let mut teile = text.split_whitespace();
    let art = teile.next().unwrap_or_default();
    let bytes = teile.map(|t| match (t.as_bytes(), led_nummer(t)) {
        (_, Some(n)) => f.get(n).map(|c| match t.as_bytes()[0] { b'R' => c.r, b'G' => c.g, _ => c.b }).ok_or_else(|| falsch(t)),
        ([a, b], _) if a.is_ascii_hexdigit() && b.is_ascii_hexdigit() => u8::from_str_radix(t, 16).map_err(|_| falsch(t)),
        _ => Err(falsch(t)),
    }).collect::<Erg<Vec<u8>>>()?;
    match art {
        _ if bytes.is_empty() || bytes.len() > 1100 => Err(falsch(art)),
        "out" => Ok(Aus(bytes)),
        "feature" => Ok(Feature(bytes)),
        _ => Err(falsch(art)),
    }
}

/// "G12" meint die LED mit dem Index 11.
fn led_nummer(t: &str) -> Option<usize> {
    let zahl = t.strip_prefix(['R', 'G', 'B'])?;
    // "B1" allein wäre auch eine Hex-Zahl. In Gerätedateien stehen Hex-Zahlen deshalb klein
    zahl.parse::<usize>().ok().filter(|n| (1..=256).contains(n)).map(|n| n - 1)
}

fn freie_leds(e: &Eintrag) -> usize {
    e.bild.iter().flat_map(|p| p.split_whitespace()).filter_map(led_nummer).max().map_or(0, |n| n + 1)
}

/// Für selbst dazugelegte Geräte: Gibt es die Variante, und sind alle Pakete lesbar?
pub fn pruefe(e: &Eintrag) -> Erg<()> {
    let farben = vec![Rgb::default(); freie_leds(e)];
    if lagen(e).is_empty() || e.variante == "hyperx-block" && e.nummer > 16 {
        return Err("Die Angaben in der Gerätedatei passen nicht zum Treiber".into());
    }
    if e.start.len() > 64 || e.bild.len() > 64 || e.ende.len() > 64 {
        return Err("Die Gerätedatei hat zu viele Pakete".into());
    }
    e.bild.iter().try_for_each(|p| paket(p, &farben).map(drop))?;
    e.start.iter().chain(&e.ende).try_for_each(|p| paket(p, &[]).map(drop))
}

/// Lage aller LEDs von links (0) nach rechts (1), in der Reihenfolge, die `bild` erwartet.
fn lagen(e: &Eintrag) -> Vec<f64> {
    let reihe = |n: usize| (0..n).map(|i| (i as f64 + 0.5) / n as f64).collect::<Vec<_>>();
    match e.variante.as_str() {
        "frei" => reihe(freie_leds(e)),
        "arc" => reihe(arc_leds().len()),
        "apex-m" => (0..154).map(|i| ((i % 22) as f64 + 0.5) / 22.0).collect(),
        v if v.starts_with("apex") && !v.starts_with("apex-") => {
            let t = tastenlagen(e);
            apex_tasten().map(|n| t.iter().find(|t| t.0 == n).map_or(0.5, |t| t.1)).collect()
        }
        "apex-8" | "rival650" => reihe(8),
        "apex-10" | "rival5" => reihe(10),
        "apex-alt" => reihe(5),
        "rival3" => reihe(4),
        "aerox3" | "aerox3-kabel" | "aerox3-funk" | "aerox5" => reihe(3),
        "rival100" | "rival3-kabellos" | "siberia" | "hyperx-einfach" | "hyperx-pro" => reihe(1),
        "rival300" | "rival700" | "sensei" | "qck" | "hyperx-dart" | "hyperx-raid" | "arctis5" | "void" => reihe(2),
        "hyperx-surge" => reihe(33),
        "hyperx-alloy" => reihe(alloy_plaetze().count()),
        "hyperx-core" => reihe(94),
        "hyperx-origins2" => reihe(80),
        "hyperx-eve" => reihe(10),
        "hyperx-block" => reihe(e.nummer as usize * 16),
        _ => vec![],
    }
}

fn apex_tasten() -> impl Iterator<Item = u8> {
    APEX.iter().flat_map(|(von, bis)| *von..=*bis)
}

fn start(e: &Eintrag) -> Vec<P> {
    match e.variante.as_str() {
        "frei" => e.start.iter().filter_map(|p| paket(p, &[]).ok()).collect(),
        "arc" => vec![Aus(vec![0, 0x41, 0x03]), Aus(vec![0, 0x51, 0x28])],
        "rival100" => vec![Aus(vec![0, 0x07, 0, 1])],
        "rival300" => vec![Aus(vec![0, 0x07, 1, 1]), Aus(vec![0, 0x07, 2, 1])],
        "rival3" => vec![Aus(vec![0, 0x06, 0, 4])],
        "rival5" => vec![Feature(vec![0, 0x23, 0x64])],
        "aerox3" | "aerox5" => vec![Feature(vec![0, 0x2D]), Aus(vec![0, 0x23, 100])],
        "aerox3-kabel" => vec![Feature(vec![0, 0x2D]), Aus(vec![0, 0x23, 10])],
        "aerox3-funk" => vec![Feature(vec![0, 0x2D]), Aus(vec![0, 0x63, 10])],
        "rival3-kabellos" => vec![Feature(vec![0, 0x2D]), Aus(vec![0, 0x23, 10])],
        "apex-8" => vec![Aus(vec![0, 0x23, 0x10])],
        "apex3" | "apex3-funk" => vec![Feature(vec![0, 0x4B])],
        "apex-m" => vec![Feature(vec![0, 0, 0, 0, 1, 0, 0x85]), Feature(vec![0, 0, 0, 0, 3, 1, 0, 0xFF]), Feature(vec![0, 0, 0, 0, 1, 0, 0x85, 0xFF])],
        "hyperx-core" => vec![Aus(vec![0, 0xA7, 0, 0, 1, 0xFF])],
        _ => vec![],
    }
}

/// Gibt dem Gerät sein eigenes Licht zurück.
fn ende(e: &Eintrag) -> Vec<P> {
    match e.variante.as_str() {
        "frei" => e.ende.iter().filter_map(|p| paket(p, &[]).ok()).collect(),
        "apex1" | "apex2" => vec![Aus(vec![0, 0x3B])],
        "apex3" | "apex3-funk" => vec![Aus(vec![0, 0x41])],
        "void" => vec![Aus(vec![0xC8, 0])],
        _ => vec![],
    }
}

fn bild(e: &Eintrag, f: &[Rgb]) -> Vec<P> {
    let rgb = |c: &Rgb| [c.r, c.g, c.b];
    let alle = || f.iter().flat_map(rgb);
    let mit = |kopf: &[u8], c: &Rgb, ende: &[u8]| Aus([kopf, &rgb(c), ende].concat());
    // Für Pakete, bei denen nur wenige Stellen belegt sind
    let stellen = |n: usize, w: &[(usize, u8)]| {
        let mut b = vec![0; n];
        w.iter().for_each(|(i, x)| b[*i] = *x);
        b
    };
    let nr = || (0u8..).zip(f);
    match e.variante.as_str() {
        "frei" => e.bild.iter().filter_map(|p| paket(p, f).ok()).collect(),
        "arc" => arc_leds().iter().zip(f).collect::<Vec<_>>().chunks(15).map(|teil| {
            // Der Schriftzug kann nur eine Farbe, seine Helligkeit steht im roten Wert
            let led = teil.iter().flat_map(|(n, c)| if **n == 0x96 { [**n, c.r.max(c.g).max(c.b), 0, 0] } else { [**n, c.r, c.g, c.b] });
            Aus([0, 0xC0, 1, teil.len() as u8, 0].into_iter().chain(led).collect())
        }).collect(),
        "rival100" => vec![mit(&[0, 0x05, 0], &f[0], &[])],
        "rival300" => nr().map(|(i, c)| mit(&[0, 0x08, i + 1], c, &[])).collect(),
        "rival650" => RIVAL650.iter().zip(f).flat_map(|(zone, c)| {
            let [r, g, b] = rgb(c);
            [
                Aus(stellen(61, &[(1, 3), (5, 0x30), (7, 0x10), (8, 0x27), (0x17, 1), (0x1F, 4), (0x20, r), (0x21, g), (0x22, b), (0x23, 0xFF), (0x28, 0xFF), (0x2A, 0x54), (0x2D, 0xFF), (0x2E, 0x54), (0x2F, r), (0x30, g), (0x31, b), (0x32, 0x56)])),
                Aus(vec![0, 0x03, 0, 0x30, 0, 0x2C]),
                Aus(vec![0, 0x05, 0, *zone, 0xFF, 0, 0, 0, 0, 0x5C]),
                Aus(vec![0, 0x1C, 0, 0x55, 0, 0x46]),
            ]
        }).collect(),
        "rival700" => nr().map(|(i, c)| Feature(stellen(14, &[(1, 5), (3, i), (4, c.r), (5, c.g), (6, c.b), (12, i), (13, 1)]))).collect(),
        "rival3" => nr().map(|(i, c)| mit(&[0, 0x05, 0, i + 1], c, &[100])).collect(),
        "rival3-kabellos" => vec![mit(&[0, 0x13, 1], &f[0], &[])],
        "rival5" => vec![Feature([0, 0x21, 0xFF, 0x03].into_iter().chain(alle()).collect())],
        "sensei" => nr().map(|(i, c)| Aus(stellen(35, &[(1, 0x5B), (3, i), (0x14, 1), (0x1C, 1), (0x1D, c.r), (0x1E, c.g), (0x1F, c.b), (0x20, c.r), (0x21, c.g), (0x22, c.b)]))).collect(),
        "aerox3" | "aerox5" => nr().map(|(i, c)| {
            let ab = 3 + i as usize * 3;
            Aus(stellen(12, &[(1, 0x21), (2, 1 << i), (ab, c.r), (ab + 1, c.g), (ab + 2, c.b)]))
        }).collect(),
        "aerox3-kabel" => nr().map(|(i, c)| mit(&[0, 0x21, 1, i], c, &[])).collect(),
        "aerox3-funk" => nr().map(|(i, c)| mit(&[0, 0x61, 1, i], c, &[])).collect(),
        "qck" => {
            let (a, b) = (f[0], f[1]);
            vec![
                Feature(stellen(29, &[(1, 0x0E), (3, 2), (5, a.r), (6, a.g), (7, a.b), (8, 0xFF), (9, 0x32), (0x0A, 0xC8), (0x0E, 1), (0x11, b.r), (0x12, b.g), (0x13, b.b), (0x14, 0xFF), (0x15, 0x32), (0x16, 0xC8), (0x19, 1), (0x1A, 1), (0x1C, 1)])),
                Aus(vec![0, 0x0D]),
            ]
        }
        "apex-8" => vec![Aus([0, 0x21, 0xFF].into_iter().chain(alle()).collect())],
        "apex-10" => vec![Aus(vec![0, 0x0A, 0, 0x64]), Aus([0, 0x0B, 0].into_iter().chain(alle()).collect())],
        "apex-alt" => vec![Aus([0, 0x07, 0].into_iter().chain(f.iter().flat_map(|c| [c.r, c.g, c.b, 8])).collect())],
        "apex-m" => vec![Feature([0, 0, 0, 1, 0x8E, 1, 3, 6, 0x16].into_iter().chain(alle()).collect())],
        "apex1" | "apex2" | "apex3" | "apex3-funk" => {
            let befehl = match e.variante.as_str() {
                "apex1" => 0x3A,
                "apex3-funk" => 0x61,
                _ => 0x40,
            };
            let kopf = [0, befehl, f.len() as u8];
            vec![Feature(kopf.into_iter().chain(apex_tasten().zip(f).flat_map(|(n, c)| [n, c.r, c.g, c.b])).collect())]
        }
        "hyperx-einfach" => vec![Feature(vec![0, 0x04, 0xF2, 0, 0, 0, 0, 0, 2]), Feature(vec![0, 0x81, f[0].r, f[0].g, f[0].b, 0, 0, 0, 2])],
        "hyperx-pro" => vec![Feature(vec![7, 0x0A, f[0].r, f[0].g, f[0].b, 0, 0, 0, 0xA0])],
        "hyperx-raid" => vec![Feature([7, 0x0A].into_iter().chain(alle()).chain([0xA0]).collect())],
        "hyperx-dart" => [0x10, 0].iter().zip(f).map(|(led, c)| Aus([&[0, 0xD2, *led, 0, 8][..], &rgb(c), &rgb(c), &[0x64, 0]].concat())).collect(),
        "hyperx-surge" => {
            let mut b = stellen(0x6F, &[(0, 7), (1, 0x14), (3, 0xA0), (0x6C, f[32].r), (0x6D, f[32].g), (0x6E, f[32].b)]);
            for (i, c) in f[..32].iter().enumerate() {
                (b[8 + i], b[0x28 + i], b[0x48 + i]) = (c.r, c.g, c.b);
            }
            vec![Feature(b)]
        }
        // Ein Startpaket, dann Blöcke zu 16 Farben
        "hyperx-block" => std::iter::once(Feature(vec![0, 0x04, 0xF2, 0, 0, 0, 0, 0, 0, e.led]))
            .chain(f.chunks(16).map(|t| Feature(std::iter::once(0).chain(t.iter().flat_map(|c| [0x81, c.r, c.g, c.b])).collect()))).collect(),
        "hyperx-alloy" => (1..=3).map(|kanal: u8| {
            let mut b = stellen(0x96, &[(0, 7), (1, 0x16), (2, kanal), (3, 0xA0)]);
            for (platz, c) in alloy_plaetze().zip(f) {
                b[platz] = rgb(c)[kanal as usize - 1];
            }
            Feature(b)
        }).collect(),
        "hyperx-core" => {
            let mut b = [0u8; 380];
            for (i, c) in f.iter().enumerate() {
                let ab = i / 12 * 48 + (i / 6 & 1) * 8 + i % 6;
                (b[ab], b[ab + 16], b[ab + 32]) = (c.g, c.r, c.b);
            }
            (0u8..).zip(b.chunks(60)).map(|(i, t)| Aus([&[0, 0xA2, i, 0, t.len() as u8], t].concat())).collect()
        }
        "hyperx-origins2" | "hyperx-eve" => std::iter::once(Aus(vec![0x44, 1, 4]))
            .chain((0u8..).zip(f.chunks(20)).map(|(i, t)| Aus([0x44, 2, i, 0].into_iter().chain(t.iter().flat_map(rgb)).collect()))).collect(),
        "siberia" => vec![
            Aus(vec![1, 0, 0x95, 2, 0x80, 0xBF]),
            Aus(vec![1, 0, 0x80, 2, 0x52, 0x20]),
            mit(&[1, 0, 0x83, 3], &f[0], &[]),
            Aus(vec![1, 0, 0x93, 2, 3, 0x80]),
        ],
        "arctis5" => nr().flat_map(|(zone, c)| [
            Aus(vec![6, 0x81, 0x43, 1, 0x22]),
            Aus(vec![6, 0x81, 0x43, 1, 0x23]),
            mit(&[6, 0x8A, 0x42, 0, 0x20, 0x41, 0], c, &[0xFF, 0x32, 0xC8, 0xC8]),
            Aus(vec![6, 0x8A, 0x42, 0, 0x20, 0x41, 8, zone, 1]),
            Aus(vec![6, 0x8A, 0x42, 0, 0x20, 0x60, zone]),
            Aus(vec![6, 0x8A, 0x42, 0, 0x20, 0x05]),
        ]).collect(),
        "void" => vec![
            Aus(vec![0xC8, 1]),
            Aus(vec![0xCB, 6, 0x1C, f[0].r, 0x16, f[0].g, 0x17, f[0].b, 0x1D, f[1].r, 0x18, f[1].g, 0x19, f[1].b]),
        ],
        _ => vec![],
    }
}

struct Einfach {
    a: Arc<Arbeiter>,
    /// Nur bei den Corsair-Headsets; die mit Kabel antworten nicht
    akku: Option<Akku>,
    hid: Hid,
    e: Eintrag,
    lagen: Vec<f64>,
    zuletzt: Vec<P>,
    antwortet: bool,
}

pub fn oeffne(a: &Arc<Arbeiter>) -> Erg<Box<dyn Treiber>> {
    let mut e = a.eintrag.clone();
    let hid = Hid::aus_katalog(&e)?;
    if let Some(v) = e.variante.strip_suffix("-fw") {
        // Ab Firmware 1.19.7 sprechen auch die älteren Apex-Tastaturen das neue Protokoll
        let neu = hid.schreibe(0, &[&[0x90]]).and_then(|_| hid.lies(100)).ok().flatten().is_some_and(|b| firmware(&b) >= [1, 19, 7]);
        e.variante = if neu { "apex3".into() } else { v.into() };
    }
    let antwortet = matches!(e.variante.as_str(), "arc" | "aerox3-funk");
    let akku = (e.variante == "void").then(|| Akku::neu("void"));
    let g = Einfach { a: a.clone(), akku, hid, lagen: lagen(&e), e, zuletzt: vec![], antwortet };
    g.sende(&start(&g.e))?;
    a.melde(|i| i.kann = Kann { licht: true, ebenen: true, ..Default::default() });
    Ok(Box::new(g))
}

/// Die Antwort enthält die Version als Text, etwa "1.19.7".
fn firmware(antwort: &[u8]) -> [u32; 3] {
    let text: String = antwort.iter().skip(1).filter(|c| c.is_ascii_digit() || **c == b'.').map(|c| *c as char).collect();
    let mut t = text.split('.').map(|t| t.parse().unwrap_or(0));
    std::array::from_fn(|_| t.next().unwrap_or(0))
}

impl Einfach {
    fn frage_akku(&mut self) -> Erg<()> {
        if let Some(k) = &mut self.akku
            && k.faellig()
            && let Some(s) = k.frage(&self.hid)?
        {
            s.melde(&self.a);
        }
        Ok(())
    }

    fn sende(&self, pakete: &[P]) -> Erg<()> {
        for p in pakete {
            match p {
                Aus(b) => self.hid.schreibe(b[0], &[&b[1..]])?,
                Feature(b) => self.hid.sende_feature(b)?,
            }
            if self.antwortet {
                self.hid.lies(50)?;
            } else if pakete.len() > 1 {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        Ok(())
    }
}

impl Treiber for Einfach {
    /// Je mehr Pakete ein Bild braucht, desto seltener: Die Leitung zum Gerät soll nie volllaufen.
    fn bildabstand(&self) -> Duration {
        Duration::from_millis(50.max(self.zuletzt.len() as u64 * 8))
    }

    /// HyperX und Void zeigen nach ein bis fünf Sekunden ohne Daten wieder ihr eigenes Licht.
    fn pause(&self) -> Duration {
        Duration::from_secs(if self.e.variante.starts_with("hyperx") || self.e.variante == "void" { 1 } else { 10 })
    }

    fn zeige(&mut self, b: &Bild) -> Erg<()> {
        let farben: Vec<Rgb> = (0..).zip(&self.lagen).map(|(i, l)| b.farbe(*l, i)).collect();
        self.zuletzt = bild(&self.e, &farben);
        self.frage_akku()?;
        self.sende(&self.zuletzt)
    }

    fn puls(&mut self) -> Erg<()> {
        self.frage_akku()?;
        self.sende(&self.zuletzt)
    }
}

impl Drop for Einfach {
    fn drop(&mut self) {
        let _ = self.sende(&ende(&self.e));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gemeinsam::katalog;

    fn e(variante: &str) -> Eintrag {
        Eintrag { variante: variante.into(), nummer: 2, led: 2, tasten: Some("standard-voll-de".into()), ..Default::default() }
    }

    #[test]
    fn jedes_geraet_hat_farben_und_passende_pakete() {
        let mut n = 0;
        for g in katalog::alle().into_iter().filter(|g| g.treiber == "einfach") {
            n += 1;
            let varianten = [g.variante.strip_suffix("-fw").unwrap_or(&g.variante).to_string(), if g.variante.ends_with("-fw") { "apex3".into() } else { g.variante.replace("-fw", "") }];
            for v in varianten {
                let g = Eintrag { variante: v, ..g.clone() };
                let l = lagen(&g);
                assert!(!l.is_empty(), "{}", g.id);
                let p = bild(&g, &vec![rgb(1, 2, 3); l.len()]);
                assert!(!p.is_empty(), "{}", g.id);
                let _ = (start(&g), ende(&g));
                for p in p {
                    let (Aus(b) | Feature(b)) = p;
                    let max = match g.variante.as_str() { v if v.starts_with("apex") => 643, "hyperx-surge" | "hyperx-alloy" => 264, _ => 65 };
                    assert!(b.len() <= max, "{}: {}", g.id, b.len());
                }
            }
        }
        assert!(n > 90, "{n}");
    }

    #[test]
    fn pakete_wie_in_openrgb() {
        let f = [rgb(1, 2, 3), rgb(4, 5, 6)];
        assert_eq!(bild(&e("rival300"), &f)[1], Aus(vec![0, 8, 2, 4, 5, 6]));
        assert_eq!(bild(&e("aerox3"), &f)[1], Aus(vec![0, 0x21, 2, 0, 0, 0, 4, 5, 6, 0, 0, 0]));
        assert_eq!(bild(&e("aerox3-funk"), &f)[1], Aus(vec![0, 0x61, 1, 1, 4, 5, 6]));
        assert_eq!(bild(&e("hyperx-raid"), &f), [Feature(vec![7, 10, 1, 2, 3, 4, 5, 6, 0xA0])]);
        assert_eq!(bild(&e("void"), &f)[1], Aus(vec![0xCB, 6, 0x1C, 1, 0x16, 2, 0x17, 3, 0x1D, 4, 0x18, 5, 0x19, 6]));
        let Feature(b) = &bild(&e("hyperx-block"), &[rgb(7, 8, 9); 32])[2] else { panic!() };
        assert_eq!((&b[..5], b.len()), (&[0, 0x81, 7, 8, 9][..], 65));
        let Feature(b) = &bild(&e("apex1"), &[rgb(7, 8, 9); 112])[0] else { panic!() };
        assert_eq!(&b[..11], [0, 0x3A, 112, 4, 7, 8, 9, 5, 7, 8, 9]);
        assert_eq!((lagen(&e("apex1")).len(), alloy_plaetze().count()), (112, 106));
        // Der Schriftzug der Arc steht im letzten Paket allein mit seiner Helligkeit
        let arc = bild(&e("arc"), &[rgb(1, 9, 3); 91]);
        let Aus(b) = arc.last().unwrap() else { panic!() };
        assert_eq!((arc.len(), &b[..9]), (7, &[0, 0xC0, 1, 1, 0, 0x96, 9, 0, 0][..]));
    }

    #[test]
    fn freie_pakete_aus_der_geraetedatei() {
        let mut g = e("frei");
        (g.start, g.bild) = (vec!["feature 07 0a".into()], vec!["out 00 b1 01 R1 G1 B1".into(), "out 00 b1 02 R2 G2 B2".into()]);
        assert_eq!((pruefe(&g), lagen(&g).len(), start(&g)), (Ok(()), 2, vec![Feature(vec![7, 10])]));
        assert_eq!(bild(&g, &[rgb(1, 2, 3), rgb(4, 5, 6)])[1], Aus(vec![0, 0xB1, 2, 4, 5, 6]));
        for falsch in ["00 01 R1", "out", "out 1", "out zz R1", "out 00 R0", "out 00 R999", "out 00 +1"] {
            g.bild = vec![falsch.into(), "out 00 R1".into()];
            assert!(pruefe(&g).is_err(), "{falsch}");
        }
        (g.bild, g.start) = (vec!["out 00 R1".into()], vec!["out 00 R1".into()]);
        assert!(pruefe(&g).is_err(), "Farben gibt es erst im Bild");
        assert!(pruefe(&e("gibt-es-nicht")).is_err());
    }

    #[test]
    fn liest_die_firmware() {
        assert!(firmware(b"\0\x901.19.7\0\0") >= [1, 19, 7]);
        assert!(firmware(b"\0\x901.18.9\0") < [1, 19, 7]);
        assert_eq!(firmware(&[0; 8]), [0, 0, 0]);
    }
}
