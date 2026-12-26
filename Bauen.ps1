# Baut Community RGB und legt das fertige Paket nach dist\CommunityRGB.zip.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
# Rust schreibt für Fehlermeldungen Dateipfade ins Programm. Ohne diese Ersetzung stünde der Windows-Name darin
cargo build --release --config "target.x86_64-pc-windows-msvc.rustflags=['--remap-path-prefix=$env:USERPROFILE=~', '--remap-path-prefix=$PSScriptRoot=.']"
if ($LASTEXITCODE) { throw 'Bauen fehlgeschlagen' }
foreach ($exe in 'CommunityRGB', 'CommunityRGB-Dienst') {
    $roh = [IO.File]::ReadAllBytes("$PSScriptRoot\target\release\$exe.exe")
    foreach ($art in 'iso-8859-1', 'utf-16') {
        if ([Text.Encoding]::GetEncoding($art).GetString($roh) -match "Users[\\/]+$([regex]::Escape($env:USERNAME))") { throw "$exe.exe enthält den Windows-Namen" }
    }
}

$ordner = "$PSScriptRoot\dist\CommunityRGB"
New-Item -ItemType Directory -Force $ordner | Out-Null
Copy-Item target\release\CommunityRGB.exe, target\release\CommunityRGB-Dienst.exe, LICENSE, LIZENZEN.md, README.md, README.de.md $ordner -Force
Copy-Item module\LICENSE-LGPL-2.1.txt $ordner -Force

# Die Lizenztexte aller Rust-Bibliotheken, die im Programm stecken
$drin = cargo tree --edges normal --prefix none --format '{p}' --target x86_64-pc-windows-msvc | ForEach-Object { ($_ -split ' ')[0..1] -join ' ' } | Sort-Object -Unique
$pakete = (cargo metadata --format-version 1 --locked | Out-String | ConvertFrom-Json).packages | Where-Object { $_.source -and $drin -contains "$($_.name) v$($_.version)" } | Sort-Object name
$texte = [ordered]@{}
foreach ($p in $pakete) {
    $dateien = Get-ChildItem (Split-Path $p.manifest_path) -File | Where-Object Name -match '^(LICEN[SC]E|COPYING|NOTICE)'
    if (-not $dateien) { $texte["(ohne eigene Datei, Lizenz laut Paket: $($p.license))"] += @("$($p.name) $($p.version)") }
    foreach ($d in $dateien) { $texte[[IO.File]::ReadAllText($d.FullName).Trim()] += @("$($p.name) $($p.version)") }
}
$aus = foreach ($t in $texte.Keys) { ('=' * 80), ($texte[$t] -join ', '), ('-' * 80), $t, '' }
[IO.File]::WriteAllLines("$ordner\LIZENZEN-Rust.txt", [string[]]$aus)

Compress-Archive "$ordner\*" "$PSScriptRoot\dist\CommunityRGB.zip" -Force
Get-ChildItem $ordner, "$PSScriptRoot\dist\CommunityRGB.zip" -File | Select-Object Name, @{ n = 'KB'; e = { [int]($_.Length / 1KB) } }
