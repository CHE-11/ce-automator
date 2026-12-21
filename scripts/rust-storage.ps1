# Inspect only this checkout's standard Tauri output. Never follow redirected paths.
[CmdletBinding(SupportsShouldProcess)]
param(
    [ValidateRange(1, 3650)][int]$Days = 7,
    [switch]$Prune
)

$ErrorActionPreference = 'Stop'
$target = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../src-tauri/target'))
$debugDir = Join-Path $target 'debug'
$cutoff = [DateTime]::UtcNow.AddDays(-$Days)

function Assert-PlainDirectory($Path) {
    $dir = Get-Item -LiteralPath $Path -Force
    if (!$dir.PSIsContainer -or ($dir.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Expected a local directory without links: $Path"
    }
}

function Assert-Idle {
    $busy = Get-Process | Where-Object { $_.ProcessName -in 'cargo','rustc','ce-automator' }
    if ($busy) { throw 'Pruning requires all Cargo, rustc and ce-automator processes to be closed.' }
}

function Measure-Tree($Directory) {
    $pending = [Collections.Generic.Stack[IO.DirectoryInfo]]::new()
    $pending.Push($Directory)
    $latest = $Directory.LastWriteTimeUtc
    $bytes = 0L
    while ($pending.Count) {
        foreach ($entry in $pending.Pop().EnumerateFileSystemInfos()) {
            if ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint) {
                throw "Refusing to traverse a link: $($entry.FullName)"
            }
            if ($entry.LastWriteTimeUtc -gt $latest) { $latest = $entry.LastWriteTimeUtc }
            if ($entry -is [IO.DirectoryInfo]) { $pending.Push($entry) }
            else { $bytes += $entry.Length }
        }
    }
    [pscustomobject]@{ Name = $Directory.Name; Path = $Directory.FullName; Bytes = $bytes; Latest = $latest }
}

function Select-OldCache($Caches) {
    $Caches | Where-Object { $_.Name -cmatch '^(ce_automator_lib|ce_automator|build_script_build|wry)-[a-z0-9]{13}$' } |
        Group-Object { $_.Name.Split('-')[0] } | ForEach-Object {
            $_.Group | Sort-Object Latest -Descending | Select-Object -Skip 2 |
                Where-Object { $_.Latest -lt $cutoff }
        }
}

if ($Prune -and !$WhatIfPreference) { Assert-Idle }
Assert-PlainDirectory (Split-Path $target)
Assert-PlainDirectory $target
$caches = @()
Write-Output "Logical sizes under $target (hard links may count more than once)"
foreach ($profile in 'debug','release') {
    $root = Join-Path $target $profile
    if (!(Test-Path -LiteralPath $root)) { continue }
    Assert-PlainDirectory $root
    foreach ($section in 'incremental','deps','build','bundle') {
        $path = Join-Path $root $section
        if (!(Test-Path -LiteralPath $path)) { continue }
        Assert-PlainDirectory $path
        if ($profile -eq 'debug' -and $section -eq 'incremental') {
            $caches = @(foreach ($dir in Get-ChildItem -LiteralPath $path -Directory -Force) {
                Assert-PlainDirectory $dir.FullName
                Measure-Tree $dir
            })
            $size = ($caches | Measure-Object Bytes -Sum).Sum
        } else {
            $size = (Measure-Tree (Get-Item -LiteralPath $path)).Bytes
        }
        '{0,-24} {1,8:N2} GiB' -f "$profile/$section", ($size / 1GB)
    }
}

$old = @(Select-OldCache $caches)
'{0} debug caches older than {1} days eligible ({2:N2} GiB logical)' -f $old.Count, $Days, (($old | Measure-Object Bytes -Sum).Sum / 1GB)
foreach ($cache in $old) { '{0}  {1:yyyy-MM-dd} UTC  {2:N1} MiB' -f $cache.Name, $cache.Latest, ($cache.Bytes / 1MB) }
if (!$Prune -or !$old.Count) { return }

# Hold Cargo's existing locks through the final scan and removal.
$locks = @()
try {
    if (!$WhatIfPreference) {
        Assert-Idle
        foreach ($name in '.cargo-lock','.cargo-build-lock','.cargo-artifact-lock') {
            $locks += [IO.File]::Open((Join-Path $debugDir $name), 'Open', 'ReadWrite', 'None')
        }
    }
    foreach ($cache in $old) {
        if ($PSCmdlet.ShouldProcess($cache.Path, 'Remove old Rust incremental cache')) {
            Assert-Idle
            Assert-PlainDirectory (Join-Path $debugDir 'incremental')
            Assert-PlainDirectory $cache.Path
            $current = Measure-Tree (Get-Item -LiteralPath $cache.Path)
            if ($current.Latest -ne $cache.Latest -or $current.Bytes -ne $cache.Bytes) {
                throw "Cache changed during scan: $($cache.Path)"
            }
            Remove-Item -LiteralPath $cache.Path -Recurse -Force
        }
    }
} finally {
    foreach ($handle in $locks) { $handle.Dispose() }
}
