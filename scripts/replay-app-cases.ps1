<#
.SYNOPSIS
Replays the recorded `qagent` app cases against the Rust build (and optionally the Python original).

.DESCRIPTION
Repeatable offline entry point for `rust/app-cases/`:
  * reads `rust/app-cases/rust-anything.json` (the recorded case list);
  * locates `rust-anything.exe`, `cargo.exe` and the app debug binary;
  * builds `rust/app` (`cargo build --offline --bin qagent`) unless `-NoBuild`;
  * runs `rust-anything app replay . --build <exe>` (Rust build, fallback rate reported);
  * with `-Python`, also runs `rust-anything app replay .` (original Python) before the Rust
    run, so `rust/app-cases/replay-report.md` ends with the Rust result.

Paths default to this repository (`$PSScriptRoot\..`). Run from anywhere:

    pwsh -File scripts\replay-app-cases.ps1
    pwsh -File scripts\replay-app-cases.ps1 -Python
    pwsh -File scripts\replay-app-cases.ps1 -NoBuild -Build rust\app\target\debug\qagent.exe

Overrides: `-RustAnything <path>`, `-Cargo <path>`, `-Online` (omit `--offline`).
Exit code is non-zero if any requested replay fails. Does not modify the rust-anything tool or
the recorded cases.
#>
[CmdletBinding()]
param(
    [switch]$Python,
    [switch]$NoBuild,
    [switch]$Online,
    [string]$RustAnything,
    [string]$Cargo,
    [string]$Build
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$casesDir = Join-Path $repo 'rust\app-cases'
$configPath = Join-Path $casesDir 'rust-anything.json'
$manifest = Join-Path $repo 'rust\app\Cargo.toml'
if (-not $Build) { $Build = Join-Path $repo 'rust\app\target\debug\qagent.exe' }

if (-not (Test-Path -LiteralPath $configPath)) {
    throw "missing $configPath"
}
$config = Get-Content -LiteralPath $configPath -Raw -Encoding UTF8 | ConvertFrom-Json
if (-not $config.recorded -or $config.recorded.Count -eq 0) {
    throw "$configPath has no recorded cases"
}
$recordedCount = @($config.recorded).Count
$missing = @($config.recorded | Where-Object { -not (Test-Path -LiteralPath (Join-Path $casesDir "$_.toml")) })
if ($missing.Count -gt 0) {
    throw "rust-anything.json lists cases without .toml files: $($missing -join ', ')"
}
Write-Host "app cases: $recordedCount recorded in rust/app-cases/rust-anything.json (name=$($config.name), run=$($config.run -join ' '))"

if (-not $RustAnything) {
    $candidates = @()
    if ($env:RUST_ANYTHING_EXE) { $candidates += $env:RUST_ANYTHING_EXE }
    if ($env:APPDATA) {
        $candidates += (Join-Path $env:APPDATA 'npm\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe')
    }
    $candidates += 'C:\npm-global\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe'
    $cmd = Get-Command rust-anything -ErrorAction SilentlyContinue
    if ($cmd) { $candidates += $cmd.Source; $candidates += $cmd.Path }
    $RustAnything = $candidates | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -First 1
}
if (-not $RustAnything -or -not (Test-Path -LiteralPath $RustAnything)) {
    throw 'rust-anything.exe not found; pass -RustAnything <path> or set RUST_ANYTHING_EXE'
}
Write-Host "rust-anything: $RustAnything"

if (-not $NoBuild) {
    if (-not $Cargo) {
        $preferred = 'F:\环境\rust\cargo\bin\cargo.exe'
        if (Test-Path -LiteralPath $preferred) {
            $Cargo = $preferred
        } else {
            $cargoCmd = Get-Command cargo -ErrorAction SilentlyContinue
            if ($cargoCmd) { $Cargo = $cargoCmd.Source }
        }
    }
    if (-not $Cargo -or -not (Test-Path -LiteralPath $Cargo)) {
        throw 'cargo.exe not found; pass -Cargo <path>'
    }
    Write-Host "cargo: $Cargo"
    Push-Location $repo
    try {
        $buildArgs = @('build', '--manifest-path', $manifest, '--bin', 'qagent')
        if (-not $Online) { $buildArgs += '--offline' }
        Write-Host "== cargo $($buildArgs -join ' ') =="
        & $Cargo @buildArgs
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }
    } finally {
        Pop-Location
    }
}
if (-not (Test-Path -LiteralPath $Build)) {
    throw "app debug binary not found: $Build (run without -NoBuild or pass -Build)"
}
Write-Host "build: $Build"

$failed = @()
Push-Location $repo
try {
    if ($Python) {
        Write-Host ''
        Write-Host '== Python original replay =='
        & $RustAnything app replay .
        if ($LASTEXITCODE -ne 0) { $failed += 'python' }
    }
    Write-Host ''
    Write-Host '== Rust replay =='
    & $RustAnything app replay . --build $Build
    if ($LASTEXITCODE -ne 0) { $failed += 'rust' }
    $report = Join-Path $casesDir 'replay-report.md'
    if (Test-Path -LiteralPath $report) {
        Write-Host ''
        Write-Host "report: $report"
        Get-Content -LiteralPath $report -Encoding UTF8 | Select-Object -Last 6
    }
} finally {
    Pop-Location
}
if ($failed.Count -gt 0) {
    Write-Host "FAILED: $($failed -join ', ')"
    exit 1
}
exit 0
