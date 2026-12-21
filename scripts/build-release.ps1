<#
.SYNOPSIS
    Builds WinSoundDeck Portable (.exe) and NSIS Installer targets into .\dist\.
#>
[CmdletBinding()]
param(
    [switch]$PortableOnly,
    [switch]$InstallerOnly
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    New-Item -ItemType Directory -Force dist | Out-Null

    Write-Host "==> Building winsounddeck-cli & winsounddeck-uri (release)..."
    cargo build --release -p audio-cli --locked
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Copy-Item "target\release\winsounddeck-cli.exe" "dist\winsounddeck-cli.exe" -Force
    Copy-Item "target\release\winsounddeck-uri.exe" "dist\winsounddeck-uri.exe" -Force
    Write-Host "CLI executable: $(Resolve-Path 'dist\winsounddeck-cli.exe')"
    Write-Host "URI launcher:   $(Resolve-Path 'dist\winsounddeck-uri.exe')"

    if (-not $InstallerOnly) {
        Write-Host "==> Building Portable executable (release, --features portable)..."
        cargo build --release -p audio-ui --features portable --locked
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        Copy-Item "target\release\WinSoundDeck.exe" "dist\WinSoundDeck-portable.exe" -Force
        Write-Host "Portable executable: $(Resolve-Path 'dist\WinSoundDeck-portable.exe')"
    }

    if (-not $PortableOnly) {
        if (-not (Get-Command cargo-tauri -ErrorAction SilentlyContinue)) {
            $hasSubcmd = (cargo --list | Select-String -Pattern '^\s+tauri\b')
            if (-not $hasSubcmd) {
                Write-Warning "tauri-cli is not installed. Install with: cargo install tauri-cli --version '^2'"
                exit 0
            }
        }
        Write-Host "==> Building winsounddeck-daemon sidecar (release)..."
        cargo build --release -p audio-daemon --locked
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        New-Item -ItemType Directory -Force "crates\audio-ui\binaries" | Out-Null
        Copy-Item "target\release\winsounddeck-daemon.exe" "crates\audio-ui\binaries\winsounddeck-daemon-x86_64-pc-windows-msvc.exe" -Force
        Copy-Item "target\release\winsounddeck-cli.exe" "crates\audio-ui\binaries\winsounddeck-cli-x86_64-pc-windows-msvc.exe" -Force
        Copy-Item "target\release\winsounddeck-uri.exe" "crates\audio-ui\binaries\winsounddeck-uri-x86_64-pc-windows-msvc.exe" -Force

        Write-Host "==> Building NSIS installer via cargo tauri build..."
        cargo tauri build --config crates/audio-ui/tauri.installer.conf.json
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        Get-ChildItem "target\release\bundle\nsis\*.exe" -ErrorAction SilentlyContinue | ForEach-Object {
            Copy-Item $_.FullName "dist\" -Force
            Write-Host "Installer: $(Join-Path (Resolve-Path 'dist') $_.Name)"
        }
    }
} finally {
    Pop-Location
}
