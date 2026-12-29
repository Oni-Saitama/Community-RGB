//! Prüfungen, bevor etwas an den RAM geschickt wird. Pflicht auf AMD-Mainboards, dort hat das noch niemand ausprobiert.
//! Gefährlich ist nicht das Licht, sondern dass an derselben Leitung der Speicher mit den Riegeldaten hängt (0x50 bis 0x57).
//! Ist der beschädigt, startet der PC nicht mehr. Hintergrund: https://github.com/ubihazard/ddr5-spd-recovery
//! Eine Garantie ist das nicht: Im Zweifel bleibt der RAM gesperrt, geschrieben wird an 0x50 bis 0x57 hier nie.
use super::sperre;
use crate::kanal::Erg;
use crate::smbus::{Leitung, Smbus};
use crate::system;
use crate::zentrale::daten_ordner;
use gemeinsam::prozesse;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Programme, die selbst auf RAM-Riegel zugreifen: Anfang des Dateinamens und wie der Nutzer sie kennt.
/// shortcut: die Liste kann nie vollständig sein, ergänzen falls jemand ein weiteres meldet
const STOERER: [(&str, &str); 30] = [
    ("mystic_light", "MSI Center / Mystic Light"), ("ledkeeper", "MSI Center / Mystic Light"), ("lightkeeper", "MSI Center / Mystic Light"),
    ("msi_", "MSI Center / Mystic Light"), ("msi.", "MSI Center / Mystic Light"), ("dragoncenter", "MSI Center / Mystic Light"),
    ("openrgb", "OpenRGB"), ("signalrgb", "SignalRGB"), ("icue", "Corsair iCUE"), ("corsair", "Corsair iCUE"),
    ("armoury", "ASUS Armoury Crate / Aura"), ("lightingservice", "ASUS Armoury Crate / Aura"), ("aura", "ASUS Armoury Crate / Aura"), ("aac", "ASUS Armoury Crate / Aura"),
    ("rgbfusion", "Gigabyte Control Center / RGB Fusion"), ("gigabyte", "Gigabyte Control Center / RGB Fusion"),
    ("asrrgb", "ASRock Polychrome"), ("asrpolychrome", "ASRock Polychrome"),
    ("trident", "G.Skill Trident Z Lighting Control"), ("furyctrl", "Kingston FURY CTRL"), ("ngenuity", "HyperX NGENUITY"),
    ("hwinfo", "HWiNFO"), ("cpuz", "CPU-Z"), ("cpu-z", "CPU-Z"), ("aida64", "AIDA64"), ("thaiphoon", "Thaiphoon Burner"),
    ("fancontrol", "FanControl"), ("librehardwaremonitor", "LibreHardwareMonitor"), ("openhardwaremonitor", "OpenHardwareMonitor"), ("argusmonitor", "Argus Monitor"),
];

/// So oft wird im Betrieb nachgesehen, ob inzwischen so ein Programm läuft.
const ABSTAND: Duration = Duration::from_secs(10);

const DDR4: u8 = 0x1A;
const DDR5: u8 = 0x22;

/// Fällt der RAM selbst durch, bleibt er bis zum Neustart des Dienstes gesperrt. Sonst würde er alle zehn Sekunden wieder abgefragt.
static GESPERRT: Mutex<Option<String>> = Mutex::new(None);

/// Der Verwaltungschip eines DDR5-Riegels: Adresse und die Werte aus REGISTER.
type Hub = (u8, [u8; 5]);
/// Kennung (zwei Bytes), gewählte Speicherseite, Schreibschutz der Blöcke 0 bis 7 und 8 bis 15.
const REGISTER: [u8; 5] = [0x00, 0x01, 0x0B, 0x0C, 0x0D];

#[derive(Default)]
pub struct Schutz {
    /// Zustand vor dem ersten Schreiben. Leer, wenn es nichts zu vergleichen gibt
    hubs: Vec<Hub>,
    /// None: keine Prüfung im Betrieb
    naechste: Option<Instant>,
    bild_geprueft: bool,
}

/// Liegt diese Datei da, hat sich am RAM nach dem Schreiben etwas verändert. Dann bleibt er auch nach einem Neustart gesperrt.
fn dauersperre() -> PathBuf {
    daten_ordner().join("ram-gesperrt")
}

/// Der einzige Weg der RAM-Treiber zu ihrer Leitung. Auf AMD-Mainboards nur, wenn alles bestanden ist.
pub fn oeffne() -> Erg<(Smbus, Schutz)> {
    if system::intel() {
        return Ok((Smbus::ram()?, Schutz::default()));
    }
    if let Some(grund) = sperre(&GESPERRT).clone() {
        return Err(grund);
    }
    if dauersperre().exists() {
        return Err("Dauerhaft gesperrt: Bei einem früheren Versuch hat sich am RAM etwas Unerwartetes geändert. Community RGB schickt ihm nichts mehr".into());
    }
    // Erst alles, was ohne Zugriff auf die Leitung geht
    let arten = system::ram_arten();
    pruefe_arten(&arten)?;
    pruefe_programme(&prozesse::laufende())?;
    let bus = Smbus::ram()?;
    if !bus.hat_sperre() {
        return Err("Aus Sicherheitsgründen gesperrt: Andere Programme lassen sich nicht vom RAM fernhalten. Starte den PC neu".into());
    }
    let hubs = if arten[0] == DDR5 { merke_fehler(pruefe_hubs(&bus, arten.len()))? } else { vec![] };
    Ok((bus, Schutz { hubs, naechste: Some(Instant::now() + ABSTAND), bild_geprueft: false }))
}

fn merke_fehler<T>(r: Erg<T>) -> Erg<T> {
    if let Err(grund) = &r {
        *sperre(&GESPERRT) = Some(grund.clone());
    }
    r
}

fn pruefe_arten(arten: &[u8]) -> Erg<()> {
    match arten {
        [DDR4 | DDR5, rest @ ..] if rest.iter().all(|a| *a == arten[0]) => Ok(()),
        _ => Err("Aus Sicherheitsgründen gesperrt: Der PC verrät nicht eindeutig, welcher RAM eingebaut ist".into()),
    }
}

fn pruefe_programme(laufende: &[String]) -> Erg<()> {
    if laufende.is_empty() {
        return Err("Aus Sicherheitsgründen gesperrt: Die laufenden Programme lassen sich nicht prüfen".into());
    }
    match STOERER.iter().find(|(anfang, _)| laufende.iter().any(|p| p.starts_with(anfang))) {
        Some((_, programm)) => Err(format!("Aus Sicherheitsgründen gesperrt: {programm} läuft und greift vielleicht auch auf den RAM zu. Beende es ganz, auch seinen Autostart. Danach geht es hier von selbst weiter")),
        None => Ok(()),
    }
}

/// Liest nur. Zweimal, denn eine gestörte Leitung liefert nicht zweimal dasselbe.
fn lies_hubs(bus: &impl Leitung) -> Erg<Vec<Hub>> {
    let einmal = || -> Vec<(u8, [Option<u8>; 5])> {
        // Ein leerer Steckplatz antwortet schon auf die erste Frage nicht
        (0x50..=0x57).filter(|adr| bus.lies(*adr, REGISTER[0]).is_some()).map(|adr| (adr, REGISTER.map(|r| bus.lies(adr, r)))).collect()
    };
    let (a, b) = bus.am_stueck(|| Ok((einmal(), einmal())))?;
    let hubs: Vec<Hub> = a.iter().filter_map(|(adr, w)| Some((*adr, [w[0]?, w[1]?, w[2]?, w[3]?, w[4]?]))).collect();
    if a != b || hubs.len() != a.len() {
        return Err("Aus Sicherheitsgründen gesperrt: Der RAM antwortet nicht zuverlässig. Es wurde nichts verändert".into());
    }
    Ok(hubs)
}

fn pruefe_hubs(bus: &impl Leitung, riegel: usize) -> Erg<Vec<Hub>> {
    let hubs = lies_hubs(bus)?;
    // Steht die Seite nicht auf 0, hat ein anderes Programm sie verstellt. Manche Chips melden dann auch ihre Kennung nicht mehr
    if hubs.iter().any(|(_, w)| w[2] != 0) {
        return Err("Aus Sicherheitsgründen gesperrt: Ein anderes Programm hat den RAM verstellt. Fahre den PC ganz herunter, statt ihn neu zu starten. Community RGB hat nichts verändert".into());
    }
    if hubs.len() != riegel || hubs.iter().any(|(_, w)| w[0] != 0x51 || !matches!(w[1], 0x08 | 0x18)) {
        return Err("Aus Sicherheitsgründen gesperrt: Nicht jeder RAM-Riegel hat sich richtig gemeldet. Es wurde nichts verändert".into());
    }
    // Blöcke 0 bis 9: Grunddaten und Herstellerangaben. Sind sie geschützt, startet der PC notfalls ohne EXPO noch mit diesem Riegel
    if hubs.iter().any(|(_, w)| w[3] != 0xFF || w[4] & 3 != 3) {
        return Err("Aus Sicherheitsgründen gesperrt: Bei diesem RAM sind wichtige Daten nicht schreibgeschützt. Ein Fehler könnte ihn unbrauchbar machen. Es wurde nichts verändert".into());
    }
    Ok(hubs)
}

impl Schutz {
    /// Vor jedem Bild: Läuft inzwischen ein Programm, das stört?
    pub fn vor_bild(&mut self) -> Erg<()> {
        let jetzt = Instant::now();
        if self.naechste.is_some_and(|n| n <= jetzt) {
            pruefe_programme(&prozesse::laufende())?;
            self.naechste = Some(jetzt + ABSTAND);
        }
        Ok(())
    }

    /// Nach dem ersten Bild noch einmal vergleichen.
    pub fn nach_bild(&mut self, bus: &impl Leitung) -> Erg<()> {
        if std::mem::replace(&mut self.bild_geprueft, true) { Ok(()) } else { self.vergleiche(bus) }
    }

    /// Hat das Schreiben an die Beleuchtungschips etwas an den Riegeln verändert?
    pub fn vergleiche(&self, bus: &impl Leitung) -> Erg<()> {
        if self.hubs.is_empty() {
            return Ok(());
        }
        let jetzt = lies_hubs(bus);
        // Eine gestörte Leitung allein beweist noch keine Veränderung
        if jetzt.as_ref().is_ok_and(|h| *h != self.hubs) {
            let _ = std::fs::write(dauersperre(), format!("Vorher: {:02X?}\nNachher: {jetzt:02X?}\n", self.hubs));
        }
        merke_fehler(self.pruefe_unveraendert(&jetzt))
    }

    fn pruefe_unveraendert(&self, jetzt: &Erg<Vec<Hub>>) -> Erg<()> {
        if jetzt.as_ref().is_ok_and(|h| *h == self.hubs) {
            return Ok(());
        }
        Err("Sofort angehalten: Der RAM verhält sich anders als vorher. Speichere deine Arbeit und fahre den PC ganz herunter, statt ihn neu zu starten. Benutze die RAM-Beleuchtung hier nicht mehr".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::smbus::Nachbau;

    const GUT: [u8; 5] = [0x51, 0x18, 0, 0xFF, 0x03];

    fn leitung(riegel: &[(u8, [u8; 5])]) -> Nachbau {
        let bus = Nachbau::default();
        for (adr, werte) in riegel {
            REGISTER.iter().zip(werte).for_each(|(r, w)| bus.setze(*adr, *r, &[*w]));
        }
        bus
    }

    #[test]
    fn nur_eindeutiger_ram() {
        assert!(pruefe_arten(&[DDR5, DDR5]).is_ok() && pruefe_arten(&[DDR4]).is_ok());
        for a in [&[][..], &[0], &[2, 2], &[DDR5, DDR4], &[DDR5, 0]] {
            assert!(pruefe_arten(a).is_err(), "{a:?}");
        }
    }

    #[test]
    fn stoerende_programme_sperren() {
        let p = |n: &[&str]| pruefe_programme(&n.iter().map(|n| n.to_string()).collect::<Vec<_>>());
        assert!(p(&["explorer.exe", "msiexec.exe", "msiafterburner.exe", "communityrgb.exe", "communityrgb-dienst.exe"]).is_ok());
        // Ohne Auskunft von Windows lieber nicht
        assert!(p(&[]).is_err());
        for n in ["mystic_light_service.exe", "ledkeeper2.exe", "msi.centralserver.exe", "msi_central_service.exe", "hwinfo64.exe", "openrgb.exe"] {
            assert!(p(&["explorer.exe", n]).is_err(), "{n}");
        }
        assert!(p(&["ledkeeper2.exe"]).unwrap_err().contains("MSI Center"));
        assert!(STOERER.iter().all(|(anfang, _)| *anfang == anfang.to_lowercase()));
    }

    #[test]
    fn riegel_muessen_alles_bestehen_und_werden_nur_gelesen() {
        let mit = |stelle: usize, wert: u8| { let mut w = GUT; w[stelle] = wert; w };
        let faelle = [
            ("gut", vec![(0x51, GUT), (0x53, GUT)], true),
            ("ohne Temperaturfühler", vec![(0x51, mit(1, 0x08)), (0x53, GUT)], true),
            ("ganz geschützt", vec![(0x51, mit(4, 0xFF)), (0x53, GUT)], true),
            ("ein Riegel fehlt", vec![(0x51, GUT)], false),
            ("einer zu viel", vec![(0x50, GUT), (0x51, GUT), (0x53, GUT)], false),
            ("andere Kennung", vec![(0x51, GUT), (0x53, mit(0, 0x30))], false),
            ("Seite verstellt", vec![(0x51, GUT), (0x53, mit(2, 1))], false),
            ("Seite verstellt, Kennung weg", vec![(0x51, GUT), (0x53, [0, 0, 3, 0, 0])], false),
            ("ohne Schreibschutz", vec![(0x51, GUT), (0x53, mit(3, 0))], false),
            ("ein Block offen", vec![(0x51, GUT), (0x53, mit(3, 0x7F))], false),
            ("Herstellerangaben offen", vec![(0x51, GUT), (0x53, mit(4, 0x01))], false),
        ];
        for (name, riegel, erlaubt) in faelle {
            let bus = leitung(&riegel);
            assert_eq!(pruefe_hubs(&bus, 2).is_ok(), erlaubt, "{name}");
            assert!(bus.protokoll.borrow().is_empty(), "{name}: geschrieben");
            assert!(bus.gefragt.borrow().iter().all(|a| (0x50..=0x57).contains(a)), "{name}: {:?}", bus.gefragt.borrow());
        }
    }

    #[test]
    fn verstellte_seite_wird_als_solche_gemeldet() {
        let bus = leitung(&[(0x51, [0, 0, 3, 0, 0])]);
        assert!(pruefe_hubs(&bus, 1).unwrap_err().contains("ganz herunter"));
    }

    #[test]
    fn unzuverlaessige_antworten_sperren() {
        // Die Kennung stimmt nur beim ersten Durchgang
        let bus = leitung(&[(0x51, GUT)]);
        bus.reihe.borrow_mut().insert((0x51, 0x00), vec![0x51, 0x51, 0x51, 0x50].into());
        assert!(pruefe_hubs(&bus, 1).is_err());
        // Ein Register antwortet gar nicht
        let bus = Nachbau::default();
        bus.setze(0x51, 0x00, &[0x51, 0x18]);
        assert!(pruefe_hubs(&bus, 1).is_err());
    }

    #[test]
    fn aenderungen_nach_dem_schreiben_fallen_auf() {
        let bus = leitung(&[(0x51, GUT)]);
        let s = Schutz { hubs: pruefe_hubs(&bus, 1).unwrap(), ..Default::default() };
        assert!(s.pruefe_unveraendert(&lies_hubs(&bus)).is_ok());
        bus.setze(0x51, 0x0B, &[1]);
        assert!(s.pruefe_unveraendert(&lies_hubs(&bus)).is_err());
        assert!(s.pruefe_unveraendert(&Err(String::new())).is_err());
        // Auf Intel gibt es nichts zu vergleichen
        assert!(Schutz::default().vergleiche(&bus).is_ok());
    }
}
