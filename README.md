# Community RGB

**English** | [Deutsch](README.de.md)

Controls the lighting of keyboards, mice, mainboards, RAM, graphics cards and LED strips from many makers in one small program.
Free, open source, no account, no ads. It never sends anything on its own.

![Overview of all devices](docs/overview.png)

*The pictures show example devices.*

> [!WARNING]
> **This is a test version.** About 1,460 devices are built in, but only 7 of them have been confirmed on real hardware.
> The program asks before it sends anything to an untested device. Use it at your own risk.

## What it can do

- One colour or effect for everything, or each device on its own, with several effects layered on keyboards and mice
- Polling rate and DPI steps, battery level of wireless headsets, sound settings of MCHOSE headsets
- Dims the LEDs when the monitors turn off, and brings them back afterwards
- Needs little memory: about 13 MB in the background, the window only uses memory while it is open
- English and German

![Lighting of a keyboard](docs/keyboard.png)

## Install

You need Windows 10 or 11 (64 bit).

1. Download `CommunityRGB.zip` from the [releases](../../releases) and extract all of it.
2. Start `CommunityRGB.exe`, click **Set up** and confirm the question from Windows.
3. **Drivers and help** shows whether a driver is missing and which other lighting programs get in the way.
   Community RGB never changes or removes other programs.

The program is not signed yet, so Windows may show a blue warning. Only download it from this page. If you trust it, click
**More info** and then **Run anyway**.

To uninstall, use Installed apps in the Windows settings, as for any other program.

## Devices

| Component | Makers |
|---|---|
| Keyboards | Corsair, HyperX, Logitech, Razer, SteelSeries |
| Mice | Corsair, HyperX, Logitech, Razer, SteelSeries |
| Mainboards | ASRock, ASUS, Gigabyte, MSI |
| LED strips on the mainboard | ASUS |
| RAM | ADATA, Corsair, Crucial, G.Skill, Gigabyte, HyperX, Kingston, Klevv, Patriot, Team Group |
| NVIDIA graphics cards | ASUS, Colorful, EVGA, Gainward, Gigabyte, MSI, NVIDIA, Palit, PNY |
| AMD graphics cards | ASRock, ASUS, Gigabyte, MSI, PowerColor, Sapphire |
| Intel graphics cards | Intel |
| Headsets | Corsair, HyperX, Logitech, MCHOSE, Razer, SteelSeries |
| Mouse mats and accessories | Corsair, HyperX, Logitech, Razer, SteelSeries |

USB devices with the Windows standard "Dynamic Lighting" are supported from any maker. Not every model is included, and most are not
tested yet. The full list is in the folder [`geraete`](geraete).

## Your device is missing or untested?

![Guide for missing devices](docs/missing-device.png)

Open **Device missing?** in the program. It guides you step by step, for unknown USB devices with the help of an AI.
Then send the saved file with the [device form](../../issues/new?template=device.yml). Reports about devices that already
work are just as useful, because then they count as tested.

Something else is broken? Use the [bug form](../../issues/new?template=bug.yml).

## For developers

Written in Rust with [Slint](https://slint.dev). With [Rust](https://rustup.rs) and the Visual C++ build tools, `Bauen.ps1`
puts the finished package into the folder `dist`. Code and comments are in German.

| Folder | Content |
|---|---|
| `src` | Settings, effects, device catalogue, shared by both programs |
| `src/bin/dienst` | Background service, tray icon and setup |
| `src/bin/app`, `ui` | The window |
| `geraete` | Known devices |
| `sprachen` | English translation |

- **Same protocol as a known device:** add a file in `geraete` or a line in the matching file in `geraete/familien`.
  `CommunityRGB-Dienst.exe --geraete` prints the ids, it only reads.
- **New key layout:** a file in `geraete/tasten` with LED number, position and label of every key.
- **New protocol:** write a driver in `src/bin/dienst/geraete` and add it to `mod.rs`. Name the source in the field `quelle`,
  its licence has to be compatible with GPL-3.0.
- `"geprueft": true` means that somebody confirmed it with exactly this device.
- `cargo test --release` checks all device files and whether every text is translated. It does not touch real devices.
- `CommunityRGB.exe --demo assets/demo.json --fotos folder` takes pictures of all pages without any devices.

## Licence

GPL-3.0-or-later, without any warranty. Much of the knowledge about the devices comes from OpenRGB, OpenRazer, OpenLinkHub,
HeadsetControl and Solaar. Thank you! All sources are listed in [LIZENZEN.md](LIZENZEN.md).

Community RGB is not affiliated with any of the makers. All trademarks belong to their owners.
