//! Ein Windows-Tongerät (Kopfhörer oder Mikrofon): Lautstärke, Standardgerät und Klangtreiber. Windows speichert alles selbst.
use std::cell::RefCell;
use windows::Win32::Devices::FunctionDiscovery::PKEY_DeviceInterface_FriendlyName;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::StructuredStorage::{InitPropVariantFromCLSID, PROPVARIANT};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, PCWSTR, Result};

/// Eine Einstellung des C-Media-Klangtreibers. Die Kennungen stehen in dessen Datei CM2025_BLK2025GHS_Ext.inf.
#[derive(Clone, Copy)]
pub struct Klangwert(GUID, GUID, u32);

const ENDE: GUID = GUID::from_u128(0x9C97FB8F_7C45_4EF3_A5A8_67D0AC630E8F);
const MITTE: GUID = GUID::from_u128(0x4C6C316B_C24F_421C_A266_690540CABD11);
const ANFANG: GUID = GUID::from_u128(0xC31A35A5_22EC_425E_9B74_B64700F067DA);
const RAUM: GUID = GUID::from_u128(0xC020CDBF_756F_4B6D_9031_BE6E20CF1C9F);
const EXTRAS: GUID = GUID::from_u128(0x5E96E4D9_FF2C_4D84_9BD6_FE10CF815009);
const EQ: GUID = GUID::from_u128(0xBD341FFB_9FD1_4ED4_8159_7999D546EA8A);
const STIMME: GUID = GUID::from_u128(0x3BC6329A_2397_4FF3_92F5_2CD9894BB889);

pub const EQ_AN: Klangwert = Klangwert(MITTE, EQ, 0);
pub const fn eq_band(nr: u32) -> Klangwert {
    Klangwert(MITTE, EQ, nr + 1)
}
const AUSGLEICH_AN: Klangwert = Klangwert(MITTE, EXTRAS, 9);
const AUSGLEICH_ART: Klangwert = Klangwert(MITTE, EXTRAS, 11);
const HOEHEN_AN: Klangwert = Klangwert(ANFANG, EXTRAS, 0);
const HOEHEN_STAERKE: Klangwert = Klangwert(ANFANG, EXTRAS, 1);
const STIMMEN_AN: Klangwert = Klangwert(ANFANG, EXTRAS, 2);
const STIMMEN_STAERKE: Klangwert = Klangwert(ANFANG, EXTRAS, 3);
const RAUM_AN: Klangwert = Klangwert(ENDE, RAUM, 0);
const RAUM_GROESSE: Klangwert = Klangwert(ENDE, RAUM, 2);
const RAUM_ART: Klangwert = Klangwert(ENDE, RAUM, 5);
const RAUM_ALLE: Klangwert = Klangwert(ENDE, GUID::from_u128(0x31AF2432_4E37_47C5_9785_9D9529E07129), 0);
const GRENZE_AN: Klangwert = Klangwert(ENDE, GUID::from_u128(0x9287D038_9DDE_4472_9509_D1EE9371C1D6), 0);
const RAUSCHEN_AN: Klangwert = Klangwert(MITTE, GUID::from_u128(0xD9D2C54D_289D_4BF2_8BEF_3270C977AE33), 1);
const LUEFTER_AN: Klangwert = Klangwert(MITTE, GUID::from_u128(0xB1132012_70C8_49CF_B860_E34ADA163170), 0);
const UEBERSTEUERN_AN: Klangwert = Klangwert(ENDE, GUID::from_u128(0x540CEEEB_FC13_4001_87DA_4E9FE93B4990), 0);
const VERZERRER_AN: Klangwert = Klangwert(MITTE, STIMME, 2);
const VERZERRER_ART: Klangwert = Klangwert(MITTE, STIMME, 3);

/// Eine Auswahl: gespeicherter Wert je Text
pub type Auswahl = (Klangwert, &'static [(&'static str, i32)]);

/// Ein Schalter auf der Headset-Seite. karte: 0 = Klang, 1 = Raumklang, 2 = Mikrofon
pub struct Schalter {
    pub karte: i32,
    pub titel: &'static str,
    pub text: &'static str,
    pub an: Klangwert,
    /// Stärke von 1 bis 10
    pub staerke: Option<Klangwert>,
    pub wahl: &'static [Auswahl],
}

const fn schalter(karte: i32, titel: &'static str, text: &'static str, an: Klangwert) -> Schalter {
    Schalter { karte, titel, text, an, staerke: None, wahl: &[] }
}

pub const SCHALTER: &[Schalter] = &[
    Schalter { staerke: Some(HOEHEN_STAERKE), ..schalter(0, "Mehr Höhen", "Macht den Ton klarer, zu viel klingt scharf", HOEHEN_AN) },
    Schalter { staerke: Some(STIMMEN_STAERKE), ..schalter(0, "Stimmen hervorheben", "Für Filme und Gespräche", STIMMEN_AN) },
    Schalter { wahl: &[(AUSGLEICH_ART, &[("Musik", 0), ("Gespräche", 1)])], ..schalter(0, "Gleichmäßige Lautstärke", "Leises wird lauter, Lautes leiser", AUSGLEICH_AN) },
    schalter(0, "Lautstärke begrenzen", "Dämpft dauerhaft sehr lauten Ton", GRENZE_AN),
    Schalter {
        wahl: &[(RAUM_ART, &[("Spiel und Musik", 0), ("Film", 1)]), (RAUM_GROESSE, &[("Klein", 2), ("Mittel", 1), ("Groß", 0)])],
        ..schalter(1, "Virtueller 7.1-Klang", "Für Filme und Spiele mit Geschichte, nicht für Shooter", RAUM_AN)
    },
    schalter(1, "Stereo auf alle Seiten verteilen", "Für Musik und Videos, wirkt nur mit 7.1-Klang", RAUM_ALLE),
    schalter(2, "KI-Rauschfilter", "Filtert Tastatur und Hintergrund heraus", RAUSCHEN_AN),
    schalter(2, "Dauergeräusche dämpfen", "Zum Beispiel Lüfter oder Klimaanlage", LUEFTER_AN),
    schalter(2, "Übersteuern verhindern", "Wenn du laut sprichst", UEBERSTEUERN_AN),
    Schalter { wahl: &[(VERZERRER_ART, &[("Monster", 0), ("Cartoon", 1), ("Mann", 2), ("Frau", 3)])], ..schalter(2, "Stimme verstellen", "Die anderen hören dich verändert", VERZERRER_AN) },
];

pub const BAENDER: [&str; 10] = ["31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];
pub const VORLAGEN: [(&str, [i32; 10]); 6] = [
    ("Neutral", [0; 10]),
    ("Schritte", [-4, -4, -2, 0, 1, 2, 4, 4, 2, 0]),
    ("Bass", [6, 5, 3, 1, 0, 0, 0, 0, 0, 0]),
    ("Viel Bass", [5, 5, 3, 0, -3, -3, -3, -3, -3, -3]),
    ("Musik", [4, 3, 1, 0, -1, 0, 1, 2, 3, 3]),
    ("Stimmen", [-3, -3, -1, 1, 3, 4, 4, 2, 0, -1]),
];

// Nicht offiziell beschrieben, aber seit Windows 7 unverändert. Es zählt nur die Reihenfolge der Methoden.
#[windows_core::interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn get_mix_format(&self) -> HRESULT;
    fn get_device_format(&self) -> HRESULT;
    fn reset_device_format(&self) -> HRESULT;
    fn set_device_format(&self) -> HRESULT;
    fn get_processing_period(&self) -> HRESULT;
    fn set_processing_period(&self) -> HRESULT;
    fn get_share_mode(&self) -> HRESULT;
    fn set_share_mode(&self) -> HRESULT;
    fn get_property_value(&self) -> HRESULT;
    fn set_property_value(&self) -> HRESULT;
    fn set_default_endpoint(&self, id: PCWSTR, role: i32) -> HRESULT;
}
const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

pub struct Ton {
    geraet: IMMDevice,
    laut: IAudioEndpointVolume,
    fluss: EDataFlow,
    id: String,
    speicher: RefCell<Vec<(GUID, Option<IPropertyStore>)>>,
}

fn aufzaehler() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

fn kennung(g: &IMMDevice) -> Result<String> {
    unsafe {
        let p = g.GetId()?;
        let text = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        Ok(text)
    }
}

impl Ton {
    /// Sucht das angeschlossene Gerät, dessen Treibername den Text enthält.
    pub fn finde(name: &str, mikrofon: bool) -> Option<Ton> {
        let fluss = if mikrofon { eCapture } else { eRender };
        unsafe {
            let liste = aufzaehler().ok()?.EnumAudioEndpoints(fluss, DEVICE_STATE_ACTIVE).ok()?;
            (0..liste.GetCount().ok()?).filter_map(|i| liste.Item(i).ok()).find_map(|geraet| {
                let titel = geraet.OpenPropertyStore(STGM_READ).ok()?.GetValue(&PKEY_DeviceInterface_FriendlyName).ok()?.to_string();
                if !titel.to_lowercase().contains(&name.to_lowercase()) {
                    return None;
                }
                Some(Ton { laut: geraet.Activate(CLSCTX_ALL, None).ok()?, id: kennung(&geraet).ok()?, geraet, fluss, speicher: Default::default() })
            })
        }
    }

    /// 0 bis 100
    pub fn lautstaerke(&self) -> i32 {
        unsafe { self.laut.GetMasterVolumeLevelScalar() }.map_or(0, |v| (v * 100.0).round() as i32)
    }
    pub fn setze_lautstaerke(&self, v: i32) {
        let _ = unsafe { self.laut.SetMasterVolumeLevelScalar(v.clamp(0, 100) as f32 / 100.0, std::ptr::null()) };
    }
    pub fn stumm(&self) -> bool {
        unsafe { self.laut.GetMute() }.is_ok_and(|b| b.as_bool())
    }
    pub fn setze_stumm(&self, an: bool) {
        let _ = unsafe { self.laut.SetMute(an, std::ptr::null()) };
    }

    pub fn ist_standard(&self) -> bool {
        aufzaehler().and_then(|a| kennung(&unsafe { a.GetDefaultAudioEndpoint(self.fluss, eConsole) }?)).is_ok_and(|id| id == self.id)
    }
    /// Macht das Gerät zum Standard, auch für Gespräche. Windows bietet dafür keine offizielle Schnittstelle an.
    pub fn werde_standard(&self) {
        let id = HSTRING::from(&self.id);
        unsafe {
            if let Ok(p) = CoCreateInstance::<_, IPolicyConfig>(&POLICY_CONFIG, None, CLSCTX_ALL) {
                (0..3).for_each(|rolle| _ = p.set_default_endpoint(PCWSTR(id.as_ptr()), rolle));
            }
        }
    }

    /// None, wenn der Klangtreiber fehlt.
    pub fn lies(&self, w: Klangwert) -> Option<i32> {
        let v = unsafe { self.speicher(w.0)?.GetValue(&PROPERTYKEY { fmtid: w.1, pid: w.2 }) }.ok()?;
        // Nie geschriebene Werte sind leer
        u32::try_from(&v).ok().map(|v| v as i32).or_else(|| i32::try_from(&v).ok())
    }

    pub fn setze(&self, w: Klangwert, wert: i32) {
        if let Some(s) = self.speicher(w.0) {
            let _ = unsafe { s.SetValue(&PROPERTYKEY { fmtid: w.1, pid: w.2 }, &PROPVARIANT::from(wert as u32)).and_then(|_| s.Commit()) };
        }
    }

    /// Kopfhörer-Klang auf die Werkseinstellung des Treibers. Das Mikrofon bleibt, wie es ist.
    pub fn setze_zurueck(&self) {
        for w in [EQ_AN, HOEHEN_AN, STIMMEN_AN, AUSGLEICH_AN, AUSGLEICH_ART, RAUM_AN, RAUM_ART, RAUM_ALLE].into_iter().chain((0..10).map(eq_band)) {
            self.setze(w, 0);
        }
        for (w, wert) in [(HOEHEN_STAERKE, 3), (STIMMEN_STAERKE, 3), (RAUM_GROESSE, 1), (GRENZE_AN, 1)] {
            self.setze(w, wert);
        }
    }

    /// Öffnet die Benutzer-Einstellungen eines Klangfilters, das geht ab Windows 11.
    fn speicher(&self, bereich: GUID) -> Option<IPropertyStore> {
        if let Some((_, s)) = self.speicher.borrow().iter().find(|s| s.0 == bereich) {
            return s.clone();
        }
        let s = unsafe {
            InitPropVariantFromCLSID(&bereich).and_then(|v| self.geraet.Activate::<IAudioSystemEffectsPropertyStore>(CLSCTX_ALL, Some(&v))).and_then(|fx| fx.OpenUserPropertyStore(STGM_READWRITE.0)).ok()
        };
        self.speicher.borrow_mut().push((bereich, s.clone()));
        s
    }
}
