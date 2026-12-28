param(
    [switch]$Build,
    [switch]$Stress,
    [switch]$Preview
)
$ErrorActionPreference = 'Stop'
if ($Stress -and $Preview) { throw 'Choose either -Stress or -Preview.' }
Push-Location $PSScriptRoot
try {
    if ($Build) {
        cargo build --locked --release -p paseo-native-desktop --jobs 2
        if ($LASTEXITCODE -ne 0) { throw 'Rust build failed.' }
    }
    $targetRoot = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $PSScriptRoot 'target' }
    $executable = Join-Path $targetRoot 'release\paseo-native-desktop.exe'
    if (-not (Test-Path -LiteralPath $executable)) { throw 'Run .\start.ps1 -Build to build the Windows client first.' }
    $launch = @{ FilePath = $executable; WorkingDirectory = $PSScriptRoot }
    if ($Stress) { $launch.ArgumentList = @('--stress') }
    if ($Preview) { $launch.ArgumentList = @('--preview') }
    # This is the interactive client window the user requested.
    Start-Process @launch
} finally {
    Pop-Location
}
