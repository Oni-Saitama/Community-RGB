//! Hilft, ein unbekanntes Gerät hinzuzufügen: Bericht, Text für eine KI und eine Datei zum Weitergeben. Verschickt wird nie etwas.
use crate::{App, Fehlend, Fehlt, app, fuelle, installiert};
use gemeinsam::NAME;
use gemeinsam::katalog::{self, Eintrag};
use gemeinsam::leitung::frage;
use gemeinsam::modell::Anfrage;
use gemeinsam::sprache::{englisch, t};
use serde_json::{Value, json};
use slint::ComponentHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_Documents, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

const PROMPT: &str = include_str!("../../../assets/prompt.md");
/// Treiber, die eine selbst dazugelegte Gerätedatei benutzen darf, siehe `pruefe_eigenes` im Dienst
const TREIBER: [&str; 5] = ["einfach", "headset", "logitech", "corsair-neu", "razer"];

#[derive(Default)]
pub struct Bericht {
    alles: Value,
    /// USB-Geräte, die noch nicht geprüft sind
    usb: Vec<Value>,
    /// Dasselbe für fest eingebaute Teile, als Ids
    fest: Vec<String>,
}

/// Der Dienst weiß, was im PC steckt. Mit --geraete liest er nur und beendet sich gleich wieder.
pub fn suche(a: &App) {
    a.win.global::<crate::Api>().set_fehlt(Default::default());
    fuelle(&a.m.fehlende, vec![]);
    std::thread::spawn(|| {
        let exe = std::env::current_exe().unwrap_or_default().with_file_name(format!("{NAME}-Dienst.exe"));
        let aus = std::process::Command::new(exe).arg("--geraete").creation_flags(0x0800_0000 /* CREATE_NO_WINDOW */).output();
        let alles: Value = aus.ok().and_then(|a| serde_json::from_slice(&a.stdout).ok()).unwrap_or_default();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(a) = app() {
                zeige(&a, alles);
            }
        });
    });
}

fn text<'a>(v: &'a Value, feld: &str) -> &'a str {
    v[feld].as_str().unwrap_or_default()
}

fn eintrag<'a>(alle: &'a [Eintrag], g: &Value) -> Option<&'a Eintrag> {
    alle.iter().find(|e| e.usb.as_deref().is_some_and(|u| u.eq_ignore_ascii_case(text(g, "usb"))))
}

fn zeige(a: &App, alles: Value) {
    let bekannt = katalog::alle();
    let eintrag = |g: &Value| eintrag(&bekannt, g);
    let mut usb: Vec<Value> = alles["usb"].as_array().into_iter().flatten().filter(|g| eintrag(g).is_none_or(|e| !e.geprueft)).cloned().collect();
    usb.sort_by_key(|g| eintrag(g).is_some());
    let mut zeilen: Vec<Fehlend> = usb.iter().map(|g| Fehlend {
        name: match (eintrag(g), text(g, "name")) { (Some(e), _) => t(&e.name), (_, "") => t("USB-Gerät"), (_, n) => n.into() }.into(),
        text: t(&if eintrag(g).is_some() { format!("Schon eingebaut, nur noch ausprobieren (Kennung {})", text(g, "usb")) } else { format!("Noch nicht eingebaut (Kennung {})", text(g, "usb")) }).into(),
    }).collect();
    let teile: Vec<_> = a.a.borrow().iter().flat_map(|s| &s.geraete).filter(|g| g.ungeprueft && bekannt.iter().any(|e| e.id == g.id && e.usb.is_none())).cloned().collect();
    zeilen.extend(teile.iter().map(|g| Fehlend { name: t(&g.name).into(), text: t("Schon eingebaut, nur noch ausprobieren").into() }));
    zeilen.push(Fehlend { name: t("Grafikkarte, RAM oder Mainboard").into(), text: t("Steckt fest im PC und fehlt in dieser Liste").into() });
    fuelle(&a.m.fehlende, zeilen);
    a.bericht.replace(Bericht { alles, usb, fest: teile.into_iter().map(|g| g.id).collect() });
    waehle(a, 0);
}

pub fn waehle(a: &App, i: usize) {
    let (api, b) = (a.win.global::<crate::Api>(), a.bericht.borrow());
    let geraet = b.usb.get(i);
    api.set_fehlt_prompt(geraet.map(|g| prompt(g, if englisch() { "English" } else { "German" }, &t("Aus Zwischenablage einfügen"), &t("Ausprobieren"))).unwrap_or_default().into());
    let bekannt = match geraet { Some(g) => eintrag(&katalog::alle(), g).map(|e| e.id.clone()), None => b.fest.get(i - b.usb.len()).cloned() };
    api.set_fehlt(Fehlt { wahl: i as i32, intern: geraet.is_none(), bekannt: bekannt.unwrap_or_default().into(), ..Default::default() });
}

fn prompt(geraet: &Value, sprache: &str, einfuegen: &str, probieren: &str) -> String {
    let hersteller = text(geraet, "usb").split(':').next().unwrap_or_default();
    // Je Spielart des Protokolls reicht ein Beispiel
    let mut gleiche: Vec<Eintrag> = katalog::alle().into_iter().filter(|e| e.usb.as_deref().is_some_and(|u| u.starts_with(hersteller)) && TREIBER.contains(&e.treiber.as_str())).collect();
    gleiche.sort_by_key(|e| (e.treiber.clone(), e.variante.clone(), !e.geprueft));
    gleiche.dedup_by_key(|e| (e.treiber.clone(), e.variante.clone(), e.art as u8));
    let liste: Vec<String> = gleiche.iter().map(|e| {
        let mut z = json!({ "name": e.name, "art": e.art, "treiber": e.treiber, "usb": e.usb });
        for (feld, wert) in [("variante", Some(&e.variante)), ("teil", e.teil.as_ref()), ("nutzung", e.nutzung.as_ref()), ("tasten", e.tasten.as_ref())] {
            if let Some(w) = wert.filter(|w| !w.is_empty()) {
                z[feld] = w.as_str().into();
            }
        }
        for (feld, wert) in [("reihen", e.reihen), ("spalten", e.spalten), ("nummer", e.nummer), ("led", e.led)] {
            if wert != 0 {
                z[feld] = wert.into();
            }
        }
        format!("- `{z}`")
    }).collect();
    PROMPT.replace("{{LANGUAGE}}", sprache).replace("{{PASTE}}", einfuegen).replace("{{TRY}}", probieren)
        .replace("{{KNOWN}}", &if liste.is_empty() { "None. Use the variant \"frei\".".into() } else { liste.join("\n") })
        .replace("{{DEVICE}}", &format!("{geraet:#}"))
}

fn melde(a: &App, f: impl FnOnce(&mut Fehlt)) {
    let api = a.win.global::<crate::Api>();
    let mut stand = api.get_fehlt();
    f(&mut stand);
    api.set_fehlt(stand);
}

/// Der Dienst prüft die Datei und legt sie zu seinen Geräten.
pub fn fuege_ein(datei: String) {
    std::thread::spawn(move || {
        let ergebnis = katalog::lies_eigenes(&datei).and_then(|e| {
            let antwort = frage(&Anfrage::Dazulegen(datei)).map_err(|_| "Der Dienst antwortet nicht".to_string())?;
            antwort.fehler.map_or(Ok(e.id), Err)
        });
        let _ = slint::invoke_from_event_loop(move || {
            let Some(a) = app() else { return };
            melde(&a, |f| match ergebnis {
                Ok(id) => (f.gut, f.text, f.geraet) = (true, t("Passt! Das Gerät ist hinzugefügt.").into(), id.into()),
                Err(e) => (f.gut, f.text, f.geraet) = (false, t(&e).into(), Default::default()),
            });
            crate::aktualisiere();
        });
    });
}

/// Was in der Datei zum Weitergeben steht: nur das gewählte Gerät, bei Teilen am Mainboard nur deren Kennungen.
fn inhalt(b: &Bericht, i: usize, eigene: Option<Value>) -> (String, Value) {
    match b.usb.get(i) {
        Some(g) => (text(g, "usb").replace(':', "-"), json!({ "programm": b.alles["version"], "geraet": g, "geraetedatei": eigene })),
        None => {
            let mut teile = b.alles.clone();
            if let Some(o) = teile.as_object_mut() {
                o.remove("usb");
            }
            ("mainboard-ram-grafikkarte".into(), teile)
        }
    }
}

pub fn speichere(a: &App) {
    let b = a.bericht.borrow();
    let i = a.win.global::<crate::Api>().get_fehlt().wahl as usize;
    // Der Ordner gehört dem Dienst, lesen darf ihn jeder
    let eigene = b.usb.get(i).and_then(|g| {
        let datei = installiert().join("daten").join("geraete").join(format!("eigen-{}.json", text(g, "usb").replace(':', "-")));
        serde_json::Deserializer::from_str(&std::fs::read_to_string(datei).ok()?).into_iter::<Value>().next()?.ok()
    });
    let (name, daten) = inhalt(&b, i, eigene);
    let ergebnis = dokumente().ok_or("Der Ordner Dokumente fehlt".to_string()).and_then(|d| {
        let (ordner, datei) = (d.join("Community RGB"), d.join("Community RGB").join(format!("{name}.json")));
        std::fs::create_dir_all(&ordner).and_then(|_| std::fs::write(&datei, format!("{daten:#}"))).map_err(|f| f.to_string())?;
        let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", datei.display())).spawn();
        Ok(datei)
    });
    melde(a, |f| f.datei = match ergebnis {
        Ok(d) => t(&format!("Gespeichert unter {}", d.display())),
        Err(e) => t(&format!("Das hat nicht geklappt: {e}")),
    }.into());
}

fn dokumente() -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DEFAULT, None).ok()?;
        let text = p.to_string();
        CoTaskMemFree(Some(p.0 as _));
        Some(text.ok()?.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_und_datei_passen_zum_geraet() {
        let g = json!({ "usb": "1038:9999", "name": "Neue Maus", "teile": [] });
        let p = prompt(&g, "German", "Einfügen", "Ausprobieren");
        assert!(!p.contains("{{") && p.contains("Neue Maus") && p.contains("\"variante\":\"rival3\"") && !p.contains("Logitech G"), "{p}");
        // Das Beispiel im Text muss das Programm auch annehmen
        let beispiel = PROMPT.split("```json").nth(2).unwrap();
        assert_eq!(katalog::lies_eigenes(beispiel).unwrap().bild.len(), 2);
        let b = Bericht { alles: json!({ "mainboard": "X", "usb": [g.clone()] }), usb: vec![g], fest: vec![] };
        assert_eq!(inhalt(&b, 0, None).0, "1038-9999");
        assert_eq!(inhalt(&b, 1, None).1, json!({ "mainboard": "X" }));
    }
}
