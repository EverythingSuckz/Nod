# Builds the installer for the kind of processor the programs were built for.
param(
    [string]$Destination = (Join-Path $PSScriptRoot '..\target\installer'),
    [string]$Version,
    [switch]$NoBuild
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path

if (-not $Version) {
    $cargo = Get-Content -Raw (Join-Path $root 'Cargo.toml')
    if ($cargo -notmatch '(?ms)^\[workspace\.package\].*?^version = "([^"]+)"') { throw 'Cargo.toml has no version.' }
    $Version = $Matches[1]
}

$iscc = @(
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
    (Get-Command ISCC.exe -ErrorAction Ignore).Source
) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup 6 was not found. Install it with: winget install JRSoftware.InnoSetup' }

if (-not $NoBuild) {
    & (Join-Path $PSScriptRoot 'cargo.ps1') build --release --locked --manifest-path (Join-Path $root 'Cargo.toml')
    if ($LASTEXITCODE -ne 0) { throw 'The release build failed.' }
}
$programs = Join-Path $root 'target\release'
& (Join-Path $PSScriptRoot 'notices.ps1') -For pc

$header = [IO.File]::ReadAllBytes((Join-Path $programs 'nod.exe'))
$arch = switch ([BitConverter]::ToUInt16($header, [BitConverter]::ToInt32($header, 0x3C) + 4)) {
    0x8664 { 'x64' }
    0xAA64 { 'arm64' }
    default { throw 'nod.exe is for a kind of processor the installer does not know.' }
}

$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$runtime = & $vswhere -products * -property installationPath |
    ForEach-Object { Get-Item (Join-Path $_ "VC\Redist\MSVC\*\$arch\Microsoft.VC*.CRT\vcruntime140.dll") -ErrorAction Ignore } |
    Sort-Object { $_.VersionInfo.FileVersionRaw } -Descending | Select-Object -First 1
if (-not $runtime) { throw "vcruntime140.dll for $arch was not found in the Visual Studio Build Tools." }

New-Item -ItemType Directory -Force $Destination | Out-Null
$Destination = (Resolve-Path $Destination).Path
& $iscc /Qp "/O$Destination" "/DAppVersion=$Version" "/DArch=$arch" "/DPrograms=$programs" "/DRuntime=$($runtime.FullName)" (Join-Path $root 'installer\nod.iss')
if ($LASTEXITCODE -ne 0) { throw 'Inno Setup failed.' }
$setup = Join-Path $Destination "Nod-windows-$arch-setup.exe"
"Installer: $setup ({0:n1} MB)" -f ((Get-Item $setup).Length / 1MB)
