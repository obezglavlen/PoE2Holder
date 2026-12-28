# Builds PoE2 Holder for Windows and copies the installers into dist\.
# Usage (from anywhere): pwsh scripts/build-windows.ps1
# Prerequisites: see docs/BUILDING.md (Rust MSVC + wasm32-unknown-unknown, dioxus-cli, tauri-cli).
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

foreach ($tool in @("cargo", "dx")) {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) {
        throw "Missing '$tool' on PATH. Install the prerequisites listed in docs/BUILDING.md."
    }
}

# Tauri's beforeBuildCommand builds the frontend; produce only the NSIS installer.
if ($env:POE2HOLDER_SIGN_UPDATES -eq "1") {
    cargo tauri build --bundles nsis --config (Join-Path $root "src-tauri\tauri.updater.conf.json")
} else {
    cargo tauri build --bundles nsis
}
if ($LASTEXITCODE -ne 0) { throw "cargo tauri build failed" }

$bundleDir = Join-Path $root "target\release\bundle\nsis"
$installers = @(Get-ChildItem -Path $bundleDir -Recurse -File -Include *.exe -ErrorAction SilentlyContinue)
if ($installers.Count -eq 0) {
    throw "No .exe installer found under $bundleDir"
}

$dist = Join-Path $root "dist"
New-Item -ItemType Directory -Force -Path $dist | Out-Null
foreach ($file in $installers) {
    # GitHub rewrites spaces in release asset names. Use a stable name for both the
    # installer and its signature so updater manifest URLs match the uploaded asset.
    $name = $file.Name.Replace(' ', '_')
    Copy-Item -LiteralPath $file.FullName -Destination (Join-Path $dist $name) -Force
    $signature = "$($file.FullName).sig"
    if (Test-Path -LiteralPath $signature) {
        Copy-Item -LiteralPath $signature -Destination (Join-Path $dist "$name.sig") -Force
    }
    Write-Host "Copied $name -> $dist"
}
