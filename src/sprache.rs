//! Übersetzt die deutschen Texte. Fenster (`@tr`) und Rust (`t`) benutzen dieselbe Datei: sprachen/en/LC_MESSAGES/community-rgb.po
use crate::modell::Sprache;
use std::collections::HashMap;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Globalization::GetUserDefaultUILanguage;

const PO: &str = include_str!("../sprachen/en/LC_MESSAGES/community-rgb.po");
static ENGLISCH: LazyLock<AtomicBool> = LazyLock::new(|| AtomicBool::new(!windows_deutsch()));
static TEXTE: LazyLock<HashMap<String, String>> = LazyLock::new(|| lies(PO));

fn windows_deutsch() -> bool {
    const DEUTSCH: u16 = 7;
    unsafe { GetUserDefaultUILanguage() & 0x3FF == DEUTSCH }
}

pub fn setze(s: Sprache) {
    ENGLISCH.store(match s { Sprache::Automatisch => !windows_deutsch(), Sprache::Deutsch => false, Sprache::Englisch => true }, Ordering::Relaxed);
}

pub fn englisch() -> bool {
    ENGLISCH.load(Ordering::Relaxed)
}

/// Der Text in der eingestellten Sprache. Fertige Sätze mit Zahlen passen auf Vorlagen wie "{} von {} Geräten verbunden".
pub fn t(text: &str) -> String {
    if englisch() { uebersetze(text).unwrap_or_else(|| text.into()) } else { text.into() }
}

pub fn uebersetze(text: &str) -> Option<String> {
    if let Some(e) = TEXTE.get(text) {
        return Some(e.clone());
    }
    TEXTE.iter().filter(|(d, _)| d.contains("{}")).filter_map(|(d, e)| Some((d.len(), e, werte(d, text)?))).max_by_key(|v| v.0).map(|(_, e, werte)| {
        let mut stuecke = e.split("{}");
        let anfang = stuecke.next().unwrap_or_default().to_string();
        stuecke.zip(werte).fold(anfang, |a, (s, w)| a + w + s)
    })
}

/// Was in `text` an den Stellen steht, an denen die Vorlage "{}" hat.
fn werte<'a>(vorlage: &str, text: &'a str) -> Option<Vec<&'a str>> {
    let mut stuecke = vorlage.split("{}").peekable();
    let mut rest = text.strip_prefix(stuecke.next()?)?;
    let mut werte = vec![];
    while let Some(s) = stuecke.next() {
        let i = if stuecke.peek().is_none() { rest.ends_with(s).then(|| rest.len() - s.len())? } else { rest.find(s)? };
        werte.push(&rest[..i]);
        rest = &rest[i + s.len()..];
    }
    Some(werte)
}

/// Nur was diese eine Datei braucht: msgid und msgstr, jeweils in einer Zeile.
fn lies(po: &str) -> HashMap<String, String> {
    let wert = |z: &str| serde_json::from_str::<String>(z).unwrap_or_default();
    let mut deutsch = String::new();
    po.lines().filter_map(|z| {
        if let Some(d) = z.strip_prefix("msgid ") {
            deutsch = wert(d);
            return None;
        }
        let e = wert(z.strip_prefix("msgstr ")?);
        (!deutsch.is_empty() && !e.is_empty()).then(|| (std::mem::take(&mut deutsch), e))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setzt_werte_ein() {
        assert_eq!(uebersetze("5 von 7 Geräten verbunden").as_deref(), Some("5 of 7 devices connected"));
        assert_eq!(uebersetze("Logitech G915 (am Kabel)").as_deref(), Some("Logitech G915 (wired)"));
        assert_eq!(uebersetze("gibt es nicht"), None);
    }

    /// Sammelt die Texte hinter `anfang` aus dem Quelltext.
    fn texte(datei: &str, anfang: &str) -> Vec<String> {
        let s = std::fs::read_to_string(datei).unwrap();
        s.match_indices(anfang).filter_map(|(i, _)| serde_json::Deserializer::from_str(&s[i + anfang.len() - 1..]).into_iter::<String>().next()?.ok()).collect()
    }

    #[test]
    fn alles_ist_uebersetzt() {
        let mut fehlt = vec![];
        for (datei, anfang) in [("ui/app.slint", "@tr(\""), ("ui/teile.slint", "@tr(\""), ("ui/theme.slint", "@tr(\""), ("src/bin/app/main.rs", " t(\""), ("src/bin/app/main.rs", "(t(\""), ("src/bin/app/beisteuern.rs", " t(\""), ("src/bin/app/beisteuern.rs", "(t(\""), ("src/bin/dienst/tray.rs", "t(\""), ("src/bin/dienst/einrichten.rs", "t(\"")] {
            fehlt.extend(texte(datei, anfang).into_iter().filter(|t| !TEXTE.contains_key(t)));
        }
        // Meldungen des Dienstes übersetzt erst das Fenster
        for d in std::fs::read_dir("src/bin/dienst/geraete").unwrap().flatten().map(|d| d.path()).chain(["src/bin/dienst/hid.rs", "src/bin/dienst/smbus.rs", "src/bin/dienst/zentrale.rs", "src/bin/dienst/probe.rs", "src/katalog.rs"].map(Into::into)) {
            for anfang in ["Err(\"", "ok_or(\"", "Err(format!(\"", "ok_or(format!(\""] {
                for t in texte(d.to_str().unwrap(), anfang) {
                    // {name} im Quelltext ist {} in der Übersetzung
                    let mut kurz = String::new();
                    let mut innen = false;
                    for c in t.chars() {
                        match c {
                            '{' => { innen = true; kurz.push_str("{}") }
                            '}' => innen = false,
                            _ if !innen => kurz.push(c),
                            _ => {}
                        }
                    }
                    if uebersetze(&kurz).is_none() {
                        fehlt.push(kurz);
                    }
                }
            }
        }
        for a in crate::modell::Effekt::ALLE {
            fehlt.extend(Some(a.name()).filter(|n| uebersetze(n).is_none()));
        }
        fehlt.sort();
        fehlt.dedup();
        assert!(fehlt.is_empty(), "Ohne Übersetzung:\n{}", fehlt.join("\n"));
    }
}
