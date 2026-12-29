//! Welche Programme gerade laufen.
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::ProcessStatus::EnumProcesses;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::core::PWSTR;

/// Dateinamen in Kleinbuchstaben. Leer, wenn Windows keine Auskunft gibt.
pub fn laufende() -> Vec<String> {
    let mut pids = vec![0u32; 8192];
    let mut n = 0;
    unsafe {
        if EnumProcesses(pids.as_mut_ptr(), (pids.len() * 4) as u32, &mut n).is_err() {
            return vec![];
        }
        pids.into_iter().take(n as usize / 4).filter_map(|pid| {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut b = [0u16; 1024];
            let mut l = b.len() as u32;
            let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut l).is_ok();
            let _ = CloseHandle(h);
            ok.then(|| String::from_utf16_lossy(&b[..l as usize]).rsplit('\\').next().unwrap_or_default().to_lowercase())
        }).collect()
    }
}
