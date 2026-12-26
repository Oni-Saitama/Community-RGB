//! Anbindung an die Windows-Dienstverwaltung, mit Herunterfahren, Energiesparen und Bildschirm aus.
use crate::zentrale::Zentrale;
use gemeinsam::NAME;
use std::ffi::c_void;
use std::sync::mpsc::{Sender, channel};
use std::sync::OnceLock;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Power::{POWERBROADCAST_SETTING, RegisterPowerSettingNotification};
use windows::Win32::System::Services::*;
use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_SERVICE_HANDLE, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, PBT_POWERSETTINGCHANGE};
use windows::core::{HSTRING, PWSTR};

struct Zustand {
    h: usize,
    z: std::sync::Arc<Zentrale>,
    ende: Sender<()>,
}
static ZUSTAND: OnceLock<Zustand> = OnceLock::new();

/// false, wenn das Programm nicht von der Dienstverwaltung gestartet wurde.
pub fn starte() -> bool {
    let mut name: Vec<u16> = NAME.encode_utf16().chain([0]).collect();
    let tabelle = [SERVICE_TABLE_ENTRYW { lpServiceName: PWSTR(name.as_mut_ptr()), lpServiceProc: Some(haupt) }, SERVICE_TABLE_ENTRYW::default()];
    unsafe { StartServiceCtrlDispatcherW(tabelle.as_ptr()) }.is_ok()
}

unsafe extern "system" fn haupt(_: u32, _: *mut PWSTR) {
    unsafe {
        let Ok(h) = RegisterServiceCtrlHandlerExW(&HSTRING::from(NAME), Some(steuere), None) else { return };
        let (an, ende) = channel();
        let zustand = ZUSTAND.get_or_init(|| Zustand { h: h.0 as usize, z: Zentrale::starte(), ende: an });
        melde(h, SERVICE_RUNNING);
        // Meldet sofort den aktuellen Zustand und danach jedes Aus- und Einschalten der Bildschirme
        let _ = RegisterPowerSettingNotification(HANDLE(h.0), &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_SERVICE_HANDLE);
        let _ = ende.recv();
        zustand.z.beende();
        melde(h, SERVICE_STOPPED);
    }
}

unsafe extern "system" fn steuere(was: u32, ereignis: u32, daten: *mut c_void, _: *mut c_void) -> u32 {
    let Some(s) = ZUSTAND.get() else { return 0 };
    let h = SERVICE_STATUS_HANDLE(s.h as _);
    match was {
        SERVICE_CONTROL_PRESHUTDOWN | SERVICE_CONTROL_SHUTDOWN => {
            melde(h, SERVICE_STOP_PENDING);
            std::thread::spawn(|| {
                s.z.schlafe();
                let _ = s.ende.send(());
            });
        }
        SERVICE_CONTROL_STOP => {
            melde(h, SERVICE_STOP_PENDING);
            let _ = s.ende.send(());
        }
        SERVICE_CONTROL_POWEREVENT => match ereignis {
            PBT_APMSUSPEND => s.z.schlafe(),
            PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => s.z.wache_auf(),
            PBT_POWERSETTINGCHANGE if !daten.is_null() => {
                let e = daten as *const POWERBROADCAST_SETTING;
                // 0 = aus, 1 = an, 2 = abgeblendet (zählt als an)
                if unsafe { (*e).PowerSetting == GUID_CONSOLE_DISPLAY_STATE && (*e).DataLength >= 4 } {
                    s.z.bildschirme(unsafe { (&raw const (*e).Data).cast::<u32>().read_unaligned() } == 0);
                }
            }
            _ => {}
        },
        _ => {}
    }
    0
}

fn melde(h: SERVICE_STATUS_HANDLE, zustand: SERVICE_STATUS_CURRENT_STATE) {
    let s = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: zustand,
        dwControlsAccepted: if zustand == SERVICE_RUNNING { SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN | SERVICE_ACCEPT_PRESHUTDOWN | SERVICE_ACCEPT_POWEREVENT } else { 0 },
        dwCheckPoint: (zustand == SERVICE_STOP_PENDING) as u32,
        dwWaitHint: 8000,
        ..Default::default()
    };
    let _ = unsafe { SetServiceStatus(h, &s) };
}
