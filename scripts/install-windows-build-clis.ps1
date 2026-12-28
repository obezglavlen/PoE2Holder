# Install the pinned official x64 Windows CLI archives, verifying them before extraction.
$ErrorActionPreference = "Stop"
$cliDir = Join-Path $env:USERPROFILE ".cargo\bin"
$scratch = Join-Path $env:RUNNER_TEMP "poe2holder-build-clis"
New-Item -ItemType Directory -Force -Path $cliDir, $scratch | Out-Null

$tools = @(
    @{
        Url = 'https://github.com/DioxusLabs/dioxus/releases/download/v0.7.10/dx-x86_64-pc-windows-msvc.zip'
        Sha256 = '45eb4f87b7f86fdba8508ee7e0ef1f9e13cf8f2ffcc6a2d5858d0e8ea7dd1531'
        Executable = 'dx.exe'
    },
    @{
        Url = 'https://github.com/tauri-apps/tauri/releases/download/tauri-cli-v2.13.1/cargo-tauri-x86_64-pc-windows-msvc.zip'
        Sha256 = 'b4ecddd30c3150e0c9ca829a2b65d8c56e03adfb94bb9bb2437cafb2c0b32f3c'
        Executable = 'cargo-tauri.exe'
    }
)

foreach ($tool in $tools) {
    $archive = Join-Path $scratch "$($tool.Executable).zip"
    $extract = Join-Path $scratch $tool.Executable
    Invoke-WebRequest -Uri $tool.Url -OutFile $archive
    if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $tool.Sha256) {
        throw "Checksum mismatch for $($tool.Executable)"
    }
    Expand-Archive -LiteralPath $archive -DestinationPath $extract -Force
    Copy-Item -LiteralPath (Join-Path $extract $tool.Executable) -Destination $cliDir -Force
}
