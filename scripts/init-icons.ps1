# Generate Tauri icon set from assets/icon.svg
# Binary icons are not committed; run this once before building.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not (Test-Path 'assets/icon.svg')) {
    throw 'assets/icon.svg not found'
}

Write-Host 'Generating icons with @tauri-apps/cli ...'
npx --yes @tauri-apps/cli@2 icon assets/icon.svg --output src-tauri/icons
if ($LASTEXITCODE -ne 0) { throw "tauri icon failed with exit code $LASTEXITCODE" }

Get-ChildItem 'src-tauri/icons' | Select-Object Name, Length | Format-Table
Write-Host 'Icons generated in src-tauri/icons'