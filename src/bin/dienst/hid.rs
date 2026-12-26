//! Zugriff auf USB-HID-Geräte.
use crate::kanal::{Erg, Kanal};
use gemeinsam::katalog::Eintrag;
use std::ffi::c_void;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::HumanInterfaceDevice::*;
use windows::Win32::Devices::Properties::{DEVPKEY_Device_BusReportedDeviceDesc, DEVPKEY_Device_InstanceId, DEVPROPTYPE};
use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::DeviceIoControl;
use windows::core::{GUID, HSTRING, PCWSTR};

pub const HID: GUID = GUID::from_u128(0x4d1e55b2_f16f_11cf_88cb_001111000030);

/// Die Pfade aller angeschlossenen HID-Geräte in Kleinbuchstaben.
pub fn pfade() -> Vec<String> {
    let mut n = 0;
    let mut puffer = vec![];
    unsafe {
        if CM_Get_Device_Interface_List_SizeW(&mut n, &HID, PCWSTR::null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS {
            return vec![];
        }
        puffer.resize(n as usize, 0u16);
        if CM_Get_Device_Interface_ListW(&HID, PCWSTR::null(), &mut puffer, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS {
            return vec![];
        }
    }
    puffer.split(|c| *c == 0).filter(|p| !p.is_empty()).map(|p| String::from_utf16_lossy(p).to_lowercase()).collect()
}

/// Alle USB-Geräte mit ihren Schnittstellen, für den Bericht zum Beisteuern. Liest nur und lässt Seriennummern weg.
pub fn bericht() -> Vec<serde_json::Value> {
    let mut geraete: Vec<(String, String, Vec<serde_json::Value>)> = vec![];
    for p in pfade() {
        // Bluetooth-Geräte haben andere Pfade und heißen oft nach ihrem Besitzer
        let Some((usb, teil)) = zerlege(&p) else { continue };
        let Ok(h) = Hid::mit_rechten(&p, 0) else { continue };
        let zeile = serde_json::json!({ "teil": teil, "nutzung": h.nutzung(), "ein": h.ein, "aus": h.aus, "feature": h.caps.FeatureReportByteLength });
        match geraete.iter_mut().find(|g| g.0 == usb) {
            Some(g) => g.2.push(zeile),
            None => geraete.push((usb, name_laut_windows(&p).unwrap_or_default(), vec![zeile])),
        }
    }
    geraete.into_iter().map(|(usb, name, teile)| serde_json::json!({ "usb": usb, "name": name, "teile": teile })).collect()
}

/// Der Name, den Windows sich beim Einstecken gemerkt hat. Das Gerät selbst zu fragen dauert bei manchen Tastaturen fünf Sekunden.
fn name_laut_windows(pfad: &str) -> Option<String> {
    let text = |b: &[u16]| String::from_utf16_lossy(b.split(|c| *c == 0).next().unwrap_or_default()).trim().to_string();
    let mut name = None;
    unsafe {
        let (mut art, mut b, mut n) = (DEVPROPTYPE::default(), [0u16; 256], 512);
        let kennung = CM_Get_Device_Interface_PropertyW(&HSTRING::from(pfad), &DEVPKEY_Device_InstanceId, &mut art, Some(b.as_mut_ptr() as _), &mut n, 0);
        let mut knoten = 0;
        if kennung != CR_SUCCESS || CM_Locate_DevNodeW(&mut knoten, PCWSTR(b.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
            return None;
        }
        // Nach oben bis zum USB-Gerät selbst, die Schnittstellen dazwischen heißen oft anders
        for _ in 0..3 {
            if CM_Get_Parent(&mut knoten, knoten, 0) != CR_SUCCESS || CM_Get_Device_IDW(knoten, &mut b, 0) != CR_SUCCESS || !text(&b).to_uppercase().starts_with(r"USB\VID_") {
                break;
            }
            n = 512;
            if CM_Get_DevNode_PropertyW(knoten, &DEVPKEY_Device_BusReportedDeviceDesc, &mut art, Some(b.as_mut_ptr() as _), &mut n, 0) == CR_SUCCESS {
                name = Some(text(&b));
            }
        }
    }
    name
}

/// Kennung und Schnittstelle aus einem Pfad. Was danach kommt, kann eine Seriennummer sein.
fn zerlege(pfad: &str) -> Option<(String, String)> {
    let mitte = pfad.split('#').nth(1)?.strip_prefix("vid_")?;
    let (vid, rest) = mitte.split_once("&pid_")?;
    let (pid, teil) = rest.split_at_checked(4)?;
    Some((format!("{vid}:{pid}"), teil.to_string()))
}

/// "1b1c:1b33" wird zu "vid_1b1c&pid_1b33".
pub fn kennung(usb: &str) -> String {
    let (v, p) = usb.split_once(':').unwrap_or((usb, ""));
    format!("vid_{v}&pid_{p}").to_lowercase()
}

/// Mehrere Angaben mit Leerzeichen, auch nur der Anfang: "ff42:" ist die ganze Seite, "ff" jede Seite eines Herstellers.
fn passt(gesucht: &str, nutzung: &str) -> bool {
    gesucht.split(' ').any(|n| nutzung.starts_with(n))
}

pub struct Hid {
    pub kanal: Kanal,
    pub caps: HIDP_CAPS,
    aus: usize,
    ein: usize,
}

/// Seite und Nutzung für den Windows-Standard "Dynamische Beleuchtung"
pub const LAMPEN: &str = "0059:0001";

impl Hid {
    /// Öffnet das Gerät mit dieser Kennung; `teil` wählt die Schnittstelle, z. B. "&mi_01".
    pub fn oeffne(usb: &str, teil: &str) -> Erg<Hid> {
        let kennung = kennung(usb);
        let mut fehler = "Nicht angeschlossen".to_string();
        for pfad in pfade().iter().filter(|p| p.contains(&kennung) && p.contains(teil)) {
            match Hid::pfad(pfad) {
                Ok(h) => return Ok(h),
                Err(e) => fehler = e,
            }
        }
        Err(fehler)
    }

    /// Die im Katalog beschriebene Schnittstelle. Tastaturen und Mäuse öffnet Windows für Programme nicht zum Lesen
    /// und Schreiben. Einstellungen (Feature-Reports) gehen aber auch ohne diese Rechte.
    pub fn aus_katalog(e: &Eintrag) -> Erg<Hid> {
        let (usb, teil) = (kennung(e.usb.as_deref().unwrap_or_default()), e.teil.as_deref().unwrap_or_default());
        let mut fehler = "Nicht angeschlossen".to_string();
        for pfad in pfade().iter().filter(|p| p.contains(&usb) && p.contains(teil)) {
            match Hid::mit_rechten(pfad, 0) {
                // Eine Sammlung ohne Ausgabe und ohne Einstellungen nimmt keine Befehle an
                Ok(h) if e.nutzung.as_ref().is_none_or(|n| passt(n, &h.nutzung())) && h.caps.OutputReportByteLength + h.caps.FeatureReportByteLength > 0 => return Ok(Hid::pfad(pfad).unwrap_or(h)),
                Ok(_) => {}
                Err(f) => fehler = f,
            }
        }
        Err(fehler)
    }

    pub fn nutzung(&self) -> String {
        format!("{:04x}:{:04x}", self.caps.UsagePage, self.caps.Usage)
    }

    fn pfad(pfad: &str) -> Erg<Hid> {
        Hid::mit_rechten(pfad, GENERIC_READ.0 | GENERIC_WRITE.0)
    }

    pub fn mit_rechten(pfad: &str, rechte: u32) -> Erg<Hid> {
        unsafe {
            let h = CreateFileW(
                &HSTRING::from(pfad), rechte, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, None,
            ).map_err(|e| e.message())?;
            let kanal = Kanal::neu(h)?;
            let mut daten = PHIDP_PREPARSED_DATA::default();
            if !HidD_GetPreparsedData(h, &mut daten) {
                return Err("Gerät antwortet nicht".into());
            }
            let mut caps = HIDP_CAPS::default();
            let ok = HidP_GetCaps(daten, &mut caps);
            let _ = HidD_FreePreparsedData(daten);
            ok.ok().map_err(|e| e.message())?;
            Ok(Hid { kanal, caps, aus: caps.OutputReportByteLength as usize, ein: caps.InputReportByteLength as usize })
        }
    }

    pub fn schreibe(&self, report: u8, teile: &[&[u8]]) -> Erg<()> {
        let mut b = Vec::with_capacity(self.aus);
        b.push(report);
        teile.iter().for_each(|t| b.extend_from_slice(t));
        if b.len() > self.aus {
            return Err("Bericht zu lang".into());
        }
        b.resize(self.aus, 0);
        self.kanal.schreibe(&b, 1000)
    }

    /// Ein Bericht (Byte 0 = Report-Nummer) oder None bei Zeitüberschreitung. Immer mindestens 8 Bytes lang.
    pub fn lies(&self, ms: u32) -> Erg<Option<Vec<u8>>> {
        let mut b = vec![0; self.ein];
        let da = self.kanal.lies(&mut b, ms)?;
        b.resize(self.ein.max(8), 0);
        Ok(da.map(|_| b))
    }

    /// Schickt einen Feature-Report. Byte 0 ist die Report-Nummer, der Rest wird mit Nullen aufgefüllt.
    pub fn sende_feature(&self, daten: &[u8]) -> Erg<()> {
        let mut b = daten.to_vec();
        b.resize(b.len().max(self.caps.FeatureReportByteLength as usize), 0);
        if unsafe { HidD_SetFeature(self.kanal.handle(), b.as_ptr() as _, b.len() as u32) } { Ok(()) } else { Err(windows::core::Error::from_thread().message()) }
    }

    pub fn hole_feature(&self, report: u8) -> Erg<Vec<u8>> {
        let mut b = vec![0; self.caps.FeatureReportByteLength.max(1) as usize];
        b[0] = report;
        if unsafe { HidD_GetFeature(self.kanal.handle(), b.as_mut_ptr() as _, b.len() as u32) } { Ok(b) } else { Err(windows::core::Error::from_thread().message()) }
    }

    /// Manche Stecker antworten erst, nachdem einmal ihr Eingabe-Bericht gelesen wurde. Ob das klappt, ist egal.
    pub fn wecke_mit_eingabe(&self, report: u8) {
        let mut b = vec![0; self.ein.max(1)];
        b[0] = report;
        unsafe { HidD_GetInputReport(self.kanal.handle(), b.as_mut_ptr() as _, b.len() as u32) };
    }

    /// Wie viele Bytes das Gerät für diesen Feature-Report wirklich liefert.
    pub fn laenge_feature(&self, report: u8) -> Option<usize> {
        const IOCTL_HID_GET_FEATURE: u32 = 0xB0192;
        let mut b = vec![0u8; self.caps.FeatureReportByteLength as usize];
        *b.first_mut()? = report;
        let (p, n) = (b.as_mut_ptr() as *mut c_void, b.len() as u32);
        self.kanal.mit(1000, |h, ov| unsafe { DeviceIoControl(h, IOCTL_HID_GET_FEATURE, Some(p), n, Some(p), n, None, Some(ov)) }).ok().flatten()
    }

    /// Welcher Feature-Report zu welcher Gruppe (Nutzung der umschließenden Sammlung) auf dieser Seite gehört.
    pub fn berichte(&self, seite: u16) -> Vec<(u16, u8)> {
        let mut liste = vec![];
        unsafe {
            let mut daten = PHIDP_PREPARSED_DATA::default();
            if !HidD_GetPreparsedData(self.kanal.handle(), &mut daten) {
                return liste;
            }
            let mut n = self.caps.NumberFeatureValueCaps;
            let mut werte = vec![HIDP_VALUE_CAPS::default(); n as usize];
            if n > 0 && HidP_GetValueCaps(HidP_Feature, werte.as_mut_ptr(), &mut n, daten).is_ok() {
                liste.extend(werte.iter().take(n as usize).filter(|w| w.LinkUsagePage == seite).map(|w| (w.LinkUsage, w.ReportID)));
            }
            let mut n = self.caps.NumberFeatureButtonCaps;
            let mut knoepfe = vec![HIDP_BUTTON_CAPS::default(); n as usize];
            if n > 0 && HidP_GetButtonCaps(HidP_Feature, knoepfe.as_mut_ptr(), &mut n, daten).is_ok() {
                liste.extend(knoepfe.iter().take(n as usize).filter(|w| w.LinkUsagePage == seite).map(|w| (w.LinkUsage, w.ReportID)));
            }
            let _ = HidD_FreePreparsedData(daten);
        }
        liste
    }

    /// Name, wie ihn das Gerät selbst angibt.
    pub fn name(&self) -> String {
        let mut b = [0u16; 126];
        let ok = unsafe { HidD_GetProductString(self.kanal.handle(), b.as_mut_ptr() as _, size_of_val(&b) as u32) };
        if ok { String::from_utf16_lossy(b.split(|c| *c == 0).next().unwrap_or_default()).trim().to_string() } else { String::new() }
    }

    /// Sendet einen Befehl als Feature-Report und liest die Antwort (Byte 0 = Report-Nummer).
    pub fn feature(&self, befehl: &[u8]) -> Option<[u8; 65]> {
        let mut b = [0u8; 65];
        b[1..=befehl.len()].copy_from_slice(befehl);
        unsafe {
            if !HidD_SetFeature(self.kanal.handle(), b.as_ptr() as _, 65) {
                return None;
            }
            b.fill(0);
            HidD_GetFeature(self.kanal.handle(), b.as_mut_ptr() as _, 65).then_some(b)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bericht_ohne_seriennummer() {
        let p = r"\\?\hid#vid_1b1c&pid_1b33&mi_01&col02#7&geheim&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!(zerlege(p), Some(("1b1c:1b33".into(), "&mi_01&col02".into())));
        assert_eq!(zerlege(r"\\?\hid#{00001812-0000-1000-8000-00805f9b34fb}_dev_vid&02004c_pid&0220#9&1&0&0000#x"), None);
    }
}
