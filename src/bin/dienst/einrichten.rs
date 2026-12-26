//! Kopiert das Programm nach "Programme", richtet den Dienst ein und entfernt beides wieder. Braucht Adminrechte.
//! Andere Beleuchtungsprogramme bleiben unangetastet, dafür gibt es Anleitungen in der Oberfläche.
use gemeinsam::sprache::t;
use gemeinsam::{NAME, TITEL, VERSION};
use std::error::Error;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, ERROR_SERVICE_ALREADY_RUNNING};
use windows::Win32::System::Com::*;
use windows::Win32::System::ProcessStatus::EnumProcesses;
use windows::Win32::System::Services::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
use windows::core::{GUID, HSTRING, Interface, PWSTR};
use windows_registry::LOCAL_MACHINE;

type Erg<T> = Result<T, Box<dyn Error>>;

const DIENST: &str = "CommunityRGB-Dienst.exe";
const APP: &str = "CommunityRGB.exe";
const AUTOSTART: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn abmelden() -> String {
    format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{NAME}")
}

pub fn fuehre_aus(r: Erg<()>) {
    if let Err(e) = r {
        let text = format!("{}\n\n{e}", t("Das hat nicht geklappt:"));
        unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(TITEL), MB_ICONERROR) };
        std::process::exit(1);
    }
}

fn ordner(id: &GUID) -> Erg<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
        let text = p.to_string();
        CoTaskMemFree(Some(p.0 as _));
        Ok(text?.into())
    }
}

fn ziel() -> Erg<PathBuf> {
    Ok(ordner(&FOLDERID_ProgramFiles)?.join(TITEL))
}

fn verknuepfung() -> Erg<PathBuf> {
    Ok(ordner(&FOLDERID_CommonPrograms)?.join(format!("{TITEL}.lnk")))
}

pub fn einrichten() -> Erg<()> {
    let (von, ziel) = (crate::programmordner(), ziel()?);
    if !von.join(APP).exists() {
        return Err(t(&format!("{APP} fehlt. Bitte zuerst die ganze ZIP-Datei entpacken.")).into());
    }
    if von != ziel {
        halte_an(&ziel)?;
        std::fs::create_dir_all(&ziel)?;
        // Eine neue Version darf den Chip des Mainboards wieder suchen, siehe probe.rs
        let _ = std::fs::remove_file(ziel.join("daten").join("chipsuche"));
        for datei in [APP, DIENST, "LICENSE", "LIZENZEN.md", "LICENSE-LGPL-2.1.txt", "LIZENZEN-Rust.txt"] {
            let nach = ziel.join(datei);
            if von.join(datei).exists() {
                std::fs::copy(von.join(datei), &nach).map_err(|e| format!("{}: {e}", nach.display()))?;
                // Die Kopie soll nicht mehr als "aus dem Internet" gelten, das Setup wurde schon bestätigt
                let _ = std::fs::remove_file(format!("{}:Zone.Identifier", nach.display()));
            }
        }
    }
    let (app, dienst) = (ziel.join(APP), ziel.join(DIENST));
    richte_dienst_ein(&dienst)?;
    verknuepfe(&app)?;
    // Das Symbol neben der Uhr startet mit der Anmeldung
    LOCAL_MACHINE.create(AUTOSTART)?.set_string(NAME, format!("\"{}\" --tray", dienst.display()))?;
    let k = LOCAL_MACHINE.create(abmelden())?;
    for (name, wert) in [
        ("DisplayName", TITEL.to_string()),
        ("DisplayVersion", VERSION.into()),
        ("Publisher", TITEL.into()),
        ("DisplayIcon", app.display().to_string()),
        ("InstallLocation", ziel.display().to_string()),
        ("UninstallString", format!("\"{}\" --entfernen", dienst.display())),
    ] {
        k.set_string(name, wert)?;
    }
    k.set_u32("NoModify", 1)?;
    k.set_u32("NoRepair", 1)?;
    Ok(())
}

pub fn entfernen() -> Erg<()> {
    let ziel = ziel()?;
    halte_an(&ziel)?;
    unsafe {
        let m = OpenSCManagerW(None, None, SC_MANAGER_CONNECT)?;
        if let Ok(d) = OpenServiceW(m, &HSTRING::from(NAME), DELETE_RECHT) {
            let r = DeleteService(d);
            let _ = CloseServiceHandle(d);
            r?;
        }
        let _ = CloseServiceHandle(m);
    }
    let _ = std::fs::remove_file(verknuepfung()?);
    if let Ok(k) = LOCAL_MACHINE.options().read().write().open(AUTOSTART) {
        let _ = k.remove_value(NAME);
    }
    let _ = LOCAL_MACHINE.remove_tree(abmelden());
    // Ein laufendes Programm kann sich nicht selbst löschen, das macht cmd einen Moment später
    let cmd = ordner(&FOLDERID_System)?.join("cmd.exe");
    std::process::Command::new(cmd)
        .raw_arg(format!("/c ping -n 3 127.0.0.1 >nul & rmdir /s /q \"{}\"", ziel.display()))
        .creation_flags(CREATE_NO_WINDOW.0)
        .current_dir(ordner(&FOLDERID_Windows)?)
        .spawn()?;
    Ok(())
}

const DELETE_RECHT: u32 = 0x10000;

fn richte_dienst_ein(exe: &Path) -> Erg<()> {
    let name = HSTRING::from(NAME);
    let pfad = HSTRING::from(format!("\"{}\"", exe.display()));
    let titel = HSTRING::from(TITEL);
    unsafe {
        let m = OpenSCManagerW(None, None, SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE)?;
        let d = match OpenServiceW(m, &name, SERVICE_ALL_ACCESS) {
            Ok(d) => {
                ChangeServiceConfigW(d, SERVICE_WIN32_OWN_PROCESS, SERVICE_AUTO_START, SERVICE_ERROR_NORMAL, &pfad, None, None, None, None, None, &titel)?;
                d
            }
            Err(_) => CreateServiceW(m, &name, &titel, SERVICE_ALL_ACCESS, SERVICE_WIN32_OWN_PROCESS, SERVICE_AUTO_START, SERVICE_ERROR_NORMAL, &pfad, None, None, None, None, None)?,
        };
        let mut text: Vec<u16> = (t("Steuert die Beleuchtung von Tastatur, Maus, Mainboard, RAM und Grafikkarte.") + "\0").encode_utf16().collect();
        ChangeServiceConfig2W(d, SERVICE_CONFIG_DESCRIPTION, Some(&SERVICE_DESCRIPTIONW { lpDescription: PWSTR(text.as_mut_ptr()) } as *const _ as _))?;
        // Nach einem Absturz zweimal neu starten, danach nicht mehr
        let mut taten = [5000, 30000].map(|ms| SC_ACTION { Type: SC_ACTION_RESTART, Delay: ms }).to_vec();
        taten.push(SC_ACTION { Type: SC_ACTION_NONE, Delay: 0 });
        let f = SERVICE_FAILURE_ACTIONSW { dwResetPeriod: 3600, cActions: 3, lpsaActions: taten.as_mut_ptr(), ..Default::default() };
        ChangeServiceConfig2W(d, SERVICE_CONFIG_FAILURE_ACTIONS, Some(&f as *const _ as _))?;
        let start = StartServiceW(d, None);
        let _ = CloseServiceHandle(d);
        let _ = CloseServiceHandle(m);
        match start {
            Err(e) if e.code() != ERROR_SERVICE_ALREADY_RUNNING.to_hresult() => Err(t(&format!("Der Dienst startet nicht: {}", e.message())).into()),
            _ => Ok(()),
        }
    }
}

/// Hält den Dienst an und beendet alles, was aus dem Programmordner läuft.
fn halte_an(ziel: &Path) -> Erg<()> {
    unsafe {
        let m = OpenSCManagerW(None, None, SC_MANAGER_CONNECT)?;
        if let Ok(d) = OpenServiceW(m, &HSTRING::from(NAME), SERVICE_STOP | SERVICE_QUERY_STATUS) {
            let mut s = SERVICE_STATUS::default();
            let _ = ControlService(d, SERVICE_CONTROL_STOP, &mut s);
            let bis = Instant::now() + Duration::from_secs(10);
            while QueryServiceStatus(d, &mut s).is_ok() && s.dwCurrentState != SERVICE_STOPPED && Instant::now() < bis {
                std::thread::sleep(Duration::from_millis(100));
            }
            let _ = CloseServiceHandle(d);
        }
        let _ = CloseServiceHandle(m);

        let mut pids = vec![0u32; 8192];
        let mut n = 0;
        EnumProcesses(pids.as_mut_ptr(), (pids.len() * 4) as u32, &mut n)?;
        for pid in pids.into_iter().take(n as usize / 4).filter(|p| *p != std::process::id()) {
            let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) else { continue };
            let mut b = [0u16; 1024];
            let mut l = b.len() as u32;
            if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut l).is_ok()
                && Path::new(&String::from_utf16_lossy(&b[..l as usize])).parent() == Some(ziel)
            {
                let _ = TerminateProcess(h, 0);
                WaitForSingleObject(h, 5000);
            }
            let _ = CloseHandle(h);
        }
    }
    Ok(())
}

fn verknuepfe(exe: &Path) -> Erg<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_ALL)?;
        l.SetPath(&HSTRING::from(exe))?;
        l.SetDescription(&HSTRING::from(t("Beleuchtung und Geräte steuern")))?;
        l.cast::<IPersistFile>()?.Save(&HSTRING::from(verknuepfung()?.as_path()), true)?;
    }
    Ok(())
}
