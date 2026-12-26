//! Welche Programme sich mit Community RGB in die Quere kommen und welche Treiber fehlen.
use gemeinsam::katalog;
use std::path::Path;
use windows::Win32::Graphics::Gdi::{DISPLAY_DEVICEW, EnumDisplayDevicesW};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::ProcessStatus::EnumProcesses;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::core::PWSTR;
use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

pub struct Programm {
    pub name: &'static str,
    /// Teil des Namens unter "Installierte Apps" oder des Store-Pakets
    suche: &'static [&'static str],
    /// Für Programme ohne Installation
    prozess: &'static str,
    /// Leer: steuert Geräte vieler Hersteller
    pub hersteller: &'static str,
    pub warnung: &'static str,
    pub schritte: &'static [&'static str],
    pub link: (&'static str, &'static str),
    /// Stört höchstens manchmal, dafür gibt es keine Warnung in der Übersicht
    pub nebenbei: bool,
}

const LUEFTER: &str = "Steuert oft auch Lüfter und Pumpen. Wenn du dort Kurven eingestellt hast, behalte das Programm und schalte nur die Beleuchtung darin aus.";
const NORMAL: &[&str] = &[
    "Öffne unten \"Windows: Installierte Apps\".",
    "Suche das Programm, klicke auf die drei Punkte und dann auf \"Deinstallieren\".",
    "Starte den PC neu.",
];
const OHNE: (&str, &str) = ("", "");

pub const PROGRAMME: &[Programm] = &[
    Programm {
        name: "Corsair iCUE", suche: &["icue"], prozess: "icue.exe", hersteller: "Corsair", warnung: LUEFTER,
        schritte: &[
            "Schalte in iCUE eigene Tastenbelegungen ab, die du noch brauchst, oder schreibe sie dir auf. Community RGB hat keine Makros.",
            "Beende iCUE: Rechtsklick auf das Symbol neben der Uhr, dann \"Beenden\".",
            "Öffne unten \"Windows: Installierte Apps\", suche \"iCUE\" und wähle \"Deinstallieren\".",
            "Starte den PC neu.",
        ],
        link: OHNE, nebenbei: false,
    },
    Programm {
        name: "OpenRGB", suche: &["openrgb"], prozess: "openrgb.exe", hersteller: "", warnung: "",
        schritte: &[
            "Beende OpenRGB: Rechtsklick auf das Symbol neben der Uhr, dann \"Exit\".",
            "Nur zum Entpacken geladen? Dann lösche einfach den Ordner.",
            "Installiert? Öffne unten \"Windows: Installierte Apps\", suche \"OpenRGB\" und wähle \"Deinstallieren\".",
            "Startet es weiter mit Windows, entferne es im Task-Manager unter \"Autostart von Apps\".",
        ],
        link: OHNE, nebenbei: false,
    },
    Programm { name: "SignalRGB", suche: &["signalrgb"], prozess: "signalrgb.exe", hersteller: "", warnung: LUEFTER, schritte: NORMAL, link: OHNE, nebenbei: false },
    Programm {
        name: "ASUS Armoury Crate / Aura", suche: &["armoury crate", "armourycrate", "aura sync", "lightingservice", "aura service"], prozess: "", hersteller: "ASUS",
        warnung: "Auf ASUS-Laptops besser behalten, dort steuert es auch Lüfter und Leistung. Am PC gilt das nur, wenn du die Lüfter damit regelst.",
        schritte: &[
            "ASUS rät davon ab, es über die Windows-Einstellungen zu entfernen. Es bleiben sonst Dienste zurück.",
            "Öffne unten die Anleitung von ASUS und lade dort das \"Armoury Crate Uninstall Tool\".",
            "Entpacke die Datei und starte das Programm darin.",
            "Starte den PC neu. Klappt es nicht, starte das Werkzeug danach noch einmal.",
        ],
        link: ("Anleitung von ASUS", "https://rog.asus.com/articles/guides/how-to-cleanly-uninstall-and-reinstall-armoury-crate"),
        nebenbei: false,
    },
    Programm { name: "MSI Center / Mystic Light", suche: &["msi center", "msicenter", "mystic light", "dragon center"], prozess: "", hersteller: "MSI", warnung: LUEFTER, schritte: NORMAL, link: OHNE, nebenbei: false },
    Programm { name: "Gigabyte Control Center / RGB Fusion", suche: &["gigabyte control center", "rgb fusion", "rgbfusion"], prozess: "", hersteller: "Gigabyte", warnung: LUEFTER, schritte: NORMAL, link: OHNE, nebenbei: false },
    Programm { name: "ASRock Polychrome", suche: &["polychrome", "asrrgbled"], prozess: "", hersteller: "ASRock", warnung: "", schritte: NORMAL, link: OHNE, nebenbei: false },
    Programm { name: "Razer Synapse / Chroma", suche: &["razer synapse", "razer chroma", "razer cortex: lighting"], prozess: "", hersteller: "Razer", warnung: "Eigene Tastenbelegungen und Makros funktionieren danach nicht mehr.", schritte: NORMAL, link: OHNE, nebenbei: false },
    Programm { name: "Logitech G HUB", suche: &["logitech g hub", "lghub"], prozess: "", hersteller: "Logitech", warnung: "Eigene Tastenbelegungen und Makros funktionieren danach nicht mehr.", schritte: NORMAL, link: OHNE, nebenbei: false },
    Programm { name: "SteelSeries GG", suche: &["steelseries"], prozess: "", hersteller: "SteelSeries", warnung: "Enthält auch das Mischpult Sonar für den Ton.", schritte: NORMAL, link: OHNE, nebenbei: false },
    Programm { name: "HyperX NGENUITY", suche: &["ngenuity"], prozess: "", hersteller: "HyperX", warnung: "", schritte: NORMAL, link: OHNE, nebenbei: false },
    Programm { name: "Sapphire TriXX", suche: &["trixx"], prozess: "", hersteller: "Sapphire", warnung: LUEFTER, schritte: NORMAL, link: OHNE, nebenbei: false },
    Programm { name: "PowerColor DevilZone", suche: &["devilzone", "devil zone"], prozess: "", hersteller: "PowerColor", warnung: "", schritte: NORMAL, link: OHNE, nebenbei: false },
    Programm { name: "NZXT CAM", suche: &["nzxt cam"], prozess: "", hersteller: "NZXT", warnung: LUEFTER, schritte: NORMAL, link: OHNE, nebenbei: false },
    Programm { name: "Lian Li L-Connect", suche: &["l-connect"], prozess: "", hersteller: "Lian Li", warnung: LUEFTER, schritte: NORMAL, link: OHNE, nebenbei: false },
    Programm {
        name: MCHOSE_HUB, suche: &["mchose"], prozess: "", hersteller: "MCHOSE",
        warnung: "Nicht deinstallieren: Mit ihm verschwindet auch der Klangtreiber, den Equalizer und Raumklang brauchen.",
        schritte: &[
            "Beende MCHOSE HUB: Rechtsklick auf das Symbol neben der Uhr, dann \"Beenden\".",
            "Öffne den Task-Manager (Strg+Umschalt+Esc) und dort \"Autostart von Apps\".",
            "Klicke mit rechts auf \"MCHOSE HUB\" und wähle \"Deaktivieren\". Das spart Arbeitsspeicher.",
        ],
        link: OHNE, nebenbei: true,
    },
    Programm {
        name: DYNAMISCH, suche: &[], prozess: "", hersteller: "", warnung: "",
        schritte: &["Öffne unten die Windows-Einstellung.", "Schalte \"Dynamische Beleuchtung auf meinen Geräten verwenden\" aus."],
        link: ("Dynamische Beleuchtung öffnen", "ms-settings:personalization-lighting"),
        nebenbei: true,
    },
];
pub const MCHOSE_HUB: &str = "MCHOSE HUB";
const DYNAMISCH: &str = "Windows Dynamische Beleuchtung";

/// Was auf diesem PC gefunden wurde.
#[derive(Default)]
pub struct Fund {
    /// Je Eintrag in PROGRAMME
    pub da: Vec<bool>,
    /// Version, falls installiert
    pub pawnio: Option<String>,
    pub nvidia: Option<String>,
    pub amd: Option<String>,
    /// PCI-Kennungen der eingebauten Grafikkarten
    pub karten: Vec<String>,
    /// Hersteller des Mainboards, wie ihn das BIOS meldet
    pub board: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Bedarf {
    Ja,
    Vielleicht,
    Nein,
}

/// Nur RAM und Mainboards ohne USB-Beleuchtung brauchen PawnIO. `geraete`: Ids der erkannten Geräte, None ohne Dienst.
pub fn braucht_pawnio(geraete: Option<&[String]>, board: &str) -> Bedarf {
    let alle = katalog::alle();
    let Some(ids) = geraete else { return Bedarf::Vielleicht };
    if alle.iter().any(|e| e.usb.is_none() && e.pci.is_none() && ids.contains(&e.id)) {
        Bedarf::Ja
    } else if alle.iter().any(|e| e.board_hersteller.as_deref() == Some(board)) {
        // Den Chip auf diesen Mainboards sieht der Dienst erst mit PawnIO
        Bedarf::Vielleicht
    } else {
        Bedarf::Nein
    }
}

/// Liest nur, dauert aber einen Moment und läuft deshalb in einem eigenen Faden.
pub fn suche() -> Fund {
    let apps = installierte();
    let prozesse = prozesse();
    let da = PROGRAMME.iter().map(|p| {
        p.name == DYNAMISCH && CURRENT_USER.open(r"Software\Microsoft\Lighting").and_then(|k| k.get_u32("AmbientLightingEnabled")).is_ok_and(|v| v != 0)
            || apps.iter().any(|(n, _)| p.suche.iter().any(|s| n.contains(s)))
            || !p.prozess.is_empty() && prozesse.iter().any(|n| n == p.prozess)
    }).collect();
    let version = |name: &str| apps.iter().find(|(n, _)| n.starts_with(name)).map(|(_, v)| v.clone());
    let pawnio = Path::new(r"C:\Program Files\PawnIO\PawnIOLib.dll").exists().then(|| version("pawnio").unwrap_or_default());
    Fund { da, pawnio, nvidia: version("nvidia graphics driver").or_else(|| version("nvidia grafiktreiber")), amd: version("amd software"), karten: karten(), board: LOCAL_MACHINE.open(r"HARDWARE\DESCRIPTION\System\BIOS").and_then(|k| k.get_string("BaseBoardManufacturer")).unwrap_or_default().trim().to_string() }
}

fn karten() -> Vec<String> {
    (0..).map_while(|i| {
        let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        unsafe { EnumDisplayDevicesW(None, i, &mut d, 0) }.as_bool().then(|| String::from_utf16_lossy(&d.DeviceID))
    }).collect()
}

/// Name in Kleinbuchstaben und Version aller installierten Programme und Store-Apps.
fn installierte() -> Vec<(String, String)> {
    let mut liste = vec![];
    let uninstall = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    for (wurzel, pfad) in [(LOCAL_MACHINE, uninstall), (LOCAL_MACHINE, r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"), (CURRENT_USER, uninstall)] {
        let Ok(k) = wurzel.open(pfad) else { continue };
        for name in k.keys().into_iter().flatten() {
            if let Ok(e) = k.open(&name)
                && let Ok(titel) = e.get_string("DisplayName")
            {
                liste.push((titel.to_lowercase(), e.get_string("DisplayVersion").unwrap_or_default()));
            }
        }
    }
    let pakete = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";
    if let Ok(k) = CURRENT_USER.open(pakete) {
        liste.extend(k.keys().into_iter().flatten().map(|n| (n.to_lowercase(), String::new())));
    }
    liste
}

fn prozesse() -> Vec<String> {
    let mut pids = vec![0u32; 8192];
    let mut n = 0;
    unsafe {
        if EnumProcesses(pids.as_mut_ptr(), (pids.len() * 4) as u32, &mut n).is_err() {
            return vec![];
        }
        pids.into_iter().take(n as usize / 4).filter_map(|pid| {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut b = [0u16; 1024];
            let mut l = b.len() as u32;
            let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut l).is_ok();
            let _ = CloseHandle(h);
            ok.then(|| String::from_utf16_lossy(&b[..l as usize]).rsplit('\\').next().unwrap_or_default().to_lowercase())
        }).collect()
    }
}

/// Was der Nutzer mit einem Programm tun sollte. `eigene`: Hersteller der Geräte, die Community RGB steuert.
pub fn rat(p: &Programm, eigene: &[String]) -> String {
    let eigenes = eigene.iter().any(|h| h.eq_ignore_ascii_case(p.hersteller));
    match p.name {
        MCHOSE_HUB => "Behalten, aber nicht mehr automatisch starten lassen.".into(),
        DYNAMISCH => "Nur ausschalten, wenn Farben zurückspringen. Windows steuert damit manche neueren Geräte selbst.".into(),
        _ if p.hersteller.is_empty() => "Steuert dieselben Geräte wie Community RGB. Nutze nur eins von beiden.".into(),
        _ if eigenes => format!("Community RGB steuert deine {}-Geräte. Du kannst es deinstallieren.", p.hersteller),
        _ => format!("Nur entfernen, wenn Community RGB deine {}-Geräte in der Übersicht zeigt.", p.hersteller),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pawnio_nur_wo_es_gebraucht_wird() {
        let frage = |ids: &[&str], board| braucht_pawnio(Some(&ids.iter().map(|i| i.to_string()).collect::<Vec<_>>()), board);
        let usb = ["corsair-k70-lux-rgb", "asus-aura-argb-1872", "msi-rtx3080ti-gaming-x-trio"];
        assert_eq!(frage(&usb, "Dell Inc."), Bedarf::Nein);
        assert_eq!(frage(&usb, "ASUSTeK COMPUTER INC."), Bedarf::Vielleicht);
        assert_eq!(frage(&["corsair-vengeance-rgb-ddr4"], "Dell Inc."), Bedarf::Ja);
        assert_eq!(frage(&["asus-rog-strix-z370-e"], "ASUSTeK COMPUTER INC."), Bedarf::Ja);
        assert_eq!(braucht_pawnio(None, "Dell Inc."), Bedarf::Vielleicht);
    }

    #[test]
    fn rat_passt_zu_den_geraeten() {
        let p = |n: &str| PROGRAMME.iter().find(|p| p.name.contains(n)).unwrap();
        let eigene = ["Corsair".to_string()];
        assert!(rat(p("iCUE"), &eigene).contains("deinstallieren"));
        assert!(rat(p("Razer"), &eigene).starts_with("Nur entfernen, wenn"));
        assert!(rat(p(MCHOSE_HUB), &["MCHOSE".to_string()]).starts_with("Behalten"));
        // Nur offizielle Seiten und Windows-Einstellungen
        assert!(PROGRAMME.iter().all(|p| p.link.1.is_empty() || p.link.1.starts_with("https://") || p.link.1.starts_with("ms-settings:")));
        assert_eq!(suche().da.len(), PROGRAMME.len());
        // Alle Texte gibt es auch auf Englisch
        use gemeinsam::sprache::uebersetze;
        for t in PROGRAMME.iter().flat_map(|p| p.schritte.iter().copied().chain([p.warnung, p.link.0])).filter(|t| !t.is_empty()) {
            assert!(uebersetze(t).is_some(), "{t}");
        }
        for r in PROGRAMME.iter().flat_map(|p| [rat(p, &[]), rat(p, &[p.hersteller.to_string()])]) {
            assert!(uebersetze(&r).is_some(), "{r}");
        }
        use crate::ton::{SCHALTER, VORLAGEN};
        let ton = SCHALTER.iter().flat_map(|s| s.wahl.iter().flat_map(|w| w.1.iter().map(|l| l.0)).chain([s.titel, s.text])).chain(VORLAGEN.iter().map(|v| v.0));
        for t in ton {
            assert!(uebersetze(t).is_some(), "{t}");
        }
    }
}
