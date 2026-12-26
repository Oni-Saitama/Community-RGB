//! Hell oder dunkel und die Akzentfarbe aus Windows, übernommen aus Focus Mixer.
use slint::Color;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;
use windows_registry::CURRENT_USER;

#[derive(Clone, Copy, PartialEq)]
pub struct Aussehen {
    pub dunkel: bool,
    pub akzent: Color,
    pub akzent_hover: Color,
    pub akzent_text: Color,
}

impl Aussehen {
    pub fn aktuell() -> Aussehen {
        let dunkel = CURRENT_USER.open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
            .and_then(|k| k.get_u32("AppsUseLightTheme")).is_ok_and(|v| v == 0);
        // Die Abstufungen der Akzentfarbe, je 4 Bytes: Hell 3, 2, 1, Grundton, Dunkel 1, 2, 3
        let palette = CURRENT_USER.open(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent")
            .and_then(|k| k.get_value("AccentPalette")).map(|v| v.to_vec()).unwrap_or_default();
        let ton = |i: usize, ersatz: u32| match palette.get(i * 4..i * 4 + 3) {
            Some(c) => Color::from_rgb_u8(c[0], c[1], c[2]),
            None => Color::from_argb_encoded(ersatz),
        };
        if dunkel {
            Aussehen { dunkel, akzent: ton(1, 0xFF4CC2FF), akzent_hover: ton(2, 0xFF47B1E8), akzent_text: ton(0, 0xFF99EBFF) }
        } else {
            Aussehen { dunkel, akzent: ton(4, 0xFF005FB8), akzent_hover: ton(5, 0xFF003E92), akzent_text: ton(5, 0xFF003E92) }
        }
    }

    /// Titelleiste mit Programmsymbol und in der Farbe des Fensters. Windows 10 kennt nur hell und dunkel.
    pub fn titelleiste(&self, h: HWND) {
        let dunkel = self.dunkel as i32;
        let farbe: u32 = if self.dunkel { 0x1A1514 } else { 0xF4ECE9 }; // wie Theme.page, als BGR
        unsafe {
            let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &dunkel as *const _ as _, 4);
            let _ = DwmSetWindowAttribute(h, DWMWA_CAPTION_COLOR, &farbe as *const _ as _, 4);
            let ich = GetModuleHandleW(None).unwrap_or_default().into();
            for (art, breite) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
                let px = GetSystemMetrics(breite);
                if let Ok(i) = LoadImageW(Some(ich), PCWSTR(1 as _), IMAGE_ICON, px, px, LR_SHARED) {
                    SendMessageW(h, WM_SETICON, Some(WPARAM(art as _)), Some(LPARAM(i.0 as _)));
                }
            }
        }
    }
}
