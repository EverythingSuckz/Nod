param(
    [string]$Destination = (Join-Path $PSScriptRoot '..\bin'),
    [switch]$NoBuild
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path

if (-not $NoBuild) {
    & (Join-Path $PSScriptRoot 'cargo.ps1') build --release
    if ($LASTEXITCODE -ne 0) { throw 'The release build failed.' }
}

New-Item -ItemType Directory -Force $Destination | Out-Null
$target = (Resolve-Path $Destination).Path
$programs = 'nod', 'nod-sign'

function Get-Running($name) {
    Get-Process -Name $name -ErrorAction Ignore | Where-Object { $_.Path -and (Split-Path $_.Path) -eq $target }
}

# nod-sign runs only while a commit waits for an answer, and closing Nod then would refuse it.
$waited = 0
while (Get-Running 'nod-sign') {
    if ($waited -eq 0) { 'A commit is waiting for an answer. Nod is replaced after that.' }
    if ($waited -ge 180) { throw 'A commit still waits for an answer. Nothing was replaced.' }
    Start-Sleep -Seconds 1
    $waited++
}

# A program that runs can be renamed but not overwritten, so git always finds one or the other.
foreach ($program in $programs) {
    $file = Join-Path $target "$program.exe"
    Remove-Item "$file.old" -Force -ErrorAction Ignore
    Copy-Item (Join-Path $root "target\release\$program.exe") "$file.new" -Force
    if (Test-Path $file) { Move-Item $file "$file.old" -Force }
    Move-Item "$file.new" $file
    "Replaced $program.exe"
}

if (-not (Get-Running 'nod-sign')) {
    Get-Running 'nod' | ForEach-Object {
        "Closing the old Nod window (pid $($_.Id))"
        Stop-Process -Id $_.Id -Force
        $_.WaitForExit(5000) | Out-Null
    }
}
foreach ($program in $programs) { Remove-Item (Join-Path $target "$program.exe.old") -Force -ErrorAction Ignore }
"Nod is deployed to $target"
