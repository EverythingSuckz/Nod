# Writes the winget manifest of a release, given the folder its installers were downloaded to.
param(
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][string]$Installers,
    [string]$Destination = (Join-Path $PSScriptRoot '..\target\winget')
)
$ErrorActionPreference = 'Stop'

New-Item -ItemType Directory -Force $Destination | Out-Null
$Destination = (Resolve-Path $Destination).Path
foreach ($template in Get-ChildItem (Join-Path $PSScriptRoot '..\installer\winget\*.yaml')) {
    $text = (Get-Content -Raw $template).Replace('{VERSION}', $Version)
    foreach ($arch in 'x64', 'arm64') {
        $hash = (Get-FileHash (Join-Path $Installers "Nod-windows-$arch-setup.exe") -Algorithm SHA256).Hash
        $text = $text.Replace("{SHA256-$($arch.ToUpper())}", $hash)
    }
    [IO.File]::WriteAllText((Join-Path $Destination $template.Name), $text)
}
winget validate --manifest $Destination --disable-interactivity
if ($LASTEXITCODE -ne 0) { throw 'winget did not accept the manifest.' }
"Manifest: $Destination"
