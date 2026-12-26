//! Einstellungen und Nachrichten. Alles geht als JSON über die Leitung und in die Einstellungsdatei.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Effekt {
    Aus,
    #[default]
    Statisch,
    Atmen,
    Welle,
    Farbwechsel,
    Regenbogen,
    Lauflicht,
    Funkeln,
    Blinken,
}

impl Effekt {
    pub const ALLE: [Effekt; 9] = [
        Effekt::Aus, Effekt::Statisch, Effekt::Atmen, Effekt::Welle, Effekt::Farbwechsel,
        Effekt::Regenbogen, Effekt::Lauflicht, Effekt::Funkeln, Effekt::Blinken,
    ];

    pub fn name(self) -> String {
        format!("{self:?}")
    }
    pub fn animiert(self) -> bool {
        !matches!(self, Effekt::Aus | Effekt::Statisch)
    }
    /// Der Effekt bringt seine Farben selbst mit.
    pub fn bunt(self) -> bool {
        matches!(self, Effekt::Farbwechsel | Effekt::Regenbogen)
    }
    /// Dieser Effekt, oder der ähnlichste, den das Gerät kann. Eine leere Liste heißt: Es kann alle.
    pub fn oder(self, kann: &[Effekt]) -> Effekt {
        let ersatz = match self {
            Effekt::Farbwechsel => Effekt::Regenbogen,
            Effekt::Regenbogen => Effekt::Farbwechsel,
            _ => Effekt::Statisch,
        };
        if kann.is_empty() || kann.contains(&self) { self } else if kann.contains(&ersatz) { ersatz } else { Effekt::Statisch }
    }
}

/// In JSON als "#RRGGBB".
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

pub const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb { r, g, b }
}

impl TryFrom<String> for Rgb {
    type Error = String;
    fn try_from(s: String) -> Result<Rgb, String> {
        let hex = s.trim().trim_start_matches('#');
        match u32::from_str_radix(hex, 16) {
            Ok(c) if hex.len() == 6 => Ok(rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)),
            _ => Err(format!("{s} ist keine Farbe")),
        }
    }
}

impl From<Rgb> for String {
    fn from(c: Rgb) -> String {
        format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b)
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Licht {
    pub effekt: Effekt,
    pub farbe: Rgb,
    pub helligkeit: u8,
    pub tempo: u8,
    /// Weitere Effekte darüber, der letzte liegt ganz oben.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ebenen: Vec<Licht>,
}

impl Default for Licht {
    fn default() -> Licht {
        Licht { effekt: Effekt::Statisch, farbe: rgb(0, 0, 255), helligkeit: 100, tempo: 50, ebenen: vec![] }
    }
}

pub const MAX_EBENEN: usize = 4;

impl Licht {
    pub fn aus() -> Licht {
        Licht { effekt: Effekt::Aus, ..Licht::default() }
    }
    pub fn animiert(&self) -> bool {
        self.effekt.animiert() || self.ebenen.iter().any(|e| e.effekt.animiert())
    }
    fn pruefe(&mut self) {
        self.helligkeit = self.helligkeit.clamp(5, 100);
        self.tempo = self.tempo.min(100);
        self.ebenen.truncate(MAX_EBENEN);
        for e in &mut self.ebenen {
            e.ebenen.clear();
            e.pruefe();
        }
    }
}

/// Was der Nutzer für ein einzelnes Gerät eingestellt hat.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Wahl {
    pub licht: Licht,
    pub dpi: Vec<u32>,
    /// Aktive DPI-Stufe, None = Wert aus der Maus übernehmen.
    pub stufe: Option<usize>,
    /// Abtastrate, 0 = nicht verändern.
    pub hz: u32,
    /// Anzahl LEDs je Anschluss.
    pub leds: Vec<u32>,
    /// Der Nutzer will dieses noch ungeprüfte Gerät ausprobieren.
    pub erlaubt: bool,
    /// Beim Ausprobieren blieb der PC stehen, deshalb hat der Dienst die Erlaubnis zurückgenommen.
    pub abgestuerzt: bool,
}

impl Default for Wahl {
    fn default() -> Wahl {
        Wahl { licht: Licht::default(), dpi: vec![400, 800, 1600, 3200], stufe: None, hz: 0, leds: vec![], erlaubt: false, abgestuerzt: false }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Sprache {
    /// Wie Windows: Deutsch oder sonst Englisch
    #[default]
    Automatisch,
    Deutsch,
    Englisch,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Einstellungen {
    pub sprache: Sprache,
    /// Alles vorübergehend dunkel.
    pub dunkel: bool,
    /// Alle Geräte leuchten gleich.
    pub gemeinsam: bool,
    pub alle: Licht,
    /// Nach Geräte-Id aus dem Katalog.
    pub geraete: BTreeMap<String, Wahl>,
    /// Im Mainboard "aus" speichern, damit es bei ausgeschaltetem PC dunkel bleibt.
    pub mainboard_aus: bool,
    /// Beim Herunterfahren auch alles andere ausschalten.
    pub alles_aus: bool,
    /// Dimmen, solange Windows die Bildschirme ausgeschaltet hat.
    pub ruhe: bool,
    /// Helligkeit in Prozent während der Ruhe, 0 = ganz aus.
    pub ruhe_helligkeit: u8,
}

impl Default for Einstellungen {
    fn default() -> Einstellungen {
        Einstellungen {
            sprache: Sprache::Automatisch, dunkel: false, gemeinsam: false, alle: Licht::default(), geraete: BTreeMap::new(),
            mainboard_aus: false, alles_aus: false, ruhe: true, ruhe_helligkeit: 10,
        }
    }
}

impl Einstellungen {
    pub fn wahl(&self, id: &str) -> Wahl {
        self.geraete.get(id).cloned().unwrap_or_default()
    }
    pub fn licht(&self, id: &str) -> Licht {
        if self.gemeinsam { self.alle.clone() } else { self.wahl(id).licht }
    }

    /// Begrenzt alle Werte auf das, was Geräte vertragen. Die Leitung ist für jedes Programm des Nutzers offen.
    pub fn geprueft(mut self) -> Einstellungen {
        self.alle.pruefe();
        self.ruhe_helligkeit = self.ruhe_helligkeit.min(100);
        for w in self.geraete.values_mut() {
            w.licht.pruefe();
            w.dpi.truncate(6);
            w.dpi.iter_mut().for_each(|d| *d = (*d / 50 * 50).clamp(100, 18000));
            if w.dpi.is_empty() {
                w.dpi.push(800);
            }
            w.stufe = w.stufe.map(|s| s.min(w.dpi.len() - 1));
            w.leds.truncate(8);
            w.leds.iter_mut().for_each(|n| *n = (*n).min(120));
        }
        self
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Art {
    #[default]
    Tastatur,
    Maus,
    Mainboard,
    Ram,
    Grafikkarte,
    Strip,
    Headset,
    Mauspad,
    Zubehoer,
}

impl Art {
    pub fn titel(self) -> &'static str {
        match self {
            Art::Tastatur => "Tastatur",
            Art::Maus => "Maus",
            Art::Mainboard => "Mainboard",
            Art::Ram => "RAM",
            Art::Grafikkarte => "Grafikkarte",
            Art::Strip => "LED-Strip",
            Art::Headset => "Headset",
            Art::Mauspad => "Mauspad",
            Art::Zubehoer => "Zubehör",
        }
    }
}

/// Was ein Gerät kann. Die Oberfläche zeigt nur dazu passende Regler.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Kann {
    pub licht: bool,
    /// Mehrere Effekte übereinander.
    pub ebenen: bool,
    /// Effekte laufen im Gerät und sehen etwas anders aus als in der Vorschau.
    pub im_chip: bool,
    /// Nur diese Effekte, leer = alle.
    pub effekte: Vec<Effekt>,
    /// Die aktuelle Farbe lässt sich im Gerät speichern.
    pub speichern: bool,
    /// Kann "aus" für die Zeit ohne PC speichern.
    pub pc_aus: bool,
    pub dpi: bool,
    pub hz: Vec<u32>,
    /// Anzahl der Anschlüsse, an denen der Nutzer die LEDs zählen muss.
    pub anschluesse: usize,
    pub akku: bool,
    /// Namen der Klangmodi im Gerät.
    pub klang: Vec<String>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GeraetInfo {
    pub id: String,
    pub name: String,
    pub hersteller: String,
    pub art: Art,
    pub verbunden: bool,
    /// Noch niemand hat dieses Modell bestätigt.
    pub ungeprueft: bool,
    /// Ungeprüft und noch nicht freigegeben: Es wird nichts an das Gerät geschickt.
    pub wartet: bool,
    /// Hängt an der Leitung des Mainboards statt an USB, falsche Befehle wiegen dort schwerer.
    pub heikel: bool,
    /// Vom Nutzer selbst dazugelegt.
    pub eigen: bool,
    /// Warum es gerade nicht geht.
    pub hinweis: Option<String>,
    pub kann: Kann,
    pub hz: u32,
    pub dpi: u32,
    /// Funk-Geräte: Stecker steckt, aber das Gerät selbst ist aus.
    pub schlaeft: bool,
    pub akku: Option<u8>,
    pub laedt: bool,
    pub klang: Option<u8>,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Befehl {
    /// Legt das aktuelle Bild im Gerät ab.
    Speichern,
    Klang(u8),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Anfrage {
    Status,
    Setzen(Einstellungen),
    Befehl(String, Befehl),
    /// Inhalt einer Gerätedatei, die der Nutzer dazulegen will
    Dazulegen(String),
    /// Ein selbst dazugelegtes Gerät wieder entfernen
    Wegnehmen(String),
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Antwort {
    pub fehler: Option<String>,
    pub geraete: Vec<GeraetInfo>,
    pub einstellungen: Einstellungen,
    pub ram_mb: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unbekannte_effekte_werden_ersetzt() {
        use Effekt::*;
        let kann = [Aus, Statisch, Regenbogen];
        assert_eq!([Aus, Farbwechsel, Welle, Regenbogen].map(|e| e.oder(&kann)), [Aus, Regenbogen, Statisch, Regenbogen]);
        assert_eq!((Farbwechsel.oder(&[Aus, Statisch]), Welle.oder(&[])), (Statisch, Welle));
    }

    #[test]
    fn unsinnige_werte_werden_begrenzt() {
        let e: Einstellungen = serde_json::from_str(
            r#"{"ruhe_helligkeit":255,"geraete":{"m":{"dpi":[],"stufe":9,"leds":[9999],"licht":{"helligkeit":0,"tempo":200,"farbe":"00ff00","ebenen":[{},{},{},{},{},{}]}}}}"#,
        ).unwrap();
        let e = e.geprueft();
        let m = &e.geraete["m"];
        assert_eq!((e.ruhe_helligkeit, m.dpi.as_slice(), m.stufe, m.leds[0]), (100, &[800][..], Some(0), 120));
        assert_eq!((m.licht.helligkeit, m.licht.tempo, m.licht.farbe, m.licht.ebenen.len()), (5, 100, rgb(0, 255, 0), MAX_EBENEN));
        assert!(serde_json::from_str::<Rgb>("\"#12345\"").is_err());
    }
}
