# Spatial3D - installation de VB-Cable (appelé par l'installateur, case « Installer VB-Cable »)
# Télécharge le pack officiel de VB-Audio (le plus récent connu : Pack46, pilote 3.5.2 du 31/10/2026,
# jusqu'à 16 canaux et ARM64 sous Windows 10/11 ; Pack45 en secours), puis lance son installateur
# avec les droits administrateur. VB-Cable n'est pas redistribué : toujours téléchargé chez VB-Audio.
# Code de sortie : 0 installé, 1 téléchargement impossible, 2 installateur introuvable, 3 refusé / annulé.
$ErrorActionPreference = 'Stop'
$dir = Join-Path $env:TEMP 'Spatial3D-vbcable'
try {
    if (Test-Path $dir) { Remove-Item $dir -Recurse -Force }
    New-Item -ItemType Directory $dir | Out-Null
    $zip = Join-Path $dir 'vbcable.zip'
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    $ok = $false
    foreach ($pack in 'VBCABLE_Driver_Pack46.zip', 'VBCABLE_Driver_Pack45.zip') {
        try {
            Invoke-WebRequest -UseBasicParsing "https://download.vb-audio.com/Download_CABLE/$pack" -OutFile $zip
            $ok = $true; break
        } catch { }
    }
    if (-not $ok) { exit 1 }
    Expand-Archive $zip $dir -Force
} catch { exit 1 }

# Pack46 : le même VBCABLE_Setup_x64.exe installe aussi le pilote ARM64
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
