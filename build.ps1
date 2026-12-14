#requires -Version 7.4
<#
.SYNOPSIS
Build and verify DesktopTiles on Windows x64. No task starts the desktop app.
#>
[CmdletBinding()]
param(
    [Parameter(Position = 0)]
    [ValidateSet('Check', 'Test', 'Debug', 'Release', 'Speed', 'Verify', 'Package')]
    [string]$Task = 'Release',
    [switch]$Offline
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

function New-DesktopTilesPackage([string]$Executable) {
    $pe = [System.Reflection.PortableExecutable.PEReader]::new([IO.File]::OpenRead($Executable))
    try {
        if ($pe.PEHeaders.CoffHeader.Machine -ne 'Amd64' -or $pe.PEHeaders.PEHeader.Subsystem -ne 'WindowsGui') {
            throw 'Expected an x64 Windows GUI executable.'
        }
    } finally {
        $pe.Dispose()
    }
    $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    $version = $metadata.packages[0].version
    $name = "DesktopTiles-$version-windows-x64.zip"
    $output = [IO.Directory]::CreateDirectory((Join-Path $PSScriptRoot 'dist')).FullName
    $zip = Join-Path $output $name
    # Only the named binary may enter the archive. A portable installation can
    # have private config files next to the executable.
    $stage = Join-Path $PSScriptRoot "target/package/$name"
    [void][IO.Directory]::CreateDirectory((Split-Path $stage))
    Compress-Archive -LiteralPath $Executable -DestinationPath $stage -Force
    $archive = [IO.Compression.ZipFile]::OpenRead($stage)
    try {
        if ($archive.Entries.Count -ne 1 -or $archive.Entries[0].FullName -cne 'DesktopTiles.exe') {
            throw 'Unexpected ZIP contents.'
        }
        $stream = $archive.Entries[0].Open()
        try {
            if ((Get-FileHash -InputStream $stream).Hash -ne (Get-FileHash -LiteralPath $Executable).Hash) {
                throw 'The archived executable does not match the build.'
            }
        } finally {
            $stream.Dispose()
        }
    } finally {
        $archive.Dispose()
    }
    $hash = (Get-FileHash -LiteralPath $stage -Algorithm SHA256).Hash.ToLowerInvariant()
    [IO.File]::WriteAllText("$stage.sha256", "$hash  $name`n", [Text.Encoding]::ASCII)
    [IO.File]::Move($stage, $zip, $true)
    [IO.File]::Move("$stage.sha256", "$zip.sha256", $true)
    Write-Host "Package  $zip"
    Write-Host "SHA256   $hash"
}

$previousOffline = $env:CARGO_NET_OFFLINE
Push-Location -LiteralPath $PSScriptRoot
try {
    if (!$IsWindows -or 'host: x86_64-pc-windows-msvc' -notin (rustc -vV)) {
        throw 'DesktopTiles requires the x86_64-pc-windows-msvc toolchain on Windows.'
    }
    if ($Offline) { $env:CARGO_NET_OFFLINE = 'true' }
    # Keep the native output paths stable for the Windows integration scripts.
    $common = @('--locked', '--target-dir', 'target')
    if ($Task -in 'Check', 'Verify') {
        cargo fmt --all --check
        cargo check @common --all-targets
        cargo clippy @common --all-targets -- -D warnings
    }
    if ($Task -in 'Test', 'Verify') {
        cargo test @common -- --test-threads=1
    }
    if ($Task -in 'Check', 'Test') { return }

    $profile = switch ($Task) {
        'Debug' { 'dev' }
        'Speed' { 'speed' }
        default { 'release' }
    }
    # Use Cargo's actual output, so a stale EXE cannot be packaged if a user
    # config selects a different target directory or compilation target.
    $events = cargo build @common --bin DesktopTiles --profile $profile --message-format=json-render-diagnostics
    $artifact = $events | ConvertFrom-Json | Where-Object {
        $_.reason -eq 'compiler-artifact' -and $_.target.name -ceq 'DesktopTiles' -and $_.executable
    }
    $folder = if ($profile -eq 'dev') { 'debug' } else { $profile }
    $expected = Join-Path $PSScriptRoot "target/$folder/DesktopTiles.exe"
    if (!$artifact -or $artifact.executable -ne $expected) {
        throw 'Unexpected Cargo output. Check CARGO_BUILD_TARGET and the Cargo build.target setting.'
    }
    $exe = Get-Item -LiteralPath $artifact.executable
    Write-Host "Built    $($exe.FullName) ($($exe.Length) bytes)"
    if ($Task -eq 'Package') { New-DesktopTilesPackage $exe.FullName }
} finally {
    $env:CARGO_NET_OFFLINE = $previousOffline
    Pop-Location
}
