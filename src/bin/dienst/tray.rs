//! Symbol neben der Uhr. Läuft als eigener, winziger Prozess beim angemeldeten Benutzer.
use gemeinsam::leitung::frage;
use gemeinsam::modell::{Anfrage, Antwort};
use gemeinsam::sprache::{self, t};
use gemeinsam::{NAME, TITEL};
use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCSTR, PCWSTR, w};

const SYMBOL: u32 = WM_APP + 1;

thread_local! {
    static ICON: Cell<HICON> = const { Cell::new(HICON(std::ptr::null_mut())) };
    static NEUE_LEISTE: Cell<u32> = const { Cell::new(0) };
    static TIPP: RefCell<String> = RefCell::new(TITEL.into());
    static GEFRAGT: Cell<Option<Instant>> = const { Cell::new(None) };
}

pub fn starte() {
    unsafe {
        let Ok(_einmal) = CreateMutexW(None, true, &HSTRING::from(format!(r"Local\{NAME}-Tray"))) else { return };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // Dunkles Menü (undokumentiert, seit Windows 10 1903 unverändert). Fehlt es, bleibt das Menü hell
        if let Ok(ux) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
            && let Some(f) = GetProcAddress(ux, PCSTR(135 as _))
        {
            let modus: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            modus(1); // folgt der Windows-Einstellung
        }
        let ich = GetModuleHandleW(None).unwrap_or_default().into();
        if let Ok(i) = LoadImageW(Some(ich), PCWSTR(1 as _), IMAGE_ICON, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON), LR_DEFAULTCOLOR) {
            ICON.set(HICON(i.0));
        }
        NEUE_LEISTE.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        let klasse = w!("CommunityRGB-Tray");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(ablauf), lpszClassName: klasse, hInstance: ich, ..Default::default() });
        // Unsichtbares normales Fenster: reine Nachrichtenfenster erfahren nichts vom Neustart der Taskleiste
        let Ok(h) = CreateWindowExW(Default::default(), klasse, klasse, WS_OVERLAPPED, 0, 0, 0, 0, None, None, Some(ich), None) else { return };
        symbol(h, NIM_ADD);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
        symbol(h, NIM_DELETE);
    }
}

fn symbol(h: HWND, was: NOTIFY_ICON_MESSAGE) {
    let mut d = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: 1, uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP, uCallbackMessage: SYMBOL, hIcon: ICON.get(), ..Default::default()
    };
    TIPP.with_borrow(|t| t.encode_utf16().take(127).zip(&mut d.szTip).for_each(|(a, b)| *b = a));
    let _ = unsafe { Shell_NotifyIconW(was, &d) };
}

unsafe extern "system" fn ablauf(h: HWND, n: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match (n, l.0 as u32) {
        (SYMBOL, WM_LBUTTONUP) => oeffne(),
        (SYMBOL, WM_RBUTTONUP) => menue(h),
        (SYMBOL, WM_MOUSEMOVE) => tipp(h),
        (WM_DESTROY, _) => unsafe { PostQuitMessage(0) },
        _ if n == NEUE_LEISTE.get() && n != 0 => symbol(h, NIM_ADD),
        _ => return unsafe { DefWindowProcW(h, n, w, l) },
    }
    LRESULT(0)
}

/// "Headset: 80 %" für jedes eingeschaltete Funk-Gerät.
fn akkus(a: &Antwort) -> Vec<String> {
    a.geraete.iter().filter(|g| g.verbunden && !g.schlaeft).filter_map(|g| {
        Some(if g.laedt { t(&format!("{}: lädt", g.name)) } else { format!("{}: {} %", g.name, g.akku?) })
    }).collect()
}

/// Maus über dem Symbol: Akkustände nachsehen. Sonst bleibt der Prozess untätig.
fn tipp(h: HWND) {
    if GEFRAGT.get().is_some_and(|t| t.elapsed() < Duration::from_secs(10)) {
        return;
    }
    GEFRAGT.set(Some(Instant::now()));
    let mut zeilen = vec![TITEL.to_string()];
    if let Ok(a) = frage(&Anfrage::Status) {
        sprache::setze(a.einstellungen.sprache);
        zeilen.extend(akkus(&a));
    }
    let neu = zeilen.join("\n");
    if TIPP.replace(neu.clone()) != neu {
        symbol(h, NIM_MODIFY);
    }
}

fn oeffne() {
    unsafe {
        if let Ok(h) = FindWindowW(w!("Window Class"), &HSTRING::from(TITEL)) {
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            let _ = SetForegroundWindow(h);
            return;
        }
        let app = crate::programmordner().join(format!("{NAME}.exe"));
        ShellExecuteW(None, None, &HSTRING::from(app.as_path()), None, None, SW_SHOWNORMAL);
    }
}

fn menue(h: HWND) {
    let a = frage(&Anfrage::Status).ok();
    a.iter().for_each(|a| sprache::setze(a.einstellungen.sprache));
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let zeile = |art, nr, text: &str| _ = AppendMenuW(m, art, nr, &HSTRING::from(text));
        zeile(MF_STRING, 1, &t(&format!("{TITEL} öffnen")));
        let _ = SetMenuDefaultItem(m, 1, 0);
        zeile(MF_SEPARATOR, 0, "");
        match &a {
            Some(a) => {
                zeile(if a.einstellungen.dunkel { MF_STRING } else { MF_CHECKED }, 2, &t("Beleuchtung an"));
                akkus(a).iter().for_each(|z| zeile(MF_GRAYED, 0, z));
            }
            None => zeile(MF_GRAYED, 0, &t("Dienst läuft nicht")),
        }
        zeile(MF_SEPARATOR, 0, "");
        zeile(MF_STRING, 3, &t("Symbol ausblenden"));
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(h); // sonst schließt sich das Menü nicht beim Klick daneben
        let wahl = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, p.x, p.y, None, h, None);
        let _ = DestroyMenu(m);
        match wahl.0 {
            1 => oeffne(),
            2 => {
                if let Ok(a) = frage(&Anfrage::Status) {
                    let mut e = a.einstellungen;
                    e.dunkel = !e.dunkel;
                    let _ = frage(&Anfrage::Setzen(e));
                }
            }
            3 => _ = DestroyWindow(h),
            _ => {}
        }
    }
}
