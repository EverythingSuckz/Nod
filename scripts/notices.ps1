# Writes the notices of the libraries that ship with Nod. Run it again when one changes.
param([ValidateSet('pc', 'phone')][string[]]$For = @('pc', 'phone'))
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path

$utf8 = [Text.UTF8Encoding]::new($false, $true)
function Get-Text([byte[]]$bytes) {
    $text = try { $utf8.GetString($bytes) } catch { [Text.Encoding]::Latin1.GetString($bytes) }
    # No more than one empty line in a row, so that two of them only stand between notices.
    ($text.Replace("`r", '') -replace "[`f\uFEFF]", '' -replace '[ \t]+(?=\n)', '' -replace '\n{3,}', "`n`n").Trim()
}
function Read-Text($file) { Get-Text ([IO.File]::ReadAllBytes($file)) }
function Get-Plain($text) { ($text -replace '\s+', ' ').Trim().ToLowerInvariant() }
function Get-Terms($text) { if ((Get-Plain $text) -match 'terms and conditions for use.*end of terms and conditions') { $Matches[0] } }

$apache = Read-Text (Join-Path $root 'LICENSE-APACHE')
$apacheTerms = Get-Terms $apache
$mit = Read-Text (Join-Path $root 'LICENSE-MIT')
$marks = [ordered]@{
    'MIT'               = 'permission is hereby granted, free of charge'
    'Apache-2.0'        = 'apache license'
    'BSD'               = 'redistribution and use in source and binary forms'
    'ISC'               = 'permission to use, copy, modify, and/or distribute'
    'Zlib'              = "this software is provided 'as-is'"
    'Unicode-3.0'       = 'unicode license v3'
    'CDLA-Permissive'   = 'community data license agreement'
}
$named = '^(licen[sc]e|copying|copyright|notice)'

function Add-Notice($notices, $name, $text) {
    if ((Get-Terms $text) -eq $apacheTerms) { $text = $apache }
    $key = Get-Plain $text
    if (-not $notices.Contains($key)) { $notices[$key] = @{ Text = $text; Names = [Collections.Generic.SortedSet[string]]::new([StringComparer]::OrdinalIgnoreCase) } }
    [void]$notices[$key].Names.Add($name)
}

function Write-Notices($notices, $intro, $file) {
    $parts = @($intro) + @($notices.Values | Sort-Object { @($_.Names)[0] } | ForEach-Object { "$(@($_.Names) -join ', ')`n$('=' * 72)`n$($_.Text)" })
    New-Item -ItemType Directory -Force (Split-Path $file) | Out-Null
    [IO.File]::WriteAllText($file, ($parts -join "`n`n`n") + "`n")
    '{0}: {1} notices, {2:n0} KB' -f $file, $notices.Count, ((Get-Item $file).Length / 1KB)
}

function Add-Crate($notices, $crate) {
    $name = "$($crate.name) $($crate.version)"
    $folder = Split-Path $crate.manifest_path
    $files = Get-ChildItem $folder -Recurse -File | Where-Object {
        $_.Name -match $named -and $_.FullName.Substring($folder.Length) -notmatch '[\\/][^\\/]*(tests|examples|benches)[\\/]'
    }
    $texts = @($files | ForEach-Object {
        $text = Read-Text $_.FullName
        $plain = Get-Plain $text
        [pscustomobject]@{ Text = $text; Outer = $_.DirectoryName -eq $folder; Kinds = @($marks.Keys | Where-Object { $plain.Contains($marks[$_]) }) }
    })
    # Where a library lets others choose its licence, the first of these that it offers.
    $choice = $null
    if ($crate.license -notmatch ' AND ') { $choice = $marks.Keys | Where-Object { $crate.license -match "\b$_\b" } | Select-Object -First 1 }
    $outer = @($texts | Where-Object Outer)
    $own = @($outer | Where-Object { -not $choice -or $_.Kinds -contains $choice })
    if (-not $own) { $own = @($outer | Where-Object Kinds) }
    if ($own) {
        $own | ForEach-Object { Add-Notice $notices $name $_.Text }
    } elseif ($choice -eq 'MIT') {
        $by = @($crate.authors -replace '\s*<.*>') -join ', '
        Add-Notice $notices $name ($mit -replace 'Copyright \(c\).*', "Copyright (c) $by")
    } elseif ($choice -eq 'Apache-2.0') {
        Add-Notice $notices $name $apache
    } else {
        throw "$name ($($crate.license)) comes without its licence."
    }
    # Notices without a licence of their own, and code of others inside the library.
    $texts | Where-Object { -not $_.Kinds -or -not $_.Outer } | ForEach-Object { Add-Notice $notices $name $_.Text }
}

if ($For -contains 'pc') {
    $target = (rustc -vV | Select-String '^host: (.+)').Matches.Groups[1].Value
    $manifest = Join-Path $root 'Cargo.toml'
    $crates = @{}
    (cargo metadata --manifest-path $manifest --locked --format-version 1 --filter-platform $target | ConvertFrom-Json).packages |
        ForEach-Object { $crates["$($_.name) v$($_.version)"] = $_ }
    if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed.' }
    $shipped = cargo tree --manifest-path $manifest --locked -p nod-app -p nod-sign -e normal --target $target --prefix none --format '{p}' |
        Where-Object { $_ -and $_ -notmatch '\(proc-macro\)' } | ForEach-Object { ($_ -split ' ')[0..1] -join ' ' } | Sort-Object -Unique
    if ($LASTEXITCODE -ne 0) { throw 'cargo tree failed.' }
    $notices = [ordered]@{}
    Add-Notice $notices 'Rust standard library' ($mit -replace 'Copyright \(c\).*', 'Copyright (c) The Rust Project Contributors')
    $shipped | ForEach-Object { $crates[$_] } | Where-Object source | ForEach-Object { Add-Crate $notices $_ }
    Write-Notices $notices 'Nod for Windows contains the software below.' (Join-Path $root 'installer\NOTICES.txt')
}

if ($For -contains 'phone') {
    $gradle = if ($env:GRADLE_USER_HOME) { $env:GRADLE_USER_HOME } else { Join-Path $HOME '.gradle' }
    $cache = Join-Path $gradle 'caches\modules-2\files-2.1'
    $tree = & (Join-Path $root 'android\gradlew.bat') -p (Join-Path $root 'android') -q :app:dependencies --configuration releaseRuntimeClasspath
    if ($LASTEXITCODE -ne 0) { throw 'Gradle could not list the libraries.' }
    $modules = foreach ($line in $tree) {
        if ($line -match '--- ([\w.-]+):([\w.-]+)(?::([\w.-]+))?(?::\{.*?\})?(?: -> ([\w.-]+))?' -and $line -notmatch '\(c\)$') {
            $version = if ($Matches[4]) { $Matches[4] } else { $Matches[3] }
            if ($version) { "$($Matches[1])\$($Matches[2])\$version" }
        }
    }
    $modules = $modules | Sort-Object -Unique

    function Get-Licences($module) {
        $pom = Get-ChildItem (Join-Path $cache "$module\*\*.pom") -ErrorAction Ignore | Select-Object -First 1
        if (-not $pom) { throw "$module has no description in Gradle's cache." }
        $project = ([xml](Get-Content -Raw $pom)).project
        if ($project.licenses) { return @($project.licenses.license) }
        if ($project.parent) { return Get-Licences "$($project.parent.groupId)\$($project.parent.artifactId)\$($project.parent.version)" }
        throw "$module names no licence."
    }

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $notices = [ordered]@{}
    $protobuf = $null
    $waiting = @()
    foreach ($module in $modules) {
        $group, $artifact, $version = $module -split '\\'
        $licences = Get-Licences $module
        $found = $false
        foreach ($file in Get-ChildItem (Join-Path $cache "$module\*\*") | Where-Object Name -match '(?<!sources)\.(aar|jar)$') {
            $zip = [IO.Compression.ZipFile]::OpenRead($file.FullName)
            try {
                $read = { param($entry) $memory = [IO.MemoryStream]::new(); $stream = $entry.Open(); $stream.CopyTo($memory); $stream.Dispose(); , $memory.ToArray() }
                foreach ($entry in $zip.Entries | Where-Object { $_.Length -and $_.Name -match $named }) {
                    $text = Get-Text (& $read $entry)
                    if ($artifact -like '*external-protobuf') { $protobuf = $text }
                    if ($entry.Name -match '^licen') { $found = $true }
                    Add-Notice $notices $group $text
                }
                # Google's libraries list what is inside them in a file of their own.
                $index = $zip.GetEntry('third_party_licenses.json')
                if ($index) {
                    $all = & $read $zip.GetEntry('third_party_licenses.txt')
                    $parts = (Get-Text (& $read $index)) | ConvertFrom-Json
                    foreach ($part in $parts.PSObject.Properties) {
                        Add-Notice $notices $part.Name (Get-Text ([ArraySegment[byte]]::new($all, $part.Value.start, $part.Value.length).ToArray()))
                    }
                }
            } finally { $zip.Dispose() }
        }
        if ($found) { continue }
        if ($licences.name -match 'Apache') { Add-Notice $notices $group $apache }
        elseif ($group -eq 'com.google.protobuf') { $waiting += $group }
        elseif ($licences.name -match 'ML Kit Terms|Android Software Development Kit') {
            Add-Notice $notices $group (($licences | ForEach-Object { "$($_.name)`n$($_.url)" }) -join "`n")
        } else { throw "$module ($($licences.name -join ', ')) comes without its licence." }
    }
    $waiting | ForEach-Object { Add-Notice $notices $_ $protobuf }
    Add-Notice $notices 'Material Symbols' $apache
    Add-Notice $notices 'Lucide' (Read-Text (Join-Path $root 'crates\nod-app\assets\icons\LICENSE-lucide.txt'))
    Write-Notices $notices 'Nod for Android contains the software below.' (Join-Path $root 'android\app\src\main\assets\notices.txt')
}
