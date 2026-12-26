# Community RGB

[English](README.md) | **Deutsch**

Steuert die Beleuchtung von Tastatur, Maus, Mainboard, RAM, Grafikkarte und LED-Strips vieler Hersteller in einem kleinen
Programm. Kostenlos, offen, ohne Konto und ohne Werbung. Es verschickt nie etwas von selbst.

![Übersicht aller Geräte](docs/uebersicht.png)

> [!WARNING]
> **Das ist eine Testversion.** Rund 1.460 Geräte sind eingebaut, aber erst 7 davon an echter Hardware bestätigt.
> Das Programm fragt, bevor es etwas an ein ungeprüftes Gerät schickt. Benutzung auf eigene Gefahr.

## Was es kann

- Eine Farbe oder ein Effekt für alles, oder jedes Gerät einzeln, bei Tastatur und Maus auch mehrere Effekte übereinander
- Abtastrate und DPI-Stufen, Akkustand von Funk-Headsets, Klangeinstellungen für MCHOSE-Headsets
- Dimmt die LEDs, wenn die Bildschirme ausgehen, und stellt sie danach wieder her
- Braucht wenig Speicher: rund 13 MB im Hintergrund, das Fenster nur, solange es offen ist
- Deutsch und Englisch

![Beleuchtung einer Tastatur](docs/tastatur.png)

## Einrichten

Du brauchst Windows 10 oder 11 (64 Bit).

1. `CommunityRGB.zip` unter [Releases](../../releases) herunterladen und ganz entpacken.
2. `CommunityRGB.exe` starten, auf **Einrichten** klicken und die Frage von Windows bestätigen.
3. Unter **Treiber und Hilfe** steht, ob ein Treiber fehlt und welche anderen Beleuchtungsprogramme stören.
   Community RGB verändert oder entfernt andere Programme nie.

Das Programm ist noch nicht signiert, deshalb zeigt Windows vielleicht eine blaue Warnung. Lade es nur von dieser Seite.
Wenn du ihm vertraust, klicke auf **Weitere Informationen** und dann auf **Trotzdem ausführen**.

Entfernen geht wie bei jedem Programm über die Windows-Einstellungen, Installierte Apps.

## Geräte

| Geräte | Geprüft |
|---|---|
| Corsair K70 LUX RGB, Sabre RGB Pro und Vengeance RGB (DDR4), ASUS ROG Strix Z370-E mit seinen LED-Anschlüssen, MSI RTX 3080 Ti Gaming X Trio, MCHOSE V9 Pro | ja |
| Tastaturen, Mäuse, Mauspads und Zubehör von Razer, Corsair, Logitech, SteelSeries und HyperX | noch nicht |
| 718 NVIDIA-Karten von ASUS, Colorful, EVGA, Gainward, Gigabyte, MSI, Palit und PNY | noch nicht |
| 140 AMD-Karten von ASRock, ASUS, Gigabyte, MSI, PowerColor und Sapphire, dazu die Intel Arc A770 | noch nicht |
| Mainboards von ASUS, MSI, Gigabyte und ASRock | noch nicht |
| RAM von Corsair, G.Skill, ADATA, Klevv, Team Group, Crucial, Kingston, HyperX, Patriot und Gigabyte | noch nicht |
| Akkustand von Funk-Headsets von SteelSeries, Corsair, HyperX und Logitech | noch nicht |
| USB-Geräte mit dem Windows-Standard „Dynamische Beleuchtung“ | noch nicht |

Nicht jedes Modell dieser Hersteller ist dabei. Die ganze Liste steht im Ordner [`geraete`](geraete).

## Kann etwas kaputtgehen?

Das ist unwahrscheinlich, aber bei ungeprüften Geräten kann es niemand ausschließen.

- Ungeprüfte Geräte bekommen keine Lichtbefehle, bis du auf **Ausprobieren** klickst.
- Bei Mainboard, RAM und Grafikkarte spricht das Programm nur bekannte Modelle an, und nur, wenn der Beleuchtungschip antwortet.
- Friert der PC in der ersten Minute nach dem Ausprobieren oder nach einer Änderung ein, schaltet das Programm das Gerät
  beim nächsten Start ab.
- Lüfter, Takt und Spannung fasst es nicht an.

## Dein Gerät fehlt oder ist ungeprüft?

![Anleitung für fehlende Geräte](docs/geraet-fehlt.png)

Öffne im Programm **Gerät fehlt?**. Dort geht es Schritt für Schritt weiter, bei unbekannten USB-Geräten mit Hilfe einer KI.
Schicke danach die gespeicherte Datei über das [Geräteformular](../../issues/new?template=device.yml). Meldungen über Geräte,
die schon richtig leuchten, helfen genauso, denn dann gelten sie als geprüft.

Etwas anderes klappt nicht? Dafür gibt es das [Fehlerformular](../../issues/new?template=bug.yml).

## Für Entwickler

Geschrieben in Rust mit [Slint](https://slint.dev). Mit [Rust](https://rustup.rs) und den Visual-C++-Build-Tools legt
`Bauen.ps1` das fertige Paket in den Ordner `dist`.

| Ordner | Inhalt |
|---|---|
| `src` | Einstellungen, Effekte und Gerätekatalog, gemeinsam für beide Programme |
| `src/bin/dienst` | Hintergrunddienst, Symbol neben der Uhr und Einrichtung |
| `src/bin/app`, `ui` | Das Fenster |
| `geraete` | Bekannte Geräte |
| `sprachen` | Englische Übersetzung |

- **Gleiches Protokoll wie ein bekanntes Gerät:** Datei in `geraete` anlegen oder eine Zeile in der passenden Datei unter
  `geraete/familien` ergänzen. Die Kennungen zeigt `CommunityRGB-Dienst.exe --geraete`, dieser Aufruf liest nur.
- **Neue Tastenanordnung:** Datei in `geraete/tasten` mit LED-Nummer, Lage und Beschriftung jeder Taste.
- **Neues Protokoll:** Treiber in `src/bin/dienst/geraete` schreiben und in `mod.rs` eintragen. Die Quelle gehört in das
  Feld `quelle`, ihre Lizenz muss zur GPL-3.0 passen.
- `"geprueft": true` heißt: Jemand hat es mit genau diesem Gerät bestätigt.
- `cargo test --release` prüft alle Gerätedateien und ob jeder Text übersetzt ist. Echte Geräte spricht es nicht an.
- `CommunityRGB.exe --demo assets/demo.json --fotos ordner` macht Bilder aller Seiten ohne Geräte.

## Lizenz

GPL-3.0-or-later, ohne Garantie. Viel Wissen über die Geräte stammt aus OpenRGB, OpenRazer, OpenLinkHub, HeadsetControl und
Solaar. Danke dafür! Alle Quellen stehen in [LIZENZEN.md](LIZENZEN.md).

Community RGB ist mit keinem der Hersteller verbunden. Alle Markennamen gehören ihren Besitzern.
