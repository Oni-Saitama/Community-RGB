//! Die Treiber. Jedes Gerät bekommt einen eigenen, meist schlafenden Faden, der es verbindet, bedient und bei Fehlern neu versucht.
pub mod altes_board;
mod asrock_board;
pub mod asus_aura;
mod corsair_maus;
mod corsair_neu;
mod corsair_ram;
mod corsair_tastatur;
mod einfach;
mod gigabyte_board;
mod headset;
mod karte;
pub mod lampen;
mod logitech;
mod mchose_headset;
mod msi_board;
mod msi_gpu;
mod ram;
mod ram_schutz;
mod razer;

use crate::kanal::Erg;
use crate::probe::Probe;
use crate::zentrale::Nachricht;
use gemeinsam::katalog::Eintrag;
use gemeinsam::modell::*;
use gemeinsam::rechner::Bild;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Ein verbundenes Gerät. Schlägt etwas fehl, wird es verworfen und neu verbunden.
pub trait Treiber: Send {
    /// Nach dem Verbinden und bei jeder Änderung, vor dem nächsten Bild.
    fn einstellen(&mut self, _w: &Wahl, _e: &Einstellungen) -> Erg<()> {
        Ok(())
    }
    fn zeige(&mut self, _b: &Bild) -> Erg<()> {
        Ok(())
    }
    /// Alle `pause`, wenn sonst nichts zu tun ist.
    fn puls(&mut self) -> Erg<()> {
        Ok(())
    }
    /// Der PC fährt herunter oder geht schlafen.
    fn schlafe(&mut self, e: &Einstellungen) -> Erg<()> {
        if e.alles_aus { self.zeige(&Bild::neu(&Licht::aus(), 0.0, 1.0)) } else { Ok(()) }
    }
    fn befehl(&mut self, _b: &Befehl) -> Erg<()> {
        Err("Das kann dieses Gerät nicht".into())
    }
    fn bildabstand(&self) -> Duration {
        Duration::from_millis(33)
    }
    fn pause(&self) -> Duration {
        Duration::from_secs(10)
    }
}

/// Neue Treiber hier eintragen.
fn oeffne(a: &Arc<Arbeiter>) -> Erg<Box<dyn Treiber>> {
    match a.eintrag.treiber.as_str() {
        "corsair-tastatur" => corsair_tastatur::oeffne(a),
        "corsair-maus" => corsair_maus::oeffne(a),
        "corsair-neu" => corsair_neu::oeffne(a),
        "einfach" => einfach::oeffne(a),
        "headset" => headset::oeffne(a),
        "logitech" => logitech::oeffne(a),
        "corsair-vengeance" => corsair_ram::oeffne(a),
        "asus-aura-chip" => asus_aura::oeffne_mainboard(a),
        "asus-aura-usb" => asus_aura::oeffne_strip(a),
        "asus-aura-board" => asus_aura::oeffne_board(a),
        "ram" => ram::oeffne(a),
        "altes-board" => altes_board::oeffne(a),
        "razer" => razer::oeffne(a),
        "lampen" => lampen::oeffne(a),
        "karte" => karte::oeffne(a),
        "msi-board" => msi_board::oeffne(a),
        "gigabyte-board" => gigabyte_board::oeffne(a),
        "asrock-board" => asrock_board::oeffne(a),
        "msi-gpu" => msi_gpu::oeffne(a),
        "mchose-headset" => mchose_headset::oeffne(a),
        t => Err(format!("Unbekannter Treiber {t}")),
    }
}

/// Prüft eine selbst dazugelegte Gerätedatei. Nur Treiber für USB-Geräte, bei denen das Protokoll zur Familie passt.
pub fn pruefe_eigenes(e: &Eintrag) -> Erg<()> {
    match e.treiber.as_str() {
        "einfach" => einfach::pruefe(e),
        "headset" if headset::gibt_es(&e.variante) => Ok(()),
        "logitech" => Ok(()),
        "corsair-neu" => Ok(()),
        "razer" if e.raster_passt() => Ok(()),
        "headset" | "razer" => Err("Die Angaben in der Gerätedatei passen nicht zum Treiber".into()),
        _ => Err("Diesen Treiber gibt es nicht für eigene Geräte".into()),
    }
}

/// HID-Tastennummern mit ihrer Lage, für Tastaturen, deren LEDs so nummeriert sind.
fn tastenlagen(e: &Eintrag) -> Vec<(u8, f64)> {
    let Some(k) = e.tasten.as_deref().and_then(gemeinsam::katalog::tasten) else { return vec![] };
    let mut l: Vec<_> = k.tasten.iter().map(|t| (t.led, k.lage(t))).collect();
    // US-Tastaturen haben 0x31 dort, wo europäische 0x32 haben
    l.extend(l.iter().find(|t| t.0 == 0x32).map(|t| (0x31, t.1)));
    l
}

struct Lage {
    e: Arc<Einstellungen>,
    /// Bildschirme sind aus
    ruhe: bool,
    neu: bool,
    schlaeft: bool,
    schlaf_fertig: bool,
    neu_verbinden: bool,
    geweckt: bool,
    ende: bool,
    befehle: Vec<Befehl>,
}

pub struct Arbeiter {
    pub eintrag: Eintrag,
    pub an: Sender<Nachricht>,
    info: Mutex<GeraetInfo>,
    lage: Mutex<Lage>,
    signal: Condvar,
    /// Zuletzt gewünschte Abtastrate
    hz: AtomicU32,
}

/// Alle Geräte rechnen mit derselben Uhr, damit Effekte zusammenpassen.
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

/// Ein abgestürzter Faden soll die anderen Geräte nicht mitreißen.
pub fn sperre<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Arbeiter {
    pub fn starte(eintrag: Eintrag, e: Arc<Einstellungen>, ruhe: bool, an: Sender<Nachricht>) -> Arc<Arbeiter> {
        let info = GeraetInfo { id: eintrag.id.clone(), name: eintrag.name.clone(), hersteller: eintrag.hersteller.clone(), art: eintrag.art, ungeprueft: !eintrag.geprueft, eigen: eintrag.eigen, heikel: eintrag.usb.is_none() || eintrag.art == Art::Mainboard, ..Default::default() };
        let lage = Lage { e, ruhe, neu: true, schlaeft: false, schlaf_fertig: false, neu_verbinden: false, geweckt: false, ende: false, befehle: vec![] };
        let a = Arc::new(Arbeiter { eintrag, an, info: Mutex::new(info), lage: Mutex::new(lage), signal: Condvar::new(), hz: AtomicU32::new(0) });
        let b = a.clone();
        let _ = std::thread::Builder::new().name(a.eintrag.id.clone()).stack_size(256 * 1024).spawn(move || b.lauf());
        a
    }

    pub fn info(&self) -> GeraetInfo {
        sperre(&self.info).clone()
    }
    /// Für die Treiber: ändert, was die Oberfläche anzeigt.
    pub fn melde(&self, f: impl FnOnce(&mut GeraetInfo)) {
        f(&mut sperre(&self.info));
    }

    /// Die neue Abtastrate, falls sie gesetzt werden soll. Das Gerät meldet sich danach neu am PC an:
    /// Jeder Wunsch wird nur einmal versucht, sonst liefe das bei einem Gerät, das ihn ablehnt, endlos.
    pub fn neue_hz(&self, wunsch: u32, jetzt: u32) -> bool {
        if wunsch == jetzt {
            self.hz.store(0, Ordering::Relaxed);
            return false;
        }
        wunsch != 0 && self.hz.swap(wunsch, Ordering::Relaxed) != wunsch
    }

    fn sage(&self, f: impl FnOnce(&mut Lage)) {
        f(&mut sperre(&self.lage));
        self.signal.notify_all();
    }
    pub fn setze(&self, e: Arc<Einstellungen>, ruhe: bool) {
        self.sage(|l| (l.e, l.ruhe, l.neu) = (e, ruhe, true));
    }
    pub fn befehl(&self, b: Befehl) {
        self.sage(|l| l.befehle.push(b));
    }
    /// Sofort nachsehen statt erst nach der Pause.
    pub fn wecke(&self) {
        self.sage(|l| l.geweckt = true);
    }
    /// Verwirft die Verbindung und baut sie neu auf, sobald das Gerät wieder da ist.
    pub fn verbinde_neu(&self) {
        self.sage(|l| l.neu_verbinden = true);
    }
    pub fn schlaf_beginnt(&self) {
        self.sage(|l| (l.schlaeft, l.schlaf_fertig) = (true, false));
    }
    pub fn warte_auf_schlaf(&self, bis: Instant) {
        let l = sperre(&self.lage);
        let _ = self.signal.wait_timeout_while(l, bis.saturating_duration_since(Instant::now()), |l| !l.schlaf_fertig && !l.ende);
    }
    pub fn schlaf_endet(&self) {
        self.sage(|l| (l.schlaeft, l.neu_verbinden) = (false, true));
    }
    pub fn beende(&self) {
        self.sage(|l| l.ende = true);
    }

    fn lauf(self: Arc<Self>) {
        let mut treiber: Option<Box<dyn Treiber>> = None;
        let (mut probe, mut gescheitert) = (Probe::neu(&self.eintrag.id), false);
        loop {
            // Auftrag abholen
            let (e, ruhe, neu, schlaeft, befehle) = {
                let mut l = sperre(&self.lage);
                l.geweckt = false;
                if l.ende {
                    break;
                }
                if std::mem::take(&mut l.neu_verbinden) {
                    treiber = None;
                    l.neu = true;
                }
                let neu = !l.schlaeft && std::mem::take(&mut l.neu);
                (l.e.clone(), l.ruhe, neu, l.schlaeft, std::mem::take(&mut l.befehle))
            };

            let id = &self.eintrag.id;
            let ergebnis = (|| {
                let frisch = treiber.is_none();
                if schlaeft {
                    if let Some(t) = &mut treiber {
                        let fertig = sperre(&self.lage).schlaf_fertig;
                        if !fertig {
                            t.schlafe(&e)?;
                        }
                    }
                    probe.beende();
                    return Ok(Duration::from_secs(3600));
                }
                // Ungeprüfte Geräte bekommen erst etwas geschickt, wenn der Nutzer das will
                let wartet = !self.eintrag.geprueft && !e.wahl(id).erlaubt;
                self.melde(|i| i.wartet = wartet);
                if wartet {
                    treiber = None;
                    probe.beende();
                    self.melde(|i| (i.verbunden, i.hinweis) = (false, None));
                    return Ok(Duration::from_secs(3600));
                }
                let ungeprueft = !self.eintrag.geprueft;
                // Ein abgestecktes Gerät wird alle zehn Sekunden gesucht, das soll nicht jedes Mal auf die Platte schreiben
                if ungeprueft && (neu || !befehle.is_empty() || frisch && !gescheitert) {
                    probe.beginne()?;
                }
                if frisch {
                    gescheitert = true;
                    treiber = Some(oeffne(&self)?);
                    gescheitert = false;
                    if ungeprueft {
                        probe.beginne()?;
                    }
                    self.melde(|i| (i.verbunden, i.hinweis) = (true, None));
                }
                let t = treiber.as_mut().unwrap();
                if neu || frisch {
                    t.einstellen(&e.wahl(id), &e)?;
                }
                let licht = if e.dunkel || ruhe && e.ruhe_helligkeit == 0 { Licht::aus() } else { e.licht(id) };
                let bewegt = licht.animiert() && self.info().kann.licht && !self.info().kann.im_chip;
                if neu || frisch || bewegt {
                    let dimmer = if ruhe { e.ruhe_helligkeit as f64 / 100.0 } else { 1.0 };
                    t.zeige(&Bild::neu(&licht, START.elapsed().as_secs_f64(), dimmer))?;
                } else {
                    t.puls()?;
                }
                for b in &befehle {
                    // Ein abgelehnter Befehl ist kein Grund, das Gerät neu zu verbinden
                    if let Err(f) = t.befehl(b) {
                        eprintln!("{id}: {f}");
                    }
                }
                Ok(if bewegt { t.bildabstand() } else { t.pause() })
            })();

            let warte = ergebnis.unwrap_or_else(|f: String| {
                // Abgesteckt, neu angemeldet oder belegt: gleich noch einmal versuchen
                let war = treiber.take().is_some();
                eprintln!("{id}: {f}");
                self.melde(|i| (i.verbunden, i.hinweis) = (false, Some(f)));
                Duration::from_secs(if war { 1 } else { 10 })
            });

            let warte = probe.rest().map_or(warte, |r| warte.min(r));
            let mut l = sperre(&self.lage);
            if l.schlaeft && !l.schlaf_fertig && schlaeft {
                l.schlaf_fertig = true;
                self.signal.notify_all();
            }
            let _ = self.signal.wait_timeout_while(l, warte, |l| {
                !(l.ende || l.geweckt || l.neu_verbinden || !l.befehle.is_empty() || l.neu && !l.schlaeft || l.schlaeft && !l.schlaf_fertig)
            });
        }
        drop(treiber);
        drop(probe);
        self.melde(|i| i.verbunden = false);
    }
}
