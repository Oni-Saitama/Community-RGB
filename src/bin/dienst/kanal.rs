//! Lesen und Schreiben mit Zeitgrenze, für USB-Geräte und die Leitung zur Oberfläche.
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{CloseHandle, ERROR_IO_PENDING, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows::core::Result as WinResult;

pub type Erg<T> = Result<T, String>;

pub const OHNE_ENDE: u32 = INFINITE;

/// Ein mit FILE_FLAG_OVERLAPPED geöffnetes Handle.
pub struct Kanal {
    h: HANDLE,
    stopp: HANDLE,
    gestoppt: AtomicBool,
}

// Windows-Handles dürfen aus jedem Faden benutzt werden, jeder Zugriff hat sein eigenes OVERLAPPED
unsafe impl Send for Kanal {}
unsafe impl Sync for Kanal {}

struct Ereignis(HANDLE);
impl Drop for Ereignis {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn ereignis() -> Erg<Ereignis> {
    unsafe { CreateEventW(None, true, false, None) }.map(Ereignis).map_err(|e| e.message())
}

impl Kanal {
    /// Übernimmt das Handle und schließt es am Ende.
    pub fn neu(h: HANDLE) -> Erg<Kanal> {
        let e = ereignis()?;
        let stopp = e.0;
        std::mem::forget(e);
        Ok(Kanal { h, stopp, gestoppt: AtomicBool::new(false) })
    }

    pub fn handle(&self) -> HANDLE {
        self.h
    }

    /// Bricht alle laufenden und künftigen Zugriffe ab.
    pub fn stopp(&self) {
        self.gestoppt.store(true, Ordering::SeqCst);
        let _ = unsafe { SetEvent(self.stopp) };
    }

    pub fn gestoppt(&self) -> bool {
        self.gestoppt.load(Ordering::SeqCst)
    }

    /// Startet einen Zugriff und wartet auf sein Ende. None = Zeit abgelaufen.
    pub fn mit(&self, ms: u32, start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> WinResult<()>) -> Erg<Option<usize>> {
        let e = ereignis()?;
        let mut ov = OVERLAPPED { hEvent: e.0, ..Default::default() };
        let mut n = 0;
        unsafe {
            match start(self.h, &mut ov) {
                Ok(()) => {}
                Err(f) if f.code() == ERROR_IO_PENDING.to_hresult() => {
                    let fertig = WaitForMultipleObjects(&[e.0, self.stopp], false, ms) == WAIT_OBJECT_0;
                    if !fertig {
                        let _ = CancelIoEx(self.h, Some(&ov));
                    }
                    // Erst zurückkehren, wenn Windows den Puffer wirklich nicht mehr benutzt
                    let r = GetOverlappedResult(self.h, &ov, &mut n, true);
                    if !fertig && r.is_err() {
                        return if self.gestoppt() { Err("beendet".into()) } else { Ok(None) };
                    }
                    r.map_err(|f| f.message())?;
                    return Ok(Some(n as usize));
                }
                Err(f) => return Err(f.message()),
            }
            GetOverlappedResult(self.h, &ov, &mut n, true).map_err(|f| f.message())?;
        }
        Ok(Some(n as usize))
    }

    pub fn lies(&self, puffer: &mut [u8], ms: u32) -> Erg<Option<usize>> {
        self.mit(ms, |h, ov| unsafe { ReadFile(h, Some(puffer), None, Some(ov)) })
    }

    pub fn schreibe(&self, daten: &[u8], ms: u32) -> Erg<()> {
        match self.mit(ms, |h, ov| unsafe { WriteFile(h, Some(daten), None, Some(ov)) })? {
            Some(_) => Ok(()),
            None => Err("Zeitüberschreitung beim Schreiben".into()),
        }
    }
}

impl Drop for Kanal {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.h);
            let _ = CloseHandle(self.stopp);
        }
    }
}
