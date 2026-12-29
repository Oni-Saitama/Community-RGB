//! I2C-Zugriff auf den Beleuchtungschip von AMD-Karten über den Grafiktreiber (ADL). Ablauf nach OpenRGB.
use crate::kanal::Erg;
use std::ffi::{CStr, c_char, c_void};
use std::sync::Arc;
use windows::Win32::System::Com::{CoTaskMemAlloc, CoTaskMemFree};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{s, w};

type Text = [c_char; 256];
type Ctx = *mut c_void;
type Uebertragen = unsafe extern "C" fn(Ctx, i32, *mut I2c) -> i32;

#[repr(C)]
struct I2c {
    groesse: i32,
    leitung: i32,
    adresse: i32,
    offset: i32,
    aktion: i32,
    tempo_khz: i32,
    laenge: i32,
    daten: *mut u8,
}

/// AdapterInfoX2 aus den ADL-Kopfdateien
#[repr(C)]
struct Adapter {
    groesse: i32,
    nummer: i32,
    udid: Text,
    bus: i32,
    geraet: i32,
    funktion: i32,
    hersteller: i32,
    name: Text,
    anzeige: Text,
    da: i32,
    vorhanden: i32,
    treiber: Text,
    treiber2: Text,
    pnp: Text,
    os_nummer: i32,
    maske: i32,
    wert: i32,
}

struct Kontext {
    ctx: Ctx,
    uebertragen: Uebertragen,
    schliessen: unsafe extern "C" fn(Ctx) -> i32,
}
unsafe impl Send for Kontext {}
unsafe impl Sync for Kontext {}
impl Drop for Kontext {
    fn drop(&mut self) {
        unsafe { (self.schliessen)(self.ctx) };
    }
}

pub struct Karte {
    k: Arc<Kontext>,
    nummer: i32,
    /// "vvvv:pppp/vvvv:pppp"
    pub pci: String,
}

unsafe extern "system" fn speicher(n: i32) -> *mut c_void {
    unsafe { CoTaskMemAlloc(n.max(0) as usize) }
}

/// "PCI\VEN_1002&DEV_73BF&SUBSYS_23261458&REV_C1" wird zu "1002:73bf/1458:2326".
pub fn kennung(pnp: &str) -> Option<String> {
    let pnp = pnp.to_lowercase();
    let nach = |was: &str, ab: usize| pnp.split_once(was)?.1.get(ab..ab + 4).map(str::to_string);
    Some(format!("{}:{}/{}:{}", nach("ven_", 0)?, nach("dev_", 0)?, nach("subsys_", 4)?, nach("subsys_", 0)?))
}

/// Alle eingebauten AMD-Karten.
pub fn karten() -> Vec<Karte> {
    unsafe {
        let Ok(dll) = LoadLibraryExW(w!("atiadlxx.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return vec![] };
        let f = |name| GetProcAddress(dll, name);
        let (Some(oeffnen), Some(schliessen), Some(liste), Some(uebertragen)) =
            (f(s!("ADL2_Main_Control_Create")), f(s!("ADL2_Main_Control_Destroy")), f(s!("ADL2_Adapter_AdapterInfoX4_Get")), f(s!("ADL2_Display_WriteAndReadI2C"))) else { return vec![] };
        let oeffnen: unsafe extern "C" fn(unsafe extern "system" fn(i32) -> *mut c_void, i32, *mut Ctx) -> i32 = std::mem::transmute(oeffnen);
        let liste: unsafe extern "C" fn(Ctx, i32, *mut i32, *mut *mut Adapter) -> i32 = std::mem::transmute(liste);
        let mut ctx = std::ptr::null_mut();
        if oeffnen(speicher, 1, &mut ctx) != 0 {
            return vec![];
        }
        let k = Arc::new(Kontext { ctx, uebertragen: std::mem::transmute(uebertragen), schliessen: std::mem::transmute(schliessen) });
        let (mut n, mut adapter) = (0, std::ptr::null_mut());
        if liste(ctx, -1, &mut n, &mut adapter) != 0 || adapter.is_null() {
            return vec![];
        }
        // Jeder Bildschirmanschluss ist ein eigener Adapter, gebraucht wird jede Karte nur einmal
        let mut gesehen = vec![];
        let karten = std::slice::from_raw_parts(adapter, n.max(0) as usize).iter().filter_map(|a| {
            let pci = CStr::from_bytes_until_nul(std::slice::from_raw_parts(a.pnp.as_ptr() as _, a.pnp.len())).ok().and_then(|t| kennung(&t.to_string_lossy()))?;
            if !pci.starts_with("1002:") || gesehen.contains(&a.bus) {
                return None;
            }
            gesehen.push(a.bus);
            Some(Karte { k: k.clone(), nummer: a.nummer, pci })
        }).collect();
        CoTaskMemFree(Some(adapter as _));
        karten
    }
}

impl Karte {
    fn uebertrage(&self, adresse: u8, offset: u8, aktion: i32, daten: &mut [u8]) -> bool {
        let mut i = I2c {
            groesse: size_of::<I2c>() as i32, leitung: 1, adresse: (adresse as i32) << 1, offset: offset as i32, aktion,
            tempo_khz: 100, laenge: daten.len() as i32, daten: daten.as_mut_ptr(),
        };
        unsafe { (self.k.uebertragen)(self.k.ctx, self.nummer, &mut i) == 0 }
    }

    pub fn lies<const N: usize>(&self, adresse: u8, reg: u8) -> Option<[u8; N]> {
        let mut b = [0; N];
        self.uebertrage(adresse, reg, 1, &mut b).then_some(b)
    }

    /// Das erste Byte ist bei den meisten Chips das Register.
    pub fn schreibe(&self, adresse: u8, daten: &[u8]) -> Erg<()> {
        if self.uebertrage(adresse, 0, 2, &mut daten.to_vec()) { Ok(()) } else { Err("Grafikkarte antwortet nicht".into()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aufbau_wie_im_treiber() {
        assert_eq!((size_of::<I2c>(), size_of::<Adapter>()), (40, 1580));
        assert_eq!(kennung(r"PCI\VEN_1002&DEV_73BF&SUBSYS_23261458&REV_C1"), Some("1002:73bf/1458:2326".into()));
        assert_eq!(kennung(r"PCI\VEN_1002&DEV_73"), None);
    }
}
