//! I2C-Zugriff auf den Beleuchtungschip von NVIDIA-Karten über NvAPI.
use crate::kanal::Erg;
use std::ffi::c_void;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{s, w};

type Gpu = *mut c_void;
type Uebertragen = unsafe extern "C" fn(Gpu, *mut Info, *mut u32) -> i32;

#[repr(C)]
struct Info {
    version: u32,
    display: u32,
    ddc: u8,
    adr: u8,
    reg: *mut u8,
    reg_laenge: u32,
    daten: *mut u8,
    laenge: u32,
    tempo: u32,
    tempo_khz: u32,
    port: u8,
    port_gesetzt: u32,
}

pub struct Karte {
    gpu: Gpu,
    schreiben: Uebertragen,
    lesen: Uebertragen,
    /// "vvvv:pppp/vvvv:pppp"
    pub pci: String,
}
unsafe impl Send for Karte {}

fn frage() -> Option<unsafe extern "C" fn(u32) -> *const c_void> {
    unsafe {
        let dll = LoadLibraryExW(w!("nvapi64.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        Some(std::mem::transmute(GetProcAddress(dll, s!("nvapi_QueryInterface"))?))
    }
}

/// Alle eingebauten NVIDIA-Karten.
pub fn karten() -> Vec<Karte> {
    let Some(frage) = frage() else { return vec![] };
    unsafe {
        let f = |nr| Some(frage(nr)).filter(|p| !p.is_null());
        let (Some(init), Some(liste), Some(pci), Some(schreiben), Some(lesen)) = (f(0x0150E828), f(0xE5AC921F), f(0x2DDFB66E), f(0x283AC65A), f(0x4D7B0709)) else { return vec![] };
        let init: unsafe extern "C" fn() -> i32 = std::mem::transmute(init);
        let liste: unsafe extern "C" fn(*mut Gpu, *mut i32) -> i32 = std::mem::transmute(liste);
        let pci: unsafe extern "C" fn(Gpu, *mut u32, *mut u32, *mut u32, *mut u32) -> i32 = std::mem::transmute(pci);
        let schreiben: Uebertragen = std::mem::transmute(schreiben);
        let lesen: Uebertragen = std::mem::transmute(lesen);
        let mut gpus = [std::ptr::null_mut(); 64];
        let mut n = 0;
        if init() != 0 || liste(gpus.as_mut_ptr(), &mut n) != 0 {
            return vec![];
        }
        gpus.iter().take(n as usize).filter_map(|&gpu| {
            let (mut dev, mut sub, mut rev, mut ext) = (0, 0, 0, 0);
            // Beide Zahlen haben den Hersteller unten und das Modell oben
            let text = |z: u32| format!("{:04x}:{:04x}", z & 0xFFFF, z >> 16);
            (pci(gpu, &mut dev, &mut sub, &mut rev, &mut ext) == 0).then(|| Karte { gpu, schreiben, lesen, pci: format!("{}/{}", text(dev), text(sub)) })
        }).collect()
    }
}

impl Karte {
    /// `reg` leer: Es wird ohne Register übertragen.
    fn uebertrage(&self, f: Uebertragen, adresse: u8, reg: &mut [u8], daten: &mut [u8]) -> bool {
        let mut unbekannt = 0;
        let mut i = Info {
            version: size_of::<Info>() as u32 | 0x30000, display: 0, ddc: 0, adr: adresse << 1, reg: if reg.is_empty() { std::ptr::null_mut() } else { reg.as_mut_ptr() }, reg_laenge: reg.len() as u32,
            daten: daten.as_mut_ptr(), laenge: daten.len() as u32, tempo: 0xFFFF, tempo_khz: 0, port: 1, port_gesetzt: 1,
        };
        unsafe { f(self.gpu, &mut i, &mut unbekannt) == 0 }
    }

    /// Das erste Byte ist das Register, ein einzelnes Byte geht ohne Register hinaus.
    pub fn schreibe(&self, adresse: u8, daten: &[u8]) -> Erg<()> {
        let mut d = daten.to_vec();
        let (reg, wert) = d.split_at_mut((daten.len() > 1) as usize);
        if self.uebertrage(self.schreiben, adresse, reg, wert) { Ok(()) } else { Err("Grafikkarte antwortet nicht".into()) }
    }

    pub fn lies<const N: usize>(&self, adresse: u8, reg: Option<u8>) -> Option<[u8; N]> {
        let mut b = [0; N];
        let mut reg: Vec<u8> = reg.into_iter().collect();
        self.uebertrage(self.lesen, adresse, &mut reg, &mut b).then_some(b)
    }
}
