//! SMBus-Zugriff (Mainboard und RAM) über den signierten PawnIO-Treiber. Braucht Adminrechte.
use crate::kanal::Erg;
use crate::system;
use std::ffi::c_void;
use windows::Win32::Foundation::{HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::core::{PCSTR, s, w};

type Oeffnen = unsafe extern "system" fn(*mut *mut c_void) -> i32;
type Laden = unsafe extern "system" fn(*mut c_void, *const u8, usize) -> i32;
type Schliessen = unsafe extern "system" fn(*mut c_void) -> i32;
type Ausfuehren = unsafe extern "system" fn(*mut c_void, PCSTR, *const u64, usize, *mut u64, usize, *mut usize) -> i32;

pub struct Smbus {
    h: *mut c_void,
    ausfuehren: Ausfuehren,
    schliessen: Schliessen,
    sperre: Option<HANDLE>,
}
unsafe impl Send for Smbus {}

// Signierte Module von PawnIO (LGPL-2.1, siehe module/)
/// Der Controller im Chipsatz, an dem auch der RAM hängt
const INTEL: &[u8] = include_bytes!("../../../module/SmbusI801.bin");
const AMD: &[u8] = include_bytes!("../../../module/SmbusPIIX4.bin");
/// Zusatzchip auf ASUS-Mainboards mit Intel-Chipsatz
pub const NCT6793: &[u8] = include_bytes!("../../../module/SmbusNCT6793.bin");

impl Smbus {
    /// Die Leitung, an der die RAM-Riegel hängen. Treiber nehmen `ram_schutz::oeffne`, das prüft vorher.
    pub fn ram() -> Erg<Smbus> {
        if system::intel() { Smbus::oeffne(INTEL) } else { Smbus::amd(0) }
    }

    /// Alle Leitungen, an denen ein Beleuchtungschip des Mainboards sitzen kann.
    pub fn mainboard() -> Vec<Smbus> {
        let alle = if system::intel() { [Smbus::oeffne(NCT6793), Smbus::oeffne(INTEL)] } else { [Smbus::amd(0), Smbus::amd(1)] };
        alle.into_iter().flatten().collect()
    }

    /// AMD-Chipsätze haben zwei getrennte Leitungen: 0 mit dem RAM, 1 für das Mainboard.
    /// Die Wahl gilt nur für dieses Handle.
    fn amd(anschluss: u64) -> Erg<Smbus> {
        let bus = Smbus::oeffne(AMD)?;
        let (mut alt, mut n) = (0, 0);
        match bus.gesperrt(|| unsafe { (bus.ausfuehren)(bus.h, s!("ioctl_piix4_port_sel"), &anschluss, 1, &mut alt, 1, &mut n) }) {
            Some(0) => Ok(bus),
            _ => Err("SMBus-Anschluss nicht erreichbar".into()),
        }
    }

    /// Können andere Programme von der Leitung ferngehalten werden?
    pub fn hat_sperre(&self) -> bool {
        self.sperre.is_some()
    }

    /// Nur ein Programm darf gleichzeitig auf die Leitung. None, wenn sie belegt bleibt.
    fn gesperrt(&self, f: impl FnOnce() -> i32) -> Option<i32> {
        unsafe {
            if let Some(m) = self.sperre {
                let w = WaitForSingleObject(m, 500);
                if w != WAIT_OBJECT_0 && w != WAIT_ABANDONED {
                    return None;
                }
            }
            let r = f();
            if let Some(m) = self.sperre {
                let _ = ReleaseMutex(m);
            }
            Some(r)
        }
    }

    pub fn oeffne(modul: &[u8]) -> Erg<Smbus> {
        unsafe {
            // Vollständiger Pfad: Der Dienst läuft mit vollen Rechten und darf keine fremde DLL erwischen
            let dll = LoadLibraryW(w!(r"C:\Program Files\PawnIO\PawnIOLib.dll")).map_err(|_| "PawnIO fehlt")?;
            let f = |name| GetProcAddress(dll, name).ok_or("PawnIO ist zu alt");
            let oeffnen: Oeffnen = std::mem::transmute(f(s!("pawnio_open"))?);
            let laden: Laden = std::mem::transmute(f(s!("pawnio_load"))?);
            let schliessen: Schliessen = std::mem::transmute(f(s!("pawnio_close"))?);
            let ausfuehren: Ausfuehren = std::mem::transmute(f(s!("pawnio_execute"))?);
            let mut h = std::ptr::null_mut();
            match oeffnen(&mut h) {
                0 => {}
                -0x7FF8FFFB => return Err("Adminrechte fehlen".into()),
                e => return Err(format!("PawnIO-Fehler {e:08X}")),
            }
            // Gleicher Name wie bei HWiNFO, OpenRGB usw., damit sich die Programme nicht ins Gehege kommen
            let sperre = CreateMutexW(None, false, w!(r"Global\Access_SMBUS.HTP.Method")).ok();
            let bus = Smbus { h, ausfuehren, schliessen, sperre };
            match laden(h, modul.as_ptr(), modul.len()) {
                0 => Ok(bus),
                e => Err(format!("PawnIO-Modul nicht ladbar ({e:08X})")),
            }
        }
    }

    fn uebertrage(&self, adr: u8, lesen: bool, reg: u8, art: u64, daten: &mut [u8; 40]) -> bool {
        let mut ein = [0u64; 9];
        let mut aus = [0u64; 5];
        ein[..4].copy_from_slice(&[adr as u64, lesen as u64, reg as u64, art]);
        for (z, d) in ein[4..].iter_mut().zip(daten.chunks_exact(8)) {
            *z = u64::from_le_bytes(d.try_into().unwrap());
        }
        let mut n = 0;
        if self.gesperrt(|| unsafe { (self.ausfuehren)(self.h, s!("ioctl_smbus_xfer"), ein.as_ptr(), 9, aus.as_mut_ptr(), 5, &mut n) }) != Some(0) {
            return false;
        }
        for (z, d) in daten.chunks_exact_mut(8).zip(aus) {
            z.copy_from_slice(&d.to_le_bytes());
        }
        true
    }
}

/// Was man auf der Leitung tun kann. Als Trait, damit Tests einen Nachbau einsetzen können.
pub trait Leitung {
    fn antwortet(&self, adr: u8) -> bool;
    fn lies(&self, adr: u8, reg: u8) -> Option<u8>;
    fn lies_wort(&self, adr: u8, reg: u8) -> Option<[u8; 2]>;
    fn lies_block(&self, adr: u8, reg: u8) -> Option<Vec<u8>>;
    fn schreibe(&self, adr: u8, reg: u8, wert: u8) -> Erg<()>;
    fn schreibe_wort(&self, adr: u8, reg: u8, wert: [u8; 2]) -> Erg<()>;
    /// 1 bis 32 Bytes
    fn schreibe_block(&self, adr: u8, reg: u8, werte: &[u8]) -> Erg<()>;
    /// Mehrere Schritte, zwischen denen kein anderes Programm auf die Leitung darf.
    fn am_stueck<T>(&self, f: impl FnOnce() -> Erg<T>) -> Erg<T> {
        f()
    }
}

impl Smbus {
    fn hole(&self, adr: u8, reg: u8, art: u64) -> Option<[u8; 40]> {
        let mut d = [0; 40];
        self.uebertrage(adr, true, reg, art, &mut d).then_some(d)
    }
    fn sende(&self, adr: u8, reg: u8, art: u64, werte: &[u8]) -> Erg<()> {
        let mut d = [0; 40];
        d[..werte.len()].copy_from_slice(werte);
        if self.uebertrage(adr, false, reg, art, &mut d) { Ok(()) } else { Err("SMBus-Fehler".into()) }
    }
}

// Die Arten der Übertragung: 1 = ein Byte ohne Register, 2 = Byte, 3 = Wort, 5 = Block mit Länge vorweg
impl Leitung for Smbus {
    fn antwortet(&self, adr: u8) -> bool {
        self.hole(adr, 0, 1).or_else(|| self.hole(adr, 0, 2)).is_some()
    }
    fn lies(&self, adr: u8, reg: u8) -> Option<u8> {
        self.hole(adr, reg, 2).map(|d| d[0])
    }
    fn lies_wort(&self, adr: u8, reg: u8) -> Option<[u8; 2]> {
        self.hole(adr, reg, 3).map(|d| [d[0], d[1]])
    }
    fn lies_block(&self, adr: u8, reg: u8) -> Option<Vec<u8>> {
        self.hole(adr, reg, 5).filter(|d| (1..=32).contains(&d[0])).map(|d| d[1..=d[0] as usize].to_vec())
    }
    fn schreibe(&self, adr: u8, reg: u8, wert: u8) -> Erg<()> {
        self.sende(adr, reg, 2, &[wert])
    }
    fn schreibe_wort(&self, adr: u8, reg: u8, wert: [u8; 2]) -> Erg<()> {
        self.sende(adr, reg, 3, &wert)
    }
    fn schreibe_block(&self, adr: u8, reg: u8, werte: &[u8]) -> Erg<()> {
        self.sende(adr, reg, 5, &[&[werte.len() as u8], werte].concat())
    }
    fn am_stueck<T>(&self, f: impl FnOnce() -> Erg<T>) -> Erg<T> {
        let mut ergebnis = Err("SMBus-Fehler".into());
        // Derselbe Faden darf die Sperre mehrfach nehmen, die einzelnen Schritte laufen also normal
        self.gesperrt(|| {
            ergebnis = f();
            0
        });
        ergebnis
    }
}

/// Eine nachgebaute Leitung: antwortet nur dort, wo ein Test Register angelegt hat, und schreibt alles mit.
#[cfg(test)]
#[derive(Default)]
pub struct Nachbau {
    register: std::cell::RefCell<std::collections::HashMap<(u8, u8), u8>>,
    pub protokoll: std::rc::Rc<std::cell::RefCell<Vec<(u8, u8, Vec<u8>)>>>,
    /// Register, die bei jedem Lesen den nächsten Wert liefern
    pub reihe: std::cell::RefCell<std::collections::HashMap<(u8, u8), std::collections::VecDeque<u8>>>,
    pub bloecke: std::cell::RefCell<std::collections::HashMap<(u8, u8), Vec<u8>>>,
    /// Chips mit 16-Bit-Registern: Name und Zahl der LEDs
    pub namen: std::cell::RefCell<std::collections::HashMap<u8, (String, u8)>>,
    /// So viele Riegel warten noch auf der gemeinsamen Adresse 0x77
    pub riegel: std::cell::Cell<u8>,
    gewaehlt: std::cell::Cell<u16>,
    /// Jede Adresse, die angesprochen wurde, auch nur zum Lesen
    pub gefragt: std::rc::Rc<std::cell::RefCell<std::collections::BTreeSet<u8>>>,
}

#[cfg(test)]
unsafe impl Send for Nachbau {}

#[cfg(test)]
impl Nachbau {
    pub fn setze(&self, adr: u8, ab: u8, werte: &[u8]) {
        self.register.borrow_mut().extend(werte.iter().enumerate().map(|(i, w)| ((adr, ab + i as u8), *w)));
    }
    fn merke(&self, adr: u8, reg: u8, werte: &[u8]) -> Erg<()> {
        self.protokoll.borrow_mut().push((adr, reg, werte.to_vec()));
        if self.antwortet(adr) { Ok(()) } else { Err("keine Antwort".into()) }
    }
}

#[cfg(test)]
impl Leitung for Nachbau {
    fn antwortet(&self, adr: u8) -> bool {
        self.gefragt.borrow_mut().insert(adr);
        self.register.borrow().keys().any(|k| k.0 == adr) || self.bloecke.borrow().keys().any(|k| k.0 == adr)
    }
    fn lies(&self, adr: u8, reg: u8) -> Option<u8> {
        self.gefragt.borrow_mut().insert(adr);
        if let Some(r) = self.reihe.borrow_mut().get_mut(&(adr, reg)) {
            return r.pop_front();
        }
        if let (0x81, Some((name, leds))) = (reg, self.namen.borrow().get(&adr)) {
            return Some(match self.gewaehlt.get() {
                0x1C02 => *leds,
                r @ 0x1000..0x1010 => *name.as_bytes().get(r as usize - 0x1000).unwrap_or(&0),
                _ => 0,
            });
        }
        self.register.borrow().get(&(adr, reg)).copied()
    }
    fn lies_wort(&self, adr: u8, reg: u8) -> Option<[u8; 2]> {
        // Bei Kingston steht der Wert von Register n im zweiten Byte, der Test legt die Bytes hintereinander ab
        Some([self.lies(adr, reg)?, self.lies(adr, reg + 1)?])
    }
    fn lies_block(&self, adr: u8, reg: u8) -> Option<Vec<u8>> {
        self.gefragt.borrow_mut().insert(adr);
        self.bloecke.borrow().get(&(adr, reg)).cloned()
    }
    fn schreibe(&self, adr: u8, reg: u8, wert: u8) -> Erg<()> {
        self.gefragt.borrow_mut().insert(adr);
        // Ein Riegel zieht auf seine neue Adresse um
        if (adr, reg, self.gewaehlt.get()) == (0x77, 1, 0x80F9) && self.riegel.get() > 0 {
            self.setze(wert >> 1, 0xA0, &std::array::from_fn::<u8, 16, _>(|i| i as u8));
            let n = self.namen.borrow()[&0x77].clone();
            self.namen.borrow_mut().insert(wert >> 1, n);
            self.riegel.set(self.riegel.get() - 1);
            if self.riegel.get() == 0 {
                self.register.borrow_mut().retain(|k, _| k.0 != 0x77);
            }
            return Ok(());
        }
        self.merke(adr, reg, &[wert])
    }
    fn schreibe_wort(&self, adr: u8, reg: u8, wert: [u8; 2]) -> Erg<()> {
        self.gewaehlt.set(u16::from_be_bytes(wert));
        self.merke(adr, reg, &wert)
    }
    fn schreibe_block(&self, adr: u8, reg: u8, werte: &[u8]) -> Erg<()> {
        assert!((1..=32).contains(&werte.len()));
        self.merke(adr, reg, werte)
    }
}

impl Drop for Smbus {
    fn drop(&mut self) {
        unsafe { (self.schliessen)(self.h) };
        if let Some(m) = self.sperre {
            let _ = unsafe { windows::Win32::Foundation::CloseHandle(m) };
        }
    }
}
