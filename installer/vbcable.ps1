# Spatial3D - installation de VB-Cable (appelé par l'installateur, case « Installer VB-Cable »)
# Télécharge le pack officiel de VB-Audio, puis lance son installateur avec les droits administrateur.
# Code de sortie : 0 installé, 1 téléchargement impossible, 2 installateur introuvable, 3 refusé / annulé.
$ErrorActionPreference = 'Stop'
$dir = Join-Path $env:TEMP 'Spatial3D-vbcable'
try {
    if (Test-Path $dir) { Remove-Item $dir -Recurse -Force }
    New-Item -ItemType Directory $dir | Out-Null
    $zip = Join-Path $dir 'vbcable.zip'
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    Invoke-WebRequest -UseBasicParsing 'https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack45.zip' -OutFile $zip
    Expand-Archive $zip $dir -Force
} catch { exit 1 }

$setup = Join-Path $dir 'VBCABLE_Setup_x64.exe'
if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') {
    $arm = Get-ChildItem $dir -Filter '*arm64*.exe' | Select-Object -First 1
    if ($arm) { $setup = $arm.FullName }
}
if (-not (Test-Path $setup)) { exit 2 }
try {
    Start-Process -Verb RunAs -Wait -FilePath $setup -ArgumentList '-i', '-h'
} catch { exit 3 }
exit 0
