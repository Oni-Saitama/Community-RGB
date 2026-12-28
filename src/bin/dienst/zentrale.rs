//! Findet die Geräte, hält die Einstellungen, verteilt sie und beantwortet Anfragen der Oberfläche.
use crate::geraete::{Arbeiter, altes_board, asus_aura, lampen, pruefe_eigenes, sperre};
use crate::kanal::{Erg, Kanal, OHNE_ENDE};
use crate::{amd, hid, nvidia, probe, system};
use gemeinsam::katalog;
use gemeinsam::leitung;
use gemeinsam::modell::*;
use std::ffi::c_void;
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Foundation::{ERROR_PIPE_CONNECTED, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::*;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::core::HSTRING;

pub enum Nachricht {
    /// Ein USB-Gerät kam dazu oder verschwand
    Suche,
    /// Die DPI-Taste an dieser Maus wurde gedrückt
    NaechsteStufe(String),
    Speichere,
    Ende(Sender<()>),
}

/// Liegt neben dem Programm. Dort dürfen nur Administratoren schreiben, denn der Dienst hat volle Rechte.
pub fn daten_ordner() -> PathBuf {
    crate::programmordner().join("daten")
}

fn eigene_ordner() -> PathBuf {
    daten_ordner().join("geraete")
}

/// Selbst dazugelegte Geräte. Eine kaputte Datei kostet nur dieses eine Gerät.
fn lade_eigene() {
    let dateien = std::fs::read_dir(eigene_ordner()).into_iter().flatten().flatten().map(|d| d.path()).filter(|p| p.extension().is_some_and(|e| e == "json"));
    katalog::setze_eigene(dateien.filter_map(|p| katalog::lies_eigenes(&std::fs::read_to_string(p).ok()?).ok()).filter(|e| pruefe_eigenes(e).is_ok()).collect());
}

fn datei() -> PathBuf {
    daten_ordner().join("einstellungen.json")
}

struct Stand {
    e: Arc<Einstellungen>,
    ruhe: bool,
    arbeiter: Vec<Arc<Arbeiter>>,
}

pub struct Zentrale {
    /// Tests laufen ohne Geräte, sonst nähmen sie dem installierten Dienst die echten weg
    mit_geraeten: bool,
    stand: Mutex<Stand>,
    an: Sender<Nachricht>,
}

impl Zentrale {
    pub fn starte() -> Arc<Zentrale> {
        let z = Zentrale::neu(leitung::pfad(), true);
        z.suche(true);
        horche_auf_geraete(&z.an);
        z
    }

    fn neu(pfad: String, mit_geraeten: bool) -> Arc<Zentrale> {
        let _ = std::fs::create_dir_all(eigene_ordner());
        lade_eigene();
        let (an, post) = channel();
        let z = Arc::new(Zentrale { mit_geraeten, stand: Mutex::new(Stand { e: Arc::new(nach_absturz(lade())), ruhe: false, arbeiter: vec![] }), an });
        for (name, f) in [("Post", Box::new({ let z = z.clone(); move || z.lies_post(post) }) as Box<dyn FnOnce() + Send>), ("Leitung", Box::new({ let z = z.clone(); move || z.bediene(&pfad) }))] {
            let _ = std::thread::Builder::new().name(name.into()).stack_size(256 * 1024).spawn(f);
        }
        z
    }

    fn lege_dazu(&self, text: &str) -> Erg<()> {
        let e = katalog::lies_eigenes(text)?;
        pruefe_eigenes(&e)?;
        let von = text.find('{').unwrap_or(0);
        let datei = eigene_ordner().join(format!("{}.json", e.id));
        if !datei.exists() && std::fs::read_dir(eigene_ordner()).map_or(0, |d| d.count()) >= 50 {
            return Err("Es sind schon zu viele eigene Geräte gespeichert".into());
        }
        std::fs::write(datei, &text[von..]).map_err(|f| f.to_string())?;
        self.tausche(e.usb.as_deref().unwrap_or_default(), &e.id);
        Ok(())
    }

    fn nimm_weg(&self, id: &str) -> Erg<()> {
        // Der Name kommt von außen: nur löschen, was wirklich ein eigenes Gerät ist
        let e = katalog::finde(id).filter(|e| e.eigen).ok_or("Das ist kein selbst hinzugefügtes Gerät")?;
        std::fs::remove_file(eigene_ordner().join(format!("{}.json", e.id))).map_err(|f| f.to_string())?;
        self.tausche(e.usb.as_deref().unwrap_or_default(), id);
        Ok(())
    }

    /// Verwirft alles, was für diese USB-Kennung läuft, und sucht neu. Eine neue Datei muss der Nutzer neu erlauben.
    fn tausche(&self, usb: &str, id: &str) {
        lade_eigene();
        {
            let mut s = sperre(&self.stand);
            s.arbeiter.retain(|a| {
                let weg = a.eintrag.usb.as_deref() == Some(usb);
                if weg {
                    a.beende();
                }
                !weg
            });
            let mut e = (*s.e).clone();
            if e.geraete.get_mut(id).is_some_and(|w| std::mem::take(&mut w.erlaubt) | std::mem::take(&mut w.abgestuerzt)) {
                self.verteile(&mut s, e);
            }
        }
        // Der alte Faden soll das Gerät erst loslassen
        std::thread::sleep(Duration::from_millis(300));
        self.suche(false);
    }

    /// Einmal erkannte Geräte bleiben in der Liste, auch wenn sie abgesteckt werden.
    fn suche(&self, alles: bool) {
        if !self.mit_geraeten {
            return;
        }
        let usb = hid::pfade();
        let (board, ram, karten): (_, _, Vec<String>) = if alles {
            (system::mainboard(), system::ram(), nvidia::karten().into_iter().map(|k| k.pci).chain(amd::karten().into_iter().map(|k| k.pci)).collect())
        } else {
            Default::default()
        };
        let liste = katalog::alle();
        // Der Chip wird nur gesucht, wenn der Hersteller bekannt ist und das Mainboard nicht schon genau
        let hersteller = if alles && !liste.iter().any(|e| e.mainboard.as_ref() == Some(&board)) { system::mainboard_hersteller() } else { String::new() };
        let chip = liste.iter().find(|e| e.board_hersteller.as_ref() == Some(&hersteller))
            .and_then(|e| probe::einmalig(|| if e.treiber == "altes-board" { altes_board::chip_da(&e.variante) } else { asus_aura::chip_da() }.then(|| e.id.clone())));
        let selbst = lampen::suche(&usb);
        let eigene: Vec<String> = selbst.iter().map(|e| e.id.clone()).collect();
        let mut s = sperre(&self.stand);
        for mut e in liste.into_iter().chain(selbst) {
            let da = eigene.contains(&e.id)
                || chip.as_ref() == Some(&e.id)
                || e.usb.as_ref().is_some_and(|u| angesteckt(u, &usb))
                || e.mainboard.as_ref().is_some_and(|m| *m == board)
                || e.ram.as_ref().is_some_and(|r| ram.iter().any(|n| n.starts_with(r.as_str())))
                || e.pci.as_ref().is_some_and(|p| karten.contains(p));
            if da && !s.arbeiter.iter().any(|a| a.eintrag.id == e.id) {
                // Ausprobiert wurde bisher nur an Intel-Mainboards. Bei AMD läuft der Zugriff anders
                e.geprueft &= e.usb.is_some() || e.pci.is_some() || system::intel();
                let neu = Arbeiter::starte(e, s.e.clone(), s.ruhe, self.an.clone());
                s.arbeiter.push(neu);
            }
        }
        s.arbeiter.sort_by_key(|a| (a.eintrag.art as u8, a.eintrag.id.clone()));
        // Bei ruhigem Licht wird nichts gesendet, das Abstecken fiele sonst nicht auf und das Licht bliebe danach aus.
        // Eine leere Liste heißt eher, dass Windows gerade nicht antwortet
        if !usb.is_empty() {
            s.arbeiter.iter().filter(|a| a.info().verbunden && a.eintrag.usb.as_ref().is_some_and(|u| !angesteckt(u, &usb))).for_each(|a| a.verbinde_neu());
        }
        // Neu Eingestecktes sofort verbinden
        s.arbeiter.iter().filter(|a| a.eintrag.usb.is_some() && !a.info().verbunden).for_each(|a| a.wecke());
    }

    fn lies_post(&self, post: Receiver<Nachricht>) {
        let (mut suche, mut speichere) = (None::<Instant>, None::<Instant>);
        loop {
            // Windows meldet jedes USB-Gerät mehrfach, und Regler schicken viele Werte: kurz sammeln
            let naechster = suche.into_iter().chain(speichere).min();
            let post = match naechster {
                None => post.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(t) => post.recv_timeout(t.saturating_duration_since(Instant::now())),
            };
            match post {
                Ok(Nachricht::Suche) => suche = Some(Instant::now() + Duration::from_millis(400)),
                Ok(Nachricht::Speichere) => speichere = Some(Instant::now() + Duration::from_millis(1500)),
                Ok(Nachricht::NaechsteStufe(id)) => self.naechste_stufe(&id),
                Ok(Nachricht::Ende(fertig)) => {
                    self.speichere();
                    let _ = fertig.send(());
                    return;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let jetzt = Instant::now();
            if suche.take_if(|t| *t <= jetzt).is_some() {
                self.suche(false);
            }
            if speichere.take_if(|t| *t <= jetzt).is_some() {
                self.speichere();
            }
        }
    }

    fn naechste_stufe(&self, id: &str) {
        let mut s = sperre(&self.stand);
        let mut e = (*s.e).clone();
        let Some(a) = s.arbeiter.iter().find(|a| a.eintrag.id == id) else { return };
        let w = e.geraete.entry(id.into()).or_default();
        let jetzt = w.stufe.or_else(|| w.dpi.iter().position(|d| *d == a.info().dpi));
        w.stufe = Some(jetzt.map_or(0, |s| (s + 1) % w.dpi.len()));
        self.verteile(&mut s, e);
    }

    fn verteile(&self, s: &mut Stand, e: Einstellungen) {
        s.e = Arc::new(e.geprueft());
        s.arbeiter.iter().for_each(|a| a.setze(s.e.clone(), s.ruhe && s.e.ruhe));
        let _ = self.an.send(Nachricht::Speichere);
    }

    fn speichere(&self) {
        let e = sperre(&self.stand).e.clone();
        if let Err(f) = schreibe(&e) {
            eprintln!("Speichern fehlgeschlagen: {f}");
        }
    }

    fn alle(&self) -> Vec<Arc<Arbeiter>> {
        sperre(&self.stand).arbeiter.clone()
    }

    /// Bildschirme aus: LEDs dimmen (falls eingeschaltet). Bildschirme an: altes Licht zurück.
    pub fn bildschirme(&self, aus: bool) {
        let mut s = sperre(&self.stand);
        if s.ruhe != aus {
            s.ruhe = aus;
            s.arbeiter.iter().for_each(|a| a.setze(s.e.clone(), aus && s.e.ruhe));
        }
    }

    pub fn schlafe(&self) {
        let alle = self.alle();
        alle.iter().for_each(|a| a.schlaf_beginnt());
        let bis = Instant::now() + Duration::from_millis(2500);
        alle.iter().for_each(|a| a.warte_auf_schlaf(bis));
    }

    pub fn wache_auf(&self) {
        self.alle().iter().for_each(|a| a.schlaf_endet());
    }

    pub fn beende(&self) {
        let (an, fertig) = channel();
        let _ = self.an.send(Nachricht::Ende(an));
        let _ = fertig.recv_timeout(Duration::from_secs(2));
        let alle = self.alle();
        alle.iter().for_each(|a| a.beende());
        // Die Geräte noch in ihren eigenen Modus zurückschalten lassen
        let bis = Instant::now() + Duration::from_secs(2);
        while alle.iter().any(|a| a.info().verbunden) && Instant::now() < bis {
            std::thread::sleep(Duration::from_millis(20));
        }
        probe::raeume_auf();
    }

    // ---------------------------------------------------------------- Leitung zur Oberfläche

    fn beantworte(&self, zeile: &[u8]) -> Antwort {
        let fehler = match serde_json::from_slice(zeile) {
            Err(f) => Some(f.to_string()),
            Ok(Anfrage::Status) => None,
            Ok(Anfrage::Setzen(e)) => {
                self.verteile(&mut sperre(&self.stand), e);
                None
            }
            Ok(Anfrage::Befehl(id, b)) => match self.alle().iter().find(|a| a.eintrag.id == id && a.info().verbunden) {
                Some(a) => {
                    a.befehl(b);
                    None
                }
                None => Some("Das Gerät ist nicht verbunden".into()),
            },
            Ok(Anfrage::Dazulegen(text)) => self.lege_dazu(&text).err(),
            Ok(Anfrage::Wegnehmen(id)) => self.nimm_weg(&id).err(),
        };
        let s = sperre(&self.stand);
        Antwort { fehler, geraete: s.arbeiter.iter().map(|a| a.info()).collect(), einstellungen: (*s.e).clone(), ram_mb: ram_mb() }
    }

    fn bediene(&self, pfad: &str) {
        let k = match oeffne_leitung(pfad) {
            Ok(k) => k,
            // Läuft schon ein Dienst, kann dieser hier nicht bedient werden
            Err(f) => return eprintln!("Leitung: {f}"),
        };
        loop {
            if let Err(f) = self.gespraech(&k) {
                eprintln!("Leitung: {f}");
                std::thread::sleep(Duration::from_millis(100));
            }
            let _ = unsafe { DisconnectNamedPipe(k.handle()) };
        }
    }

    /// Eine Zeile JSON rein, eine raus. Jeder Schritt hat eine Zeitgrenze, damit niemand die Leitung blockiert.
    fn gespraech(&self, k: &Kanal) -> Erg<()> {
        k.mit(OHNE_ENDE, |h, ov| match unsafe { ConnectNamedPipe(h, Some(ov)) } {
            // Der Anrufer war schneller als dieser Aufruf: Windows meldet das nicht über das Ereignis
            Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => unsafe {
                windows::Win32::System::Threading::SetEvent((*ov).hEvent)?;
                (*ov).Internal = 0;
                Ok(())
            },
            r => r,
        })?;
        let mut puffer = vec![0; 64 * 1024];
        let mut n = 0;
        while !puffer[..n].contains(&b'\n') {
            if n == puffer.len() {
                return Err("Anfrage zu lang".into());
            }
            match k.lies(&mut puffer[n..], 2000)? {
                Some(m) if m > 0 => n += m,
                _ => return Ok(()),
            }
        }
        let mut aus = serde_json::to_vec(&self.beantworte(&puffer[..n])).map_err(|f| f.to_string())?;
        aus.push(b'\n');
        k.schreibe(&aus, 2000)?;
        // Erst trennen, wenn der Anrufer alles gelesen und aufgelegt hat
        let _ = k.lies(&mut [0], 1000);
        Ok(())
    }
}

fn angesteckt(usb: &str, pfade: &[String]) -> bool {
    let k = hid::kennung(usb);
    pfade.iter().any(|p| p.contains(&k))
}

fn schreibe(e: &Einstellungen) -> Erg<()> {
    let neu = datei().with_extension("neu");
    let text = serde_json::to_string_pretty(e).map_err(|f| f.to_string())?;
    // Erst ganz auf die Platte, dann tauschen: Ein Absturz darf keine halbe Datei hinterlassen
    std::fs::File::create(&neu).and_then(|mut d| d.write_all(text.as_bytes()).and_then(|_| d.sync_all())).and_then(|_| std::fs::rename(&neu, datei())).map_err(|f| f.to_string())
}

/// Was beim letzten Mal beim Ausprobieren stehen blieb, wird nicht noch einmal angesteuert.
fn nach_absturz(mut e: Einstellungen) -> Einstellungen {
    let reste = probe::reste();
    for id in &reste {
        if let Some(w) = e.geraete.get_mut(id) {
            eprintln!("{id}: nach einem Absturz abgeschaltet");
            (w.erlaubt, w.abgestuerzt) = (false, true);
        }
    }
    // Die Merkdateien erst löschen, wenn das gespeichert ist
    if !reste.is_empty() && schreibe(&e).is_ok() {
        probe::raeume_auf();
    }
    e
}

fn lade() -> Einstellungen {
    let Ok(text) = std::fs::read_to_string(datei()) else { return Einstellungen::default() };
    serde_json::from_str::<Einstellungen>(&text).unwrap_or_else(|f| {
        eprintln!("Einstellungen nicht lesbar: {f}");
        let _ = std::fs::copy(datei(), datei().with_extension("kaputt"));
        Einstellungen::default()
    }).geprueft()
}

/// Privater Speicher dieses Programms, die Zahl aus dem Task-Manager.
fn ram_mb() -> f64 {
    let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
    let _ = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut m as *mut _ as _, size_of_val(&m) as u32) };
    m.PrivateUsage as f64 / 1048576.0
}

fn oeffne_leitung(pfad: &str) -> Erg<Kanal> {
    // Nicht aus dem Netzwerk. Angemeldete Nutzer dürfen sprechen, aber keine eigene Leitung mit diesem Namen öffnen
    let rechte = format!("D:(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;BA)(A;;{:#x};;;IU)", leitung::RECHTE);
    unsafe {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(&HSTRING::from(rechte), SDDL_REVISION_1, &mut sd, None).map_err(|e| e.message())?;
        let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: false.into() };
        let h = CreateNamedPipeW(
            &HSTRING::from(pfad), PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS, 1, 16384, 16384, 0, Some(&sa),
        );
        let fehler = windows::core::Error::from_thread();
        LocalFree(Some(HLOCAL(sd.0)));
        if h.is_invalid() { Err(fehler.message()) } else { Kanal::neu(h) }
    }
}

/// Windows ruft an, sobald ein HID-Gerät dazukommt oder verschwindet. Sonst passiert nichts.
fn horche_auf_geraete(an: &Sender<Nachricht>) {
    unsafe extern "system" fn melde(_: HCMNOTIFICATION, an: *const c_void, _: CM_NOTIFY_ACTION, _: *const CM_NOTIFY_EVENT_DATA, _: u32) -> u32 {
        let _ = unsafe { &*(an as *const Sender<Nachricht>) }.send(Nachricht::Suche);
        0
    }
    let mut filter = CM_NOTIFY_FILTER { cbSize: size_of::<CM_NOTIFY_FILTER>() as u32, FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE, ..Default::default() };
    filter.u.DeviceInterface.ClassGuid = hid::HID;
    let mut h = HCMNOTIFICATION::default();
    // Der Sender lebt so lange wie das Programm
    let an: &'static Sender<Nachricht> = Box::leak(Box::new(an.clone()));
    unsafe { CM_Register_Notification(&filter, Some(an as *const _ as _), Some(melde), &mut h) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erkennt_abgestecktes() {
        let da = [r"\\?\hid#vid_1b1c&pid_1b33&mi_01#7&0&0000#x".to_string()];
        assert!(angesteckt("1B1C:1B33", &da));
        assert!(!angesteckt("1b1c:1b79", &da));
    }

    #[test]
    fn leitung_nimmt_einstellungen_an_und_haelt_stoerer_aus() {
        // Eigener Name, damit der Test nie mit dem installierten Dienst spricht
        let pfad = format!(r"\\.\pipe\CommunityRGB-Test-{}", std::process::id());
        let z = Zentrale::neu(pfad.clone(), false);
        let frage = |a: &Anfrage| leitung::frage_an(&pfad, a).unwrap();
        let bis = Instant::now() + Duration::from_secs(5);
        while leitung::frage_an(&pfad, &Anfrage::Status).is_err() && Instant::now() < bis {}

        let mut e = Einstellungen { ruhe_helligkeit: 200, ..Default::default() };
        e.geraete.insert("maus".into(), Wahl { hz: 1000, ..Default::default() });
        frage(&Anfrage::Setzen(e));
        let a = frage(&Anfrage::Status);
        assert_eq!((a.einstellungen.ruhe_helligkeit, a.einstellungen.geraete["maus"].hz), (100, 1000));
        assert!(frage(&Anfrage::Befehl("gibt-es-nicht".into(), Befehl::Speichern)).fehler.is_some());

        let eigenes = r#"{"name":"Test","hersteller":"Test","art":"maus","treiber":"einfach","variante":"frei","usb":"fffe:fffe","bild":["out 00 R1 G1 B1"],"quelle":"Test"}"#;
        assert_eq!(frage(&Anfrage::Dazulegen(eigenes.into())).fehler, None);
        assert!(katalog::finde("eigen-fffe-fffe").is_some());
        assert!(z.alle().is_empty(), "Der Test steuert echte Geräte an");
        assert!(frage(&Anfrage::Dazulegen(eigenes.replace("einfach", "ram"))).fehler.is_some());
        assert!(frage(&Anfrage::Wegnehmen("../einstellungen".into())).fehler.is_some());
        assert_eq!(frage(&Anfrage::Wegnehmen("eigen-fffe-fffe".into())).fehler, None);
        assert!(katalog::finde("eigen-fffe-fffe").is_none());

        // Unsinn und Auflegen mitten im Satz dürfen den Dienst nicht aufhalten
        use std::os::windows::fs::OpenOptionsExt;
        for muell in [&b"{kaputt\n"[..], b"halber Satz", b""] {
            std::thread::sleep(Duration::from_millis(200));
            let mut l = std::fs::OpenOptions::new().access_mode(leitung::RECHTE).open(&pfad).unwrap();
            l.write_all(muell).unwrap();
        }
        assert!(frage(&Anfrage::Status).ram_mb > 0.0);
        z.beende();
        assert_eq!(lade().ruhe_helligkeit, 100);

        // Absturz beim Ausprobieren: Die Merkdatei bleibt liegen, beim nächsten Start ist nur dieses Gerät aus
        let mut e = lade();
        for id in ["maus", "karte"] {
            e.geraete.entry(id.into()).or_default().erlaubt = true;
        }
        schreibe(&e).unwrap();
        let mut gut = probe::Probe::neu("maus");
        gut.beginne().unwrap();
        gut.beende();
        let mut p = probe::Probe::neu("karte");
        p.beginne().unwrap();
        std::mem::forget(p);
        nach_absturz(lade());
        let stand = |id: &str| { let w = &lade().geraete[id]; (w.erlaubt, w.abgestuerzt) };
        assert_eq!((stand("maus"), stand("karte")), ((true, false), (false, true)));
        assert!(probe::reste().is_empty());

        // Ein ungeprüftes Gerät legt die Merkdatei an, bevor es angesprochen wird, und räumt sie beim ordentlichen Ende weg
        let warte = |da: bool| { let bis = Instant::now() + Duration::from_secs(5); while probe::reste().is_empty() == da && Instant::now() < bis { std::thread::sleep(Duration::from_millis(5)) } probe::reste().is_empty() != da };
        let start = |geprueft| {
            let mut e = Einstellungen::default();
            e.geraete.entry("neu".into()).or_default().erlaubt = true;
            Arbeiter::starte(katalog::Eintrag { id: "neu".into(), geprueft, ..Default::default() }, Arc::new(e), false, z.an.clone())
        };
        let a = start(false);
        assert!(warte(true));
        a.beende();
        assert!(warte(false));
        let a = start(true);
        while a.info().hinweis.is_none() { std::thread::sleep(Duration::from_millis(5)) }
        assert!(probe::reste().is_empty());
        a.beende();

        // Die Chipsuche genauso: Nach einem Absturz mittendrin unterbleibt sie
        let merker = daten_ordner().join("chipsuche");
        assert_eq!(probe::einmalig(|| Some(merker.exists())), Some(true));
        std::fs::write(&merker, "").unwrap();
        assert_eq!(probe::einmalig(|| Some(1)), None);
        std::fs::remove_file(merker).unwrap();
    }
}
