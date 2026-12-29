//! Das Fenster. Es läuft nur, solange es offen ist, die Geräte steuert der Dienst.
#![windows_subsystem = "windows"]
mod aussehen;
mod beisteuern;
mod hilfe;
mod ton;

use aussehen::Aussehen;
use gemeinsam::katalog;
use gemeinsam::leitung::frage;
use gemeinsam::modell::*;
use gemeinsam::rechner::Bild;
use gemeinsam::sprache::{self, t};
use gemeinsam::{NAME, TITEL, VERSION};
use hilfe::{Bedarf, Fund, PROGRAMME};
use slint::winit_030::WinitWindowAccessor;
use slint::{Color, ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, Timer, TimerMode, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use ton::Ton;
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, SW_SHOWNORMAL, SetForegroundWindow, FindWindowW};
use windows::core::{HSTRING, PCWSTR, w};

slint::include_modules!();

/// Lichtpunkte in der Vorschau
const PUNKTE: usize = 24;
const PALETTE: [Rgb; 9] = [
    rgb(255, 0, 0), rgb(255, 90, 0), rgb(255, 200, 0), rgb(0, 255, 60), rgb(0, 255, 208), rgb(0, 0, 255), rgb(128, 0, 255), rgb(255, 0, 160), rgb(255, 255, 255),
];
const PAWNIO: &str = "https://github.com/namazso/PawnIO.Setup/releases/latest/download/PawnIO_setup.exe";

struct App {
    win: Hauptfenster,
    e: RefCell<Einstellungen>,
    a: RefCell<Option<Antwort>>,
    ebene: Cell<usize>,
    /// Eine Änderung wartet noch darauf, an den Dienst zu gehen
    senden: Timer,
    unterwegs: Cell<bool>,
    takte: [Timer; 2],
    start: Instant,
    tastatur: RefCell<Option<katalog::Tastatur>>,
    ton: RefCell<Option<(Ton, Option<Ton>)>>,
    fund: RefCell<Fund>,
    bericht: RefCell<beisteuern::Bericht>,
    offen: Cell<Option<usize>>,
    texte: RefCell<HashMap<Vec<String>, ModelRc<SharedString>>>,
    farben: Cell<Option<Aussehen>>,
    /// Feste Antwort statt Dienst, für Bildschirmfotos
    demo: bool,
    m: Modelle,
}

#[derive(Default)]
struct Modelle {
    geraete: Rc<VecModel<GeraetZeile>>,
    leisten: RefCell<Vec<Rc<VecModel<Color>>>>,
    leiste: Rc<VecModel<Color>>,
    tastenfarben: Rc<VecModel<Color>>,
    ebenen: Rc<VecModel<Ebene>>,
    effekte: Rc<VecModel<Effektkachel>>,
    dpi: Rc<VecModel<DpiZeile>>,
    anschluesse: Rc<VecModel<i32>>,
    eq: Rc<VecModel<i32>>,
    /// Klang, Raumklang, Mikrofon
    tonzeilen: [Rc<VecModel<Tonzeile>>; 3],
    treiber: Rc<VecModel<Treiberzeile>>,
    konflikte: Rc<VecModel<Konflikt>>,
    fehlende: Rc<VecModel<Fehlend>>,
}

thread_local!(static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) });

fn app() -> Option<Rc<App>> {
    APP.with_borrow(|a| a.clone())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let fotos = args.iter().position(|a| a == "--fotos").and_then(|i| args.get(i + 1)).map(PathBuf::from);
    let demo = args.iter().position(|a| a == "--demo").and_then(|i| args.get(i + 1)).and_then(|d| serde_json::from_slice::<Antwort>(&std::fs::read(d).ok()?).ok());
    if fotos.is_none() && demo.is_none() && nach_vorn() {
        return;
    }
    if let Err(e) = starte(demo, fotos) {
        let text = HSTRING::from(t(&format!("Das Fenster lässt sich nicht öffnen:\n\n{e}")));
        unsafe { windows::Win32::UI::WindowsAndMessaging::MessageBoxW(None, &text, &HSTRING::from(TITEL), Default::default()) };
    }
}

/// Ist das Fenster schon offen, reicht es, es nach vorn zu holen.
fn nach_vorn() -> bool {
    let Ok(h) = (unsafe { FindWindowW(w!("Window Class"), &HSTRING::from(TITEL)) }) else { return false };
    let _ = unsafe { SetForegroundWindow(h) };
    true
}

fn starte(demo: Option<Antwort>, fotos: Option<PathBuf>) -> Result<(), slint::PlatformError> {
    slint::BackendSelector::new().backend_name("winit".into()).renderer_name("software".into()).select()?;
    let win = Hauptfenster::new()?;
    let a = Rc::new(App {
        win, demo: demo.is_some(), start: Instant::now(), e: Default::default(), a: Default::default(), ebene: Default::default(), senden: Default::default(),
        unterwegs: Default::default(), takte: Default::default(), tastatur: Default::default(), ton: Default::default(), fund: Default::default(), bericht: Default::default(),
        offen: Default::default(), texte: Default::default(), farben: Default::default(), m: Default::default(),
    });
    APP.set(Some(a.clone()));
    a.verbinde_modelle();
    a.setze_sprache();
    verbinde_knoepfe(&a.win.global::<Api>());
    a.faerbe();
    if let Some(d) = demo {
        a.e.replace(d.einstellungen.clone().geprueft());
        a.a.replace(Some(d));
        a.setze_sprache();
    }
    a.zeichne();
    a.win.show()?;
    // Das Fenster selbst entsteht erst in der Ereignisschleife, vorher gibt es keine Titelleiste
    let _ = slint::spawn_local(async {
        if let Some(a) = app()
            && a.win.window().winit_window().await.is_ok()
        {
            a.faerbe();
        }
    });
    a.suche_programme();
    aktualisiere();
    a.takte[0].start(TimerMode::Repeated, Duration::from_secs(3), aktualisiere);
    a.takte[1].start(TimerMode::Repeated, Duration::from_millis(50), || {
        if let Some(a) = app().filter(|a| !a.hwnd().is_some_and(|h| unsafe { IsIconic(h) }.as_bool())) {
            a.male(false);
        }
    });
    if let Some(ordner) = fotos {
        fotografiere(ordner);
    }
    drop(a);
    slint::run_event_loop()?;
    APP.set(None);
    Ok(())
}

// ---------------------------------------------------------------- Verbindung zum Dienst

/// Fragt in einem eigenen Faden, damit das Fenster nie hängt.
fn sende(anfrage: Anfrage) {
    let Some(a) = app() else { return };
    if a.demo {
        return;
    }
    a.unterwegs.set(true);
    std::thread::spawn(move || {
        let antwort = frage(&anfrage).ok();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(a) = app() {
                a.unterwegs.set(false);
                a.empfange(antwort);
            }
        });
    });
}

fn aktualisiere() {
    if app().is_some_and(|a| !a.unterwegs.get() && !a.senden.running()) {
        sende(Anfrage::Status);
    }
}

impl App {
    fn api(&self) -> Api<'_> {
        self.win.global::<Api>()
    }

    fn empfange(&self, neu: Option<Antwort>) {
        let mut neue_sprache = false;
        if let Some(n) = &neu
            && !self.senden.running()
        {
            let mut e = self.e.borrow_mut();
            if self.a.borrow().is_none() {
                *e = n.einstellungen.clone();
                neue_sprache = true;
            } else {
                // Nur was sich auch ohne dieses Fenster ändert, sonst springen Regler beim Ziehen zurück
                e.dunkel = n.einstellungen.dunkel;
                for (id, w) in &n.einstellungen.geraete {
                    e.geraete.entry(id.clone()).or_default().stufe = w.stufe;
                }
            }
        }
        self.a.replace(neu);
        if neue_sprache {
            self.setze_sprache();
            // Eingebaute Teile kennt die Liste erst, wenn der Dienst antwortet
            if self.seite() == "beisteuern" {
                beisteuern::suche(self);
            }
        }
        self.faerbe();
        self.zeichne();
    }

    /// Zeigt eine Änderung sofort und schickt sie kurz darauf an den Dienst.
    fn geaendert(&self) {
        self.zeichne();
        if !self.senden.running() {
            self.senden.start(TimerMode::SingleShot, Duration::from_millis(70), || {
                if let Some(a) = app() {
                    let e = a.e.borrow().clone();
                    sende(Anfrage::Setzen(e));
                }
            });
        }
    }

    fn info(&self, id: &str) -> Option<GeraetInfo> {
        self.a.borrow().as_ref()?.geraete.iter().find(|g| g.id == id).cloned()
    }

    fn seite(&self) -> String {
        self.api().get_seite().into()
    }

    /// Ändert den Effekt, den der Nutzer gerade bearbeitet.
    fn licht(&self, f: impl FnOnce(&mut Licht)) {
        {
            let (mut e, seite) = (self.e.borrow_mut(), self.seite());
            let grund = if seite == "uebersicht" { &mut e.alle } else { &mut e.geraete.entry(seite).or_default().licht };
            match self.ebene.get() {
                0 => f(grund),
                n => _ = grund.ebenen.get_mut(n - 1).map(f),
            }
        }
        self.geaendert();
    }

    /// Die Effekte, die der Nutzer hier wählen kann.
    fn effekte(&self) -> Vec<Effekt> {
        let kann = self.info(&self.seite()).map(|g| g.kann.effekte).unwrap_or_default();
        // "Aus" ergibt als Ebene über einem anderen Effekt keinen Sinn
        Effekt::ALLE[(self.ebene.get() > 0) as usize..].iter().copied().filter(|e| kann.is_empty() || kann.contains(e)).collect()
    }

    fn wahl(&self, f: impl FnOnce(&mut Wahl)) {
        f(self.e.borrow_mut().geraete.entry(self.seite()).or_default());
        self.geaendert();
    }

    fn oeffne(&self, seite: &str) {
        self.api().set_seite(seite.into());
        self.ebene.set(0);
        if seite == "beisteuern" {
            beisteuern::suche(self);
        }
        let eintrag = katalog::finde(seite).unwrap_or_default();
        self.tastatur.replace(eintrag.tasten.as_deref().and_then(katalog::tasten));
        self.ton.replace(eintrag.ton.as_deref().and_then(|t| Some((Ton::finde(t, false)?, Ton::finde(t, true)))));
        self.setze_tasten();
        self.zeichne();
    }

    fn suche_programme(&self) {
        std::thread::spawn(|| {
            let fund = hilfe::suche();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(a) = app() {
                    a.fund.replace(fund);
                    a.zeichne();
                }
            });
        });
    }
}

// ---------------------------------------------------------------- Anzeige

fn farbe(c: Rgb) -> Color {
    Color::from_rgb_u8(c.r, c.g, c.b)
}

fn symbol(a: Art) -> &'static str {
    match a {
        Art::Tastatur => "\u{E765}",
        Art::Maus => "\u{E962}",
        Art::Mainboard => "\u{E950}",
        Art::Ram => "\u{E964}",
        Art::Grafikkarte => "\u{E7F4}",
        Art::Strip => "\u{E781}",
        Art::Headset => "\u{E7F6}",
        Art::Mauspad => "\u{E7FB}",
        Art::Zubehoer => "\u{E772}",
    }
}

/// Ändert nur, was sich wirklich geändert hat. Sonst verlieren Regler beim Ziehen die Maus.
fn fuelle<T: Clone + PartialEq + 'static>(m: &VecModel<T>, neu: Vec<T>) {
    if m.row_count() != neu.len() {
        return m.set_vec(neu);
    }
    for (i, n) in neu.into_iter().enumerate() {
        if m.row_data(i).as_ref() != Some(&n) {
            m.set_row_data(i, n);
        }
    }
}

/// Der kleine Farbstreifen, an dem man einen Effekt erkennt.
fn muster(effekt: Effekt, f: Rgb) -> Muster {
    const GRAU: Rgb = rgb(110, 116, 130);
    let l = Licht { effekt, farbe: f, tempo: if matches!(effekt, Effekt::Atmen | Effekt::Farbwechsel) { 100 } else { 50 }, ..Licht::default() };
    let [a, b, c, d, e, f, g, h, i] = std::array::from_fn(|i| {
        let x = i as f64 / 8.0;
        farbe(match effekt {
            Effekt::Aus => GRAU,
            Effekt::Blinken => if i / 2 % 2 == 0 { f } else { GRAU },
            Effekt::Atmen | Effekt::Farbwechsel => Bild::neu(&l, x, 1.0).farbe(0.0, 0),
            _ => Bild::neu(&l, if effekt == Effekt::Regenbogen { 0.0 } else { 1.7 }, 1.0).farbe(x * 0.98, i as u32),
        })
    });
    Muster { a, b, c, d, e, f, g, h, i }
}

fn farbkreis() -> Image {
    const N: u32 = 400;
    let mut b = SharedPixelBuffer::<Rgba8Pixel>::new(N, N);
    for (i, p) in b.make_mut_slice().iter_mut().enumerate() {
        let lage = |n: u32| (n as f64 + 0.5) / N as f64 * 2.0 - 1.0;
        let (x, y) = (lage(i as u32 % N), lage(i as u32 / N));
        let c = farbe_bei(x, y);
        // Weicher Rand, die Farben müssen dafür vormultipliziert sein
        let d = ((1.0 - x.hypot(y)) * N as f64 / 2.0 + 0.5).clamp(0.0, 1.0);
        let k = |v: u8| (v as f64 * d) as u8;
        *p = Rgba8Pixel { r: k(c.r), g: k(c.g), b: k(c.b), a: (255.0 * d) as u8 };
    }
    Image::from_rgba8_premultiplied(b)
}

/// Winkel = Farbton, Abstand von der Mitte = Kraft der Farbe.
fn farbe_bei(x: f64, y: f64) -> Rgb {
    let kraft = x.hypot(y).min(1.0);
    let (r, g, b) = gemeinsam::rechner::bunt(y.atan2(x) / std::f64::consts::TAU);
    let k = |v: f64| (255.0 + (v - 255.0) * kraft).round() as u8;
    rgb(k(r), k(g), k(b))
}

/// Die Umkehrung: wo eine Farbe auf dem Kreis liegt.
fn lage_von(c: Rgb) -> (f64, f64) {
    let [r, g, b] = [c.r, c.g, c.b].map(|v| v as f64);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    if max == min {
        return (0.0, 0.0);
    }
    let d = max - min;
    let ton = if max == r { (g - b) / d } else if max == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 } / 6.0 * std::f64::consts::TAU;
    (ton.cos() * d / max, ton.sin() * d / max)
}

impl App {
    fn hwnd(&self) -> Option<HWND> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        self.win.window().with_winit_window(|w| match w.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => Some(HWND(h.hwnd.get() as _)),
            _ => None,
        })?
    }

    fn faerbe(&self) {
        let mut c = Aussehen::aktuell();
        c.dunkel &= !(self.demo && std::env::args().any(|a| a == "--hell"));
        let t = self.win.global::<Theme>();
        t.set_dark(c.dunkel);
        t.set_accent(c.akzent);
        t.set_accent_hover(c.akzent_hover);
        t.set_accent_text(c.akzent_text);
        if let Some(h) = self.hwnd()
            && self.farben.replace(Some(c)) != Some(c)
        {
            c.titelleiste(h);
        }
    }

    /// Dieselbe Liste für dieselben Texte, sonst hielte Slint jede Zeile für geändert.
    fn texte(&self, t: impl IntoIterator<Item = impl Into<String>>) -> ModelRc<SharedString> {
        let t: Vec<String> = t.into_iter().map(Into::into).collect();
        self.texte.borrow_mut().entry(t).or_insert_with_key(|t| ModelRc::new(VecModel::from_iter(t.iter().map(SharedString::from)))).clone()
    }

    fn verbinde_modelle(&self) {
        let (api, m) = (self.api(), &self.m);
        api.set_geraete(m.geraete.clone().into());
        api.set_leiste(m.leiste.clone().into());
        api.set_tastenfarben(m.tastenfarben.clone().into());
        api.set_ebenen(m.ebenen.clone().into());
        api.set_effekte(m.effekte.clone().into());
        api.set_dpi(m.dpi.clone().into());
        api.set_anschluesse(m.anschluesse.clone().into());
        api.set_eq(m.eq.clone().into());
        api.set_klang_zeilen(m.tonzeilen[0].clone().into());
        api.set_raum_zeilen(m.tonzeilen[1].clone().into());
        api.set_mikro_zeilen(m.tonzeilen[2].clone().into());
        api.set_treiber(m.treiber.clone().into());
        api.set_konflikte(m.konflikte.clone().into());
        api.set_fehlende(m.fehlende.clone().into());
        api.set_baender(self.texte(ton::BAENDER));
        api.set_palette(ModelRc::new(VecModel::from_iter(PALETTE.map(farbe))));
        api.set_farbkreis(farbkreis());
        api.set_version(VERSION.into());
    }

    /// Stellt Fenster und eigene Texte um. Was `zeichne` setzt, kommt danach von selbst neu.
    fn setze_sprache(&self) {
        sprache::setze(self.e.borrow().sprache);
        // Die deutschen Texte stehen im Fenster selbst, dafür gibt es keine Übersetzung
        let _ = slint::select_bundled_translation(if sprache::englisch() { "en" } else { "" });
        let api = self.api();
        api.set_vorlagen(self.texte(ton::VORLAGEN.map(|v| t(v.0))));
        api.set_sprachen(self.texte([t("Automatisch"), "Deutsch".into(), "English".into()]));
        let alle = katalog::alle();
        let offen = alle.iter().filter(|e| !e.geprueft).count();
        let mut namen: Vec<String> = alle.into_iter().filter(|e| e.geprueft).map(|e| e.name).collect();
        namen.sort();
        api.set_kann_liste(t(&format!("An echter Hardware geprüft sind bisher: {}. Dazu kennt Community RGB {offen} weitere Geräte: Tastaturen, Mäuse, Headsets, RAM, Grafikkarten und Mainboards der großen Marken, dazu alle mit dem Windows-Standard „Dynamische Beleuchtung“. Die hat noch niemand bestätigt, deshalb fragt es dort vorher nach.", namen.join(", "))).into());
    }

    fn setze_tasten(&self) {
        let symbol = |c| c >= '\u{E000}';
        let t = self.tastatur.borrow();
        let bilder = t.iter().flat_map(|t| &t.tasten).map(|t| TasteBild {
            x: t.x, y: t.y, b: t.b, h: t.h, text: t.text.as_str().into(), klein: t.klein.as_str().into(), ecke: t.ecke,
            symbol: t.text.starts_with(symbol), klein_symbol: t.klein.starts_with(symbol),
        });
        self.api().set_tasten(ModelRc::new(VecModel::from_iter(bilder)));
    }

    fn licht_von(&self, id: &str) -> Licht {
        let e = self.e.borrow();
        if e.dunkel {
            return Licht::aus();
        }
        // Zeigt, was das Gerät wirklich macht, wenn es den eingestellten Effekt nicht kann
        let mut l = e.licht(id);
        if let Some(g) = self.info(id) {
            l.effekt = l.effekt.oder(&g.kann.effekte);
        }
        l
    }

    /// Malt die Vorschauen. Ohne `alles` nur, wo sich gerade etwas bewegt.
    fn male(&self, alles: bool) {
        let t = self.start.elapsed().as_secs_f64();
        let seite = self.seite();
        let leiste = |id: &str, m: &VecModel<Color>| {
            let l = self.licht_von(id);
            if alles || l.animiert() || m.row_count() == 0 {
                let b = Bild::neu(&l, t, 1.0);
                fuelle(m, (0..PUNKTE).map(|i| self.punkt(b.farbe(i as f64 / PUNKTE as f64, i as u32))).collect());
            }
        };
        if seite == "uebersicht" {
            for (g, m) in self.m.geraete.iter().zip(self.m.leisten.borrow().iter()).filter(|(g, _)| g.licht) {
                leiste(&g.id, m);
            }
        } else if let Some(k) = &*self.tastatur.borrow() {
            let l = self.licht_von(&seite);
            if alles || l.animiert() {
                let b = Bild::neu(&l, t, 1.0);
                fuelle(&self.m.tastenfarben, k.tasten.iter().map(|t| farbe(b.farbe(k.lage(t), t.led as u32))).collect());
            }
        } else if self.info(&seite).is_some() || katalog::finde(&seite).is_some() {
            leiste(&seite, &self.m.leiste);
        }
    }

    /// Dunkle Lichtpunkte bleiben als Punkt sichtbar.
    fn punkt(&self, c: Rgb) -> Color {
        let boden: u8 = 46;
        if c.r.max(c.g).max(c.b) < boden && self.win.global::<Theme>().get_dark() { farbe(rgb(c.r.max(boden), c.g.max(boden), c.b.max(boden + 8))) } else { farbe(c) }
    }

    fn zeichne(&self) {
        let (api, m) = (self.api(), &self.m);
        let e = self.e.borrow().clone();
        let a = self.a.borrow().clone();
        let seite = self.seite();
        let geraete = a.as_ref().map(|a| a.geraete.clone()).unwrap_or_default();
        let da = geraete.iter().filter(|g| g.verbunden).count();

        api.set_dienst(a.is_some());
        api.set_eingerichtet(installiert().join(format!("{NAME}-Dienst.exe")).exists());
        api.set_fuss(a.as_ref().map_or(t("Dienst läuft nicht"), |a| t(&format!("Dienst läuft, {:.0} MB RAM", a.ram_mb))).into());
        api.set_alle_da(da > 0 && geraete.iter().all(|g| g.verbunden || g.wartet));
        api.set_uebersicht_text(match (a.is_some(), geraete.len()) {
            (false, _) => t("Nicht verbunden").into(),
            (_, 0) => t("Kein bekanntes Gerät gefunden").into(),
            (_, n) => t(&format!("{da} von {n} Geräten verbunden")).into(),
        });
        api.set_allgemein(Allgemein {
            an: !e.dunkel, gemeinsam: e.gemeinsam, mainboard_aus: e.mainboard_aus, alles_aus: e.alles_aus, ruhe: e.ruhe, ruhe_hell: e.ruhe_helligkeit as i32, sprache: e.sprache as i32,
        });

        if m.leisten.borrow().len() != geraete.len() {
            m.leisten.replace(geraete.iter().map(|_| Default::default()).collect());
            let alle: Vec<ModelRc<Color>> = m.leisten.borrow().iter().map(|l| l.clone().into()).collect();
            api.set_leisten(ModelRc::new(VecModel::from(alle)));
        }
        // Zwei gleiche Arten im PC, zum Beispiel zwei Mäuse: dann hilft nur der Name
        let doppelt = |art| geraete.iter().filter(|g| g.art == art).count() > 1;
        fuelle(&m.geraete, geraete.iter().map(|g| GeraetZeile {
            id: g.id.as_str().into(),
            titel: t(if doppelt(g.art) { g.name.as_str() } else { g.art.titel() }).into(),
            name: t(&g.name).into(),
            symbol: symbol(g.art).into(),
            verbunden: g.verbunden,
            wartet: g.wartet,
            text: self.kurz(g).into(),
            licht: g.kann.licht || !g.verbunden && g.art != Art::Headset,
        }).collect());

        if seite == "uebersicht" {
            self.zeichne_licht(&e.alle);
        } else if let Some(g) = self.info(&seite) {
            self.zeichne_geraet(&g, &e);
        } else if seite == "hilfe" {
            self.zeichne_hilfe(&geraete);
        } else if let Some(k) = katalog::finde(&seite) {
            // Der Dienst ist weg, während die Seite offen ist
            api.set_geraet(GeraetBild { titel: t(k.art.titel()).into(), unter: t(&k.name).into(), ..Default::default() });
        }
        api.set_konflikte_gefunden(self.stoerer(&geraete).len() as i32);
        self.male(true);
    }

    fn kurz(&self, g: &GeraetInfo) -> String {
        if g.wartet {
            return t("Nicht geprüft");
        }
        if !g.verbunden {
            return t("Nicht verbunden");
        }
        if g.kann.akku {
            return match g.akku {
                _ if g.schlaeft => t("Ausgeschaltet"),
                _ if g.laedt => t("Lädt"),
                Some(p) => t(&format!("Akku {p} %")),
                None => t("Verbunden"),
            };
        }
        let l = self.licht_von(&g.id);
        std::iter::once(&l).chain(l.ebenen.iter().filter(|_| g.kann.ebenen)).map(|l| t(&l.effekt.name())).collect::<Vec<_>>().join(" + ")
    }

    fn zeichne_licht(&self, grund: &Licht) {
        let (api, m) = (self.api(), &self.m);
        let n = grund.ebenen.len();
        self.ebene.set(self.ebene.get().min(n));
        let gewaehlt = self.ebene.get();
        fuelle(&m.ebenen, (0..=n).rev().map(|i| {
            let l = if i == 0 { grund } else { &grund.ebenen[i - 1] };
            Ebene {
                name: t(&l.effekt.name()).into(),
                art: if i == 0 { t("Grundeffekt").into() } else { t(&format!("Deckkraft {} %", l.helligkeit)).into() },
                muster: muster(l.effekt, l.farbe), gewaehlt: i == gewaehlt, hoch: i > 0 && i < n, runter: i > 1, weg: i > 0,
            }
        }).collect());
        api.set_ebene_frei(n < MAX_EBENEN);
        let l = if gewaehlt == 0 { grund } else { &grund.ebenen[gewaehlt - 1] };
        let effekte = self.effekte();
        let aktiv = l.effekt.oder(&effekte);
        fuelle(&m.effekte, effekte.iter().map(|f| Effektkachel { name: t(&f.name()).into(), muster: muster(*f, l.farbe), gewaehlt: *f == aktiv }).collect());
        let (x, y) = lage_von(l.farbe);
        api.set_licht(LichtBild {
            bunt: aktiv.bunt(), bewegt: aktiv.animiert(), dunkel: aktiv == Effekt::Aus, ebene: gewaehlt > 0,
            hell: l.helligkeit as i32, tempo: l.tempo as i32, farbe: farbe(l.farbe), hex: String::from(l.farbe).into(), x: x as f32, y: y as f32,
        });
    }

    fn zeichne_geraet(&self, g: &GeraetInfo, e: &Einstellungen) {
        let (api, m, w) = (self.api(), &self.m, e.wahl(&g.id));
        let k = &g.kann;
        self.zeichne_licht(&w.licht);
        let ton = self.ton.borrow();
        let eq = ton.as_ref().is_some_and(|t| t.0.lies(ton::EQ_AN).is_some());
        let hinweis = if g.verbunden || g.wartet { String::new() } else { g.hinweis.clone().unwrap_or("Wird verbunden …".into()) };
        let hilfe = hinweis.contains("PawnIO");
        let hz = if w.hz != 0 { w.hz } else { g.hz };
        let (breite, hoehe) = self.tastatur.borrow().as_ref().map_or((1.0, 1.0), |t| (t.breite, t.hoehe));
        api.set_geraet(GeraetBild {
            id: g.id.as_str().into(),
            titel: t(g.art.titel()).into(),
            unter: t(&g.name).into(),
            verbunden: g.verbunden,
            hilfe,
            ungeprueft: g.ungeprueft, wartet: g.wartet, heikel: g.heikel, eigen: g.eigen, abgestuerzt: w.abgestuerzt,
            hinweis: t(&hinweis).into(),
            licht: k.licht, ebenen: k.ebenen, im_chip: k.im_chip, speichern: k.speichern, pc_aus: k.pc_aus,
            tastatur: self.tastatur.borrow().is_some(), breite, hoehe,
            hz_texte: self.texte(k.hz.iter().map(|h| h.to_string())),
            hz: k.hz.iter().position(|h| *h == hz).map_or(-1, |i| i as i32),
            hz_schnell: k.hz.iter().any(|h| *h > 1000),
            dpi: k.dpi, akku: k.akku, schlaeft: g.schlaeft, laedt: g.laedt, prozent: g.akku.unwrap_or(0) as i32,
            klang_texte: self.texte(k.klang.iter().map(|k| t(k))),
            klang: g.klang.map_or(-1, |n| n as i32),
            // shortcut: Erklärungen nur für die drei Modi der MCHOSE-Headsets, bei mehr Modellen gehören sie in den Katalog
            klang_text: t(["Hebt Schüsse und Schritte hervor. Gut für schnelle Shooter.", "Hebt die Umgebungsgeräusche hervor. Gut für große Schlachten.", "Ausgewogen und detailreich. Gut für Musik."]
                .get(g.klang.map_or(9, usize::from)).copied().unwrap_or_default()).into(),
            ton: ton.is_some(), eq,
        });
        let aktiv = w.stufe.or_else(|| w.dpi.iter().position(|d| *d == g.dpi));
        fuelle(&m.dpi, if k.dpi { w.dpi.iter().enumerate().map(|(i, d)| DpiZeile { wert: *d as i32, aktiv: Some(i) == aktiv }).collect() } else { vec![] });
        fuelle(&m.anschluesse, (0..k.anschluesse).map(|i| w.leds.get(i).copied().unwrap_or(0) as i32).collect());
        if let Some((k, mikro)) = &*ton {
            self.zeichne_ton(k, mikro.as_ref(), eq);
        }
    }

    fn zeichne_ton(&self, k: &Ton, mikro: Option<&Ton>, eq: bool) {
        let baender: Vec<i32> = if eq { (0..10).map(|i| k.lies(ton::eq_band(i)).unwrap_or(0).clamp(-12, 12)).collect() } else { vec![] };
        self.api().set_ton(Tonwerte {
            hoerer: k.lautstaerke(), mikro: mikro.map_or(0, Ton::lautstaerke), hat_mikro: mikro.is_some(), stumm: mikro.is_some_and(Ton::stumm),
            standard: k.ist_standard() && mikro.is_none_or(Ton::ist_standard), eq_an: k.lies(ton::EQ_AN) == Some(1),
            vorlage: ton::VORLAGEN.iter().position(|v| v.1[..] == baender[..]).map_or(-1, |i| i as i32),
        });
        fuelle(&self.m.eq, baender);
        for (karte, m) in (0..).zip(&self.m.tonzeilen) { fuelle(m, (0..).zip(ton::SCHALTER).filter(|(_, s)| s.karte == karte).map(|(nr, s)| {
            let geraet = if s.karte == 2 { mikro } else { Some(k) };
            let lies = |w| geraet.and_then(|g| g.lies(w));
            let wahl = |nr: usize| s.wahl.get(nr).map_or((ModelRc::default(), -1), |(w, liste)| {
                let wert = lies(*w).unwrap_or(0);
                (self.texte(liste.iter().map(|l| t(l.0))), liste.iter().position(|l| l.1 == wert).map_or(-1, |i| i as i32))
            });
            let ((texte, wahl1), (texte2, wahl2)) = (wahl(0), wahl(1));
            Tonzeile {
                nr, titel: t(s.titel).into(), text: t(s.text).into(), an: lies(s.an) == Some(1),
                staerke: s.staerke.and_then(lies).unwrap_or(1).clamp(1, 10), bis: if s.staerke.is_some() { 10 } else { 0 }, texte, wahl: wahl1, texte2, wahl2,
            }
        }).collect()) }
    }

    /// Gefundene Programme, die wirklich stören: Sie steuern dieselben Geräte wie Community RGB.
    fn stoerer(&self, geraete: &[GeraetInfo]) -> Vec<usize> {
        let f = self.fund.borrow();
        (0..f.da.len()).filter(|i| {
            let p = &PROGRAMME[*i];
            f.da[*i] && !p.nebenbei && (p.hersteller.is_empty() || geraete.iter().any(|g| g.hersteller.eq_ignore_ascii_case(p.hersteller)))
        }).collect()
    }

    fn zeichne_hilfe(&self, geraete: &[GeraetInfo]) {
        let f = self.fund.borrow();
        let eigene: Vec<String> = geraete.iter().map(|g| g.hersteller.clone()).collect();
        let mchose = PROGRAMME.iter().position(|p| p.name == hilfe::MCHOSE_HUB).is_some_and(|i| f.da.get(i) == Some(&true));
        let zeile = |name: &str, wozu: &str, version: Option<String>, knopf: &str, link: &str| Treiberzeile {
            noetig: true,
            name: t(name).into(), wozu: t(wozu).into(), gut: version.is_some(), knopf: t(knopf).into(), link: t(link).into(),
            stand: version.map_or(t("Fehlt"), |v| t(&format!("Installiert {v}")).trim_end().to_string()).into(),
        };
        let mut pawnio = zeile("PawnIO", "Kleiner signierter Treiber für den Zugriff auf Mainboard und RAM. Für Tastatur, Maus und Grafikkarte nicht nötig.", f.pawnio.clone(), "Herunterladen", PAWNIO);
        if !pawnio.gut {
            let ids: Vec<String> = geraete.iter().map(|g| g.id.clone()).collect();
            match hilfe::braucht_pawnio(self.a.borrow().is_some().then_some(&ids[..]), &f.board) {
                Bedarf::Ja => {}
                Bedarf::Vielleicht => (pawnio.noetig, pawnio.stand, pawnio.wozu) = (false, t("Vielleicht nötig").into(), t("Kleiner signierter Treiber. Erst damit kann Community RGB nachsehen, ob sich dein Mainboard steuern lässt.").into()),
                Bedarf::Nein => (pawnio.noetig, pawnio.stand) = (false, t("Nicht nötig").into()),
            }
        }
        let mut treiber = vec![pawnio];
        let karte = |ven: &str| f.karten.iter().any(|k| k.contains(ven));
        if karte("VEN_10DE") {
            treiber.push(zeile("NVIDIA-Grafiktreiber", "Nötig für die Beleuchtung der Grafikkarte.", f.nvidia.clone(), "Zur Download-Seite", "https://www.nvidia.com/de-de/drivers/"));
        }
        if karte("VEN_1002") {
            treiber.push(zeile("AMD-Grafiktreiber", "Nötig für die Beleuchtung der Grafikkarte.", f.amd.clone(), "Zur Download-Seite", "https://www.amd.com/de/support/download/drivers.html"));
        }
        if eigene.iter().any(|h| h == "MCHOSE") {
            treiber.push(zeile("MCHOSE HUB", "Bringt den Klangtreiber für Equalizer, Raumklang und Mikrofon mit. Danach muss es nicht mehr laufen.", mchose.then(String::new), "Zur Download-Seite", "https://www.mchose.store/pages/mchose-hub"));
        }
        fuelle(&self.m.treiber, treiber);
        fuelle(&self.m.konflikte, self.reihenfolge().into_iter().map(|i| {
            let (p, gefunden) = (&PROGRAMME[i], f.da.get(i) == Some(&true));
            Konflikt {
                name: t(p.name).into(), gefunden, stand: t(if gefunden { "Gefunden" } else { "Nicht gefunden" }).into(), rat: t(&if gefunden { hilfe::rat(p, &eigene) } else { "Anleitung ansehen".into() }).into(), warnung: t(p.warnung).into(),
                schritte: p.schritte.iter().enumerate().map(|(n, s)| format!("{}.  {}", n + 1, t(s))).collect::<Vec<_>>().join("\n").into(),
                knopf: t(p.link.0).into(), link: p.link.1.into(), offen: self.offen.get() == Some(i),
                apps: p.schritte.iter().any(|s| s.contains("Installierte Apps")),
            }
        }).collect());
    }

    /// Gefundene Programme zuerst.
    fn reihenfolge(&self) -> Vec<usize> {
        let f = self.fund.borrow();
        let mut r: Vec<usize> = (0..PROGRAMME.len()).collect();
        r.sort_by_key(|i| f.da.get(*i) != Some(&true));
        r
    }
}


// ---------------------------------------------------------------- Bedienung

fn verbinde_knoepfe(api: &Api) {
    api.set_formular(concat!(env!("CARGO_PKG_REPOSITORY"), "/issues/new?template=device.yml").into());
    /// Ruft `$f` mit der App auf, solange es sie gibt.
    macro_rules! bei {
        ($name:ident, |$a:ident $(, $p:ident)*| $f:expr) => {
            api.$name(move |$($p),*| { if let Some($a) = app() { let _ = $f; } })
        };
    }
    bei!(on_oeffne, |a, seite| a.oeffne(&seite));
    bei!(on_schalter, |a, was, an| {
        {
            let mut e = a.e.borrow_mut();
            match was.as_str() {
                "an" => e.dunkel = !an,
                "gemeinsam" => e.gemeinsam = an,
                "mainboard-aus" => e.mainboard_aus = an,
                "alles-aus" => e.alles_aus = an,
                "ruhe" => e.ruhe = an,
                _ => {}
            }
        }
        a.geaendert()
    });
    bei!(on_ruhe_hell, |a, v| { a.e.borrow_mut().ruhe_helligkeit = v as u8; a.geaendert() });
    bei!(on_sprache, |a, i| {
        a.e.borrow_mut().sprache = [Sprache::Automatisch, Sprache::Deutsch, Sprache::Englisch][i.clamp(0, 2) as usize];
        a.setze_sprache();
        a.geaendert()
    });
    bei!(on_effekt, |a, i| a.effekte().get(i as usize).map(|e| a.licht(|l| l.effekt = *e)));
    bei!(on_hell, |a, v| a.licht(|l| l.helligkeit = v as u8));
    bei!(on_tempo, |a, v| a.licht(|l| l.tempo = v as u8));
    bei!(on_kreis, |a, x, y| a.licht(|l| l.farbe = farbe_bei(x as f64, y as f64)));
    bei!(on_farbe, |a, c| a.licht(|l| l.farbe = rgb(c.red(), c.green(), c.blue())));
    bei!(on_hex, |a, t| if let Ok(c) = Rgb::try_from(t.to_string()) { a.licht(|l| l.farbe = c) });
    bei!(on_ebene, |a, was, zeile| {
        a.e.borrow_mut().geraete.entry(a.seite()).or_default();
        a.wahl(|w| {
            let e = &mut w.licht.ebenen;
            // Die Liste zeigt die oberste Ebene zuerst, 0 ist der Grundeffekt
            let n = e.len().saturating_sub(zeile as usize);
            let danach = match was.as_str() {
                "neu" if e.len() < MAX_EBENEN => {
                    let farbe = if w.licht.farbe == rgb(255, 0, 0) { rgb(0, 0, 255) } else { rgb(255, 0, 0) };
                    e.push(Licht { effekt: Effekt::Welle, farbe, ..Licht::default() });
                    e.len()
                }
                "hoch" if n > 0 && n < e.len() => { e.swap(n - 1, n); n + 1 }
                "runter" if n > 1 => { e.swap(n - 1, n - 2); n - 1 }
                "weg" if n > 0 => { e.remove(n - 1); n - 1 }
                _ => n,
            };
            if let Some(a) = app() {
                a.ebene.set(danach);
            }
        })
    });
    bei!(on_speichern, |a| sende(Anfrage::Befehl(a.seite(), Befehl::Speichern)));
    bei!(on_klang, |a, n| sende(Anfrage::Befehl(a.seite(), Befehl::Klang(n as u8))));
    bei!(on_hz, |a, i| if let Some(hz) = a.info(&a.seite()).and_then(|g| g.kann.hz.get(i as usize).copied()) { a.wahl(|w| w.hz = hz) });
    bei!(on_dpi_aktion, |a, was, i, wert| a.wahl(|w| {
        let i = i as usize;
        match was.as_str() {
            "waehle" => w.stufe = Some(i),
            "wert" if i < w.dpi.len() => w.dpi[i] = (wert as u32 / 50 * 50).clamp(100, 18000),
            "weg" if i < w.dpi.len() && w.dpi.len() > 1 => {
                w.dpi.remove(i);
                w.stufe = w.stufe.map(|s| if s >= i { s.saturating_sub(1) } else { s });
            }
            "neu" if w.dpi.len() < 6 => { let d = w.dpi.last().map_or(800, |d| (d * 2).min(18000)); w.dpi.push(d) }
            _ => {}
        }
    }));
    bei!(on_erlaube, |a, ja| a.wahl(|w| (w.erlaubt, w.abgestuerzt) = (ja, false)));
    bei!(on_anschluss, |a, i, n| a.wahl(|w| {
        w.leds.resize(w.leds.len().max(i as usize + 1), 0);
        w.leds[i as usize] = n as u32;
    }));
    bei!(on_ton_aktion, |a, was, v| {
        if let Some((k, m)) = &*a.ton.borrow() {
            match was.as_str() {
                "hoerer" => k.setze_lautstaerke(v),
                "mikro" => _ = m.as_ref().map(|m| m.setze_lautstaerke(v)),
                "stumm" => _ = m.as_ref().map(|m| m.setze_stumm(v != 0)),
                "standard" => { k.werde_standard(); m.iter().for_each(Ton::werde_standard) }
                "eq" => k.setze(ton::EQ_AN, v),
                "vorlage" => {
                    (0..).zip(ton::VORLAGEN[v as usize].1).for_each(|(i, w)| k.setze(ton::eq_band(i), w));
                    k.setze(ton::EQ_AN, 1);
                }
                "zurueck" => k.setze_zurueck(),
                _ => {}
            }
        }
        a.zeichne()
    });
    bei!(on_band, |a, i, v| {
        if let Some((k, _)) = &*a.ton.borrow() {
            k.setze(ton::eq_band(i as u32), v);
            k.setze(ton::EQ_AN, 1);
        }
        a.zeichne()
    });
    /// Schreibt eine Zeile der Klangkarten ins passende Gerät.
    fn klang(a: &App, i: i32, f: impl FnOnce(&Ton, &ton::Schalter)) {
        let s = &ton::SCHALTER[i as usize];
        if let Some((k, m)) = &*a.ton.borrow()
            && let Some(t) = if s.karte == 2 { m.as_ref() } else { Some(k) }
        {
            f(t, s);
        }
        a.zeichne();
    }
    bei!(on_ton_schalter, |a, i, an| klang(&a, i, |t, s| t.setze(s.an, an as i32)));
    bei!(on_ton_staerke, |a, i, v| klang(&a, i, |t, s| _ = s.staerke.map(|w| t.setze(w, v))));
    bei!(on_ton_wahl, |a, i, nr, v| klang(&a, i, |t, s| { let (w, liste) = s.wahl[nr as usize]; t.setze(w, liste[v as usize].1) }));
    bei!(on_konflikt, |a, i| {
        let nr = a.reihenfolge().get(i as usize).copied();
        a.offen.set(if a.offen.get() == nr { None } else { nr });
        a.zeichne()
    });
    bei!(on_fehlt_suchen, |a| beisteuern::suche(&a));
    api.on_fehlt_waehle(|i| if let Some(a) = app() { beisteuern::waehle(&a, i as usize) });
    api.on_fehlt_einfuegen(|t| beisteuern::fuege_ein(t.into()));
    api.on_fehlt_speichern(|| if let Some(a) = app() { beisteuern::speichere(&a) });
    bei!(on_geraet_weg, |a| { sende(Anfrage::Wegnehmen(a.seite())); a.oeffne("uebersicht") });
    bei!(on_neu_suchen, |a| a.suche_programme());
    api.on_link(|l| {
        // Nur Webseiten und Windows-Einstellungen, nie Programme
        if l.starts_with("https://") || l.starts_with("ms-settings:") {
            unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(l.as_str()), None, None, SW_SHOWNORMAL) };
        }
    });
    api.on_einrichten(richte_ein);
}

/// Hierhin kopiert die Einrichtung das Programm.
fn installiert() -> PathBuf {
    Path::new(&std::env::var_os("ProgramFiles").unwrap_or_default()).join(TITEL)
}

/// Startet die Einrichtung mit Adminrechten, Windows fragt vorher nach.
fn richte_ein() {
    let Some(a) = app() else { return };
    a.api().set_beschaeftigt(true);
    std::thread::spawn(|| {
        let eigener = std::env::current_exe().unwrap_or_default();
        let dienst = |ordner: &Path| ordner.join(format!("{NAME}-Dienst.exe"));
        let datei = HSTRING::from(dienst(eigener.parent().unwrap_or(&eigener)).as_path());
        let mut i = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_NOCLOSEPROCESS, lpVerb: w!("runas"), lpFile: PCWSTR(datei.as_ptr()), lpParameters: w!("--einrichten"), nShow: SW_SHOWNORMAL.0, ..Default::default()
        };
        let mut code = 1;
        unsafe {
            if ShellExecuteExW(&mut i).is_ok() && !i.hProcess.is_invalid() {
                WaitForSingleObject(i.hProcess, INFINITE);
                let _ = GetExitCodeProcess(i.hProcess, &mut code);
                let _ = CloseHandle(i.hProcess);
            }
        }
        let ziel = installiert();
        if code == 0 {
            // Das Symbol neben der Uhr, ohne Adminrechte
            let _ = std::process::Command::new(dienst(&ziel)).arg("--tray").creation_flags(0x8 /* DETACHED_PROCESS */).spawn();
        }
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(a) = app() {
                a.api().set_beschaeftigt(false);
            }
            aktualisiere();
        });
    });
}

// ---------------------------------------------------------------- Bildschirmfotos aller Seiten, zum Prüfen

fn fotografiere(ordner: PathBuf) {
    let _ = std::fs::create_dir_all(&ordner);
    let Some(a) = app() else { return };
    a.win.window().set_size(slint::LogicalSize::new(1220.0, 1500.0));
    Timer::single_shot(Duration::from_millis(1500), move || {
        let Some(a) = app() else { return };
        let mut seiten: Vec<String> = a.m.geraete.iter().map(|g| g.id.to_string()).collect();
        seiten.extend(["uebersicht", "einstellungen", "hilfe", "beisteuern"].map(String::from));
        foto(ordner, seiten);
    });
}

fn foto(ordner: PathBuf, mut seiten: Vec<String>) {
    let Some(a) = app() else { return };
    let Some(seite) = seiten.pop() else {
        let _ = slint::quit_event_loop();
        return;
    };
    a.offen.set(PROGRAMME.iter().position(|p| p.name.contains("Armoury")));
    a.oeffne(&seite);
    // Die Liste der fehlenden Geräte kommt erst aus dem Dienst-Programm
    Timer::single_shot(Duration::from_millis(if seite == "beisteuern" { 3000 } else { 250 }), move || {
        if let Ok(b) = a.win.window().take_snapshot() {
            // PPM, weil es ohne zusätzliche Bibliothek geht
            let mut d = format!("P6 {} {} 255\n", b.width(), b.height()).into_bytes();
            b.as_slice().iter().for_each(|p| d.extend([p.r, p.g, p.b]));
            let _ = std::fs::write(ordner.join(format!("{seite}.ppm")), d);
        }
        foto(ordner, seiten);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn farbkreis_und_zurueck() {
        for c in PALETTE.into_iter().filter(|c| c.r.max(c.g).max(c.b) == 255) {
            let (x, y) = lage_von(c);
            let d = farbe_bei(x, y);
            assert!([(c.r, d.r), (c.g, d.g), (c.b, d.b)].iter().all(|(a, b)| a.abs_diff(*b) <= 1), "{c:?} wird {d:?}");
        }
    }
}
