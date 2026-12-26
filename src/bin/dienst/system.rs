//! Was im PC steckt, ohne etwas anzufassen: Mainboard, Prozessor und RAM-Riegel.
use windows::Win32::System::SystemInformation::{GetSystemFirmwareTable, RSMB};
use windows_registry::LOCAL_MACHINE;

fn hardware(schluessel: &str, wert: &str) -> String {
    LOCAL_MACHINE.open(format!(r"HARDWARE\DESCRIPTION\System\{schluessel}")).and_then(|k| k.get_string(wert)).unwrap_or_default().trim().to_string()
}

pub fn mainboard() -> String {
    hardware("BIOS", "BaseBoardProduct")
}

pub fn mainboard_hersteller() -> String {
    hardware("BIOS", "BaseBoardManufacturer")
}

pub fn intel() -> bool {
    hardware(r"CentralProcessor\0", "VendorIdentifier") == "GenuineIntel"
}

/// Teilenummern der eingebauten RAM-Riegel, wie sie das BIOS meldet.
pub fn ram() -> Vec<String> {
    unsafe {
        let n = GetSystemFirmwareTable(RSMB, 0, None);
        let mut b = vec![0; n as usize];
        GetSystemFirmwareTable(RSMB, 0, Some(&mut b));
        teilenummern(b.get(8..).unwrap_or_default())
    }
}

/// SMBIOS: Jeder Eintrag hat einen festen Teil (Byte 1 = Länge) und danach Texte, die mit zwei Nullen enden.
fn teilenummern(mut t: &[u8]) -> Vec<String> {
    let mut liste = vec![];
    while t.len() > 4 && t[1] as usize >= 4 && t.len() > t[1] as usize {
        let (fest, rest) = t.split_at(t[1] as usize);
        let Some(ende) = rest.windows(2).position(|w| w == [0, 0]) else { break };
        // Eintrag 17 ist ein Speicherplatz, Byte 0x1A nennt die Nummer des Textes mit der Teilenummer
        if fest[0] == 17 && fest.len() > 0x1A && fest[0x1A] > 0 {
            if let Some(s) = rest[..ende].split(|c| *c == 0).nth(fest[0x1A] as usize - 1) {
                liste.push(String::from_utf8_lossy(s).trim().to_string());
            }
        }
        t = &rest[ende + 2..];
    }
    liste
}

#[cfg(test)]
mod tests {
    #[test]
    fn liest_teilenummern() {
        let mut t = vec![1, 4, 0, 0, 0, 0];
        let mut fest = vec![0u8; 0x1B];
        (fest[0], fest[1], fest[0x1A]) = (17, 0x1B, 2);
        t.extend(&fest);
        t.extend(b"Corsair\0CMR16GX4M2C3200C16 \0\0");
        assert_eq!(super::teilenummern(&t), ["CMR16GX4M2C3200C16"]);
        // Abgeschnittene Tabellen dürfen nichts kaputt machen
        for n in 0..t.len() {
            super::teilenummern(&t[..n]);
        }
    }
}
