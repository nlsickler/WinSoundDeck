<#
.SYNOPSIS
    Runs workspace Rust formatting/linting (rustfmt + clippy) and frontend JS (node --check) checks.
.EXAMPLE
    .\scripts\lint.ps1
    .\scripts\lint.ps1 -SkipFormat
#>
[CmdletBinding()]
param(
    [switch]$Online,
    [switch]$SkipFormat
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    if (-not $SkipFormat) {
        Write-Host "Running cargo fmt --all -- --check..."
        cargo fmt --all -- --check
        if ($LASTEXITCODE -ne 0) {
            exit $LASTEXITCODE
        }
    }

    $clippyArgs = @('clippy', '--workspace', '--all-targets')
    if (-not $Online) {
        $clippyArgs += '--offline'
    }
    $clippyArgs += @('--', '-D', 'warnings')

    Write-Host "Running cargo $($clippyArgs -join ' ')..."
    & cargo @clippyArgs
    if ($LASTEXITCODE -ne 0) {
        exit $LASTEXITCODE
    }

    $node = Get-Command node -ErrorAction SilentlyContinue
    if ($node) {
        Write-Host "Checking frontend JS syntax..."
        Get-ChildItem -Path (Join-Path $root 'crates\audio-ui\ui') -Filter '*.js' | ForEach-Object {
            & $node.Source --check $_.FullName
            if ($LASTEXITCODE -ne 0) {
                exit $LASTEXITCODE
            }
        }
        Write-Host "Frontend JS syntax OK."
    } else {
        Write-Warning "node not found; skipping JS syntax check."
    }
} finally {
    Pop-Location
}
