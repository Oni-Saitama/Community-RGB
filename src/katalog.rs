//! Alle Geräte, die Community RGB kennt. Jedes ist eine kleine JSON-Datei im Ordner "geraete".
//! Viele Modelle mit derselben Technik stehen zusammen in einer Datei unter "geraete/familien".
use crate::modell::Art;
use serde::Deserialize;
use serde_json::{Map, Value};
use std::sync::RwLock;

include!(concat!(env!("OUT_DIR"), "/katalog.rs"));

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Eintrag {
    /// Dateiname (in Familien ausdrücklich angegeben), zugleich der Schlüssel in den Einstellungen.
    pub id: String,
    pub name: String,
    pub hersteller: String,
    pub art: Art,
    /// Welcher Teil des Dienstes das Gerät ansteuert, siehe src/bin/dienst/geraete/mod.rs.
    pub treiber: String,

    // Woran es erkannt wird. Genau eine Angabe, geschrieben wird nur bei exakter Übereinstimmung.
    /// "vvvv:pppp"
    pub usb: Option<String>,
    /// "vvvv:pppp/vvvv:pppp", Karte und Hersteller-Kennung
    pub pci: Option<String>,
    /// Name des Mainboards, wie ihn das BIOS meldet
    pub mainboard: Option<String>,
    /// Hersteller des Mainboards, wie ihn das BIOS meldet. Nur zusammen mit einem Chip, der sich vorher durch reines Lesen zu erkennen gibt
    pub board_hersteller: Option<String>,
    /// Anfang der Teilenummer auf dem Riegel
    pub ram: Option<String>,

    /// Welche Schnittstelle eines USB-Geräts gemeint ist: Teil des Pfads ("&mi_02") und Nutzung ("0001:0002", nur die Seite "ff42:", mehrere mit Leerzeichen)
    pub teil: Option<String>,
    pub nutzung: Option<String>,
    /// Spielart des Protokolls, je nach Treiber
    pub variante: String,
    /// LEDs als Raster und die beiden Kennzahlen im Razer-Protokoll
    pub reihen: u8,
    pub spalten: u8,
    pub nummer: u8,
    pub led: u8,

    /// Nur Variante "frei": Pakete als Text, zum Beispiel "out 00 08 01 R1 G1 B1". Einmal zum Start, für jedes Bild, zum Schluss
    pub start: Vec<String>,
    pub bild: Vec<String>,
    pub ende: Vec<String>,

    /// Tastenanordnung aus "geraete/tasten".
    pub tasten: Option<String>,
    /// Kennung des Beleuchtungschips, wenn der Treiber sie zusätzlich prüft.
    pub chip: Option<String>,
    /// Name des Windows-Tongeräts bei Headsets.
    pub ton: Option<String>,
    /// Hat jemand mit genau diesem Gerät bestätigt, dass es geht?
    pub geprueft: bool,
    /// Woher das Wissen über die Ansteuerung kommt, mit Lizenz.
    pub quelle: String,
    /// Vom Nutzer selbst dazugelegt. Steht nie in einer Datei
    #[serde(skip)]
    pub eigen: bool,
}

impl Eintrag {
    /// Mehr Farben passen beim Razer-Protokoll nicht in einen Befehl.
    pub fn raster_passt(&self) -> bool {
        let platz = if self.variante == "linear" { 16 } else { 25 };
        matches!(self.variante.as_str(), "standard" | "erweitert" | "linear") && (1..=platz).contains(&self.spalten) && self.reihen > 0
    }
}

/// Selbst dazugelegte Geräte, zusätzlich zu den eingebauten.
static EIGENE: RwLock<Vec<Eintrag>> = RwLock::new(vec![]);

pub fn setze_eigene(liste: Vec<Eintrag>) {
    *EIGENE.write().unwrap_or_else(|e| e.into_inner()) = liste;
}

/// Liest eine Gerätedatei, wie sie eine KI oder ein anderer Nutzer liefert. Erlaubt sind nur USB-Geräte mit eigener Kennung.
pub fn lies_eigenes(text: &str) -> Result<Eintrag, String> {
    // Eine KI schreibt gern noch etwas drumherum
    let von = text.find('{').ok_or("In der Zwischenablage ist keine Gerätedatei")?;
    let mut e = serde_json::Deserializer::from_str(&text[von..]).into_iter::<Eintrag>().next()
        .ok_or("In der Zwischenablage ist keine Gerätedatei")?.map_err(|f| format!("Die Gerätedatei hat einen Fehler: {f}"))?;
    let usb = e.usb.take().unwrap_or_default().to_lowercase();
    let teile: Vec<&str> = usb.split(':').collect();
    if teile.len() != 2 || teile.iter().any(|t| t.len() != 4 || !t.bytes().all(|b| b.is_ascii_hexdigit())) || [&e.pci, &e.mainboard, &e.board_hersteller, &e.ram].iter().any(|m| m.is_some()) {
        return Err("Selbst hinzufügen lassen sich nur USB-Geräte mit einer Kennung wie 1234:abcd".into());
    }
    if e.name.trim().is_empty() || e.hersteller.trim().is_empty() || e.quelle.trim().is_empty() {
        return Err("In der Gerätedatei fehlen Name, Hersteller oder Quelle".into());
    }
    if eingebaute().any(|e| e.geprueft && e.usb.is_some_and(|u| u.eq_ignore_ascii_case(&usb))) {
        return Err("Dieses Gerät kennt Community RGB schon, und es ist geprüft".into());
    }
    if e.tasten.as_deref().is_some_and(|t| tasten(t).is_none()) {
        return Err("Die Tastenanordnung in der Gerätedatei gibt es nicht".into());
    }
    e.name = e.name.chars().filter(|c| !c.is_control()).take(80).collect();
    e.hersteller = e.hersteller.chars().filter(|c| !c.is_control()).take(40).collect();
    (e.id, e.usb, e.geprueft, e.eigen) = (format!("eigen-{}", usb.replace(':', "-")), Some(usb), false, true);
    Ok(e)
}

pub fn alle() -> Vec<Eintrag> {
    let eigene = EIGENE.read().unwrap_or_else(|e| e.into_inner()).clone();
    // Wer für ein ungeprüftes Gerät eine bessere Datei hat, soll sie benutzen können
    let mut liste: Vec<Eintrag> = eingebaute().filter(|e| !eigene.iter().any(|m| m.usb == e.usb)).collect();
    liste.extend(eigene);
    liste
}

fn eingebaute() -> impl Iterator<Item = Eintrag> {
    // Ein Tippfehler in einer Datei fällt im Test auf, hier würde er nur dieses Gerät kosten
    let einzeln = GERAETE.iter().filter_map(|(id, text)| Some(Eintrag { id: id.to_string(), ..serde_json::from_str(text).ok()? }));
    einzeln.chain(FAMILIEN.iter().flat_map(|(_, text)| familie(text).unwrap_or_default()))
}

pub fn finde(id: &str) -> Option<Eintrag> {
    alle().into_iter().find(|e| e.id == id)
}

/// Was für alle Geräte der Familie gilt, steht einmal unter "gemeinsam".
fn familie(text: &str) -> serde_json::Result<Vec<Eintrag>> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Familie {
        gemeinsam: Map<String, Value>,
        geraete: Vec<Map<String, Value>>,
    }
    let f: Familie = serde_json::from_str(text)?;
    f.geraete.into_iter().map(|g| serde_json::from_value(Value::Object(f.gemeinsam.clone().into_iter().chain(g).collect()))).collect()
}

/// Eine Taste. Lage und Größe in Tastenbreiten, Beschriftung wie aufgedruckt.
#[derive(Clone, Debug, Deserialize)]
pub struct Taste {
    pub led: u8,
    pub x: f32,
    pub y: f32,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub klein: String,
    #[serde(default = "eins")]
    pub b: f32,
    #[serde(default = "eins")]
    pub h: f32,
    /// Die Enter-Taste mit der Ecke
    #[serde(default)]
    pub ecke: bool,
}

fn eins() -> f32 {
    1.0
}

pub struct Tastatur {
    pub tasten: Vec<Taste>,
    pub breite: f32,
    pub hoehe: f32,
}

impl Tastatur {
    /// Lage für die Effekte: leicht schräg von links (0) nach rechts (1).
    pub fn lage(&self, t: &Taste) -> f64 {
        ((t.x + t.b / 2.0 + t.y * 0.4) / (self.breite + self.hoehe * 0.4)) as f64
    }
}

pub fn tasten(name: &str) -> Option<Tastatur> {
    let text = TASTEN.iter().find(|t| t.0 == name)?.1;
    let tasten: Vec<Taste> = serde_json::from_str(text).ok()?;
    let max = |f: fn(&Taste) -> f32| tasten.iter().map(f).fold(1.0, f32::max);
    Some(Tastatur { breite: max(|t| t.x + t.b), hoehe: max(|t| t.y + t.h), tasten })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn eigene_geraete_nur_mit_usb() {
        let gut = r#"Hier ist es: ```json {"name":"Test Maus","hersteller":"Test","art":"maus","treiber":"einfach","variante":"frei","usb":"ABCD:0001","bild":["out 00 R1 G1 B1"],"quelle":"Test"} ``` Viel Spaß"#;
        let e = lies_eigenes(gut).unwrap();
        assert_eq!((e.id.as_str(), e.usb.as_deref(), e.geprueft, e.eigen), ("eigen-abcd-0001", Some("abcd:0001"), false, true));
        for (alt, neu) in [("ABCD:0001", "../../x"), ("ABCD:0001", "1b1c:1b33"), ("\"usb\"", "\"pci\""), ("\"name\"", "\"nam\""), ("Test Maus", " ")] {
            assert!(lies_eigenes(&gut.replace(alt, neu)).is_err(), "{neu}");
        }
        assert!(lies_eigenes("nichts").is_err());
    }

    #[test]
    fn alle_dateien_sind_gueltig() {
        for (id, text) in GERAETE {
            serde_json::from_str::<Eintrag>(text).unwrap_or_else(|f| panic!("{id}.json: {f}"));
        }
        for (id, text) in FAMILIEN {
            familie(text).unwrap_or_else(|f| panic!("{id}.json: {f}"));
        }
        let (mut ids, mut kennungen) = (HashSet::new(), HashSet::new());
        for e in alle() {
            let id = &e.id;
            assert!(!id.is_empty() && ids.insert(id.clone()), "{id} gibt es doppelt");
            let merkmale: Vec<_> = [&e.usb, &e.pci, &e.mainboard, &e.board_hersteller, &e.ram].into_iter().flatten().collect();
            assert_eq!(merkmale.len(), 1, "{id}.json braucht genau eine Kennung (usb, pci, mainboard, board_hersteller oder ram)");
            assert!(kennungen.insert(merkmale[0].to_lowercase()), "{id}: {} gehört schon zu einem anderen Gerät", merkmale[0]);
            if e.treiber == "razer" {
                assert!(e.raster_passt(), "{id}: Raster falsch");
            }
            assert!(!e.name.is_empty() && !e.hersteller.is_empty() && !e.quelle.is_empty(), "{id}.json: name, hersteller und quelle fehlen");
            if let Some(t) = &e.tasten {
                let k = tasten(t).unwrap_or_else(|| panic!("{id}.json: Tasten {t} fehlen"));
                assert!(k.tasten.iter().all(|t| (0.0..=1.0).contains(&k.lage(t))));
            }
        }
    }
}
