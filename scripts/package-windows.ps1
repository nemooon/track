# Builds the Windows alpha into target\package\ (unsigned):
#   Track-<version>-windows-x64.zip   Track.exe, track-cli.exe and THIRD_PARTY_LICENSES.html
#   Track-<version>-setup.exe         the installer (needs Inno Setup 6: winget install JRSoftware.InnoSetup)
# Like scripts/package.sh, only this build turns the development guard off (track-core/real-data),
# so it opens the real %APPDATA%\Track. Try it with $env:TRACK_DATA_DIR="$env:APPDATA\Track-gpui".
#   powershell -ExecutionPolicy Bypass -File scripts/package-windows.ps1 [-SkipInstaller]
param([switch]$SkipInstaller)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.*)"$' | Select-Object -First 1).Matches[0].Groups[1].Value
$out = Join-Path $root 'target\package'
$stage = Join-Path $out 'windows\Track'

function Invoke-Checked([string]$exe, [string[]]$arguments) {
    & $exe @arguments
    if ($LASTEXITCODE -ne 0) { throw "$exe failed ($LASTEXITCODE)" }
}

if (-not (Get-Command cargo-about -ErrorAction SilentlyContinue)) {
    throw 'cargo-about がありません: cargo install --locked cargo-about --features cli'
}
$iscc = $null
if (-not $SkipInstaller) {
    $iscc = @(
        (Get-Command ISCC.exe -ErrorAction SilentlyContinue).Source,
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
    ) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
    if (-not $iscc) { throw 'Inno Setup 6 がありません: winget install JRSoftware.InnoSetup（インストーラーなしなら -SkipInstaller）' }
}

Invoke-Checked cargo @('build', '--release', '--workspace', '--features', 'track-core/real-data')
New-Item -ItemType Directory -Force $out | Out-Null
Invoke-Checked cargo @('about', 'generate', '-c', 'packaging/about.toml', '--workspace', '--features', 'track-core/real-data', 'packaging/about.hbs', '-o', (Join-Path $out 'THIRD_PARTY_LICENSES.html'))

if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item target\release\track-gpui.exe (Join-Path $stage 'Track.exe')
Copy-Item target\release\track-cli.exe $stage
Copy-Item (Join-Path $out 'THIRD_PARTY_LICENSES.html') $stage

$zip = Join-Path $out "Track-$version-windows-x64.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path $stage -DestinationPath $zip
$zip

if ($iscc) {
    Invoke-Checked $iscc @("/DVersion=$version", "/DSourceDir=$stage", "/O$out", '/Q', 'packaging\windows\track.iss')
    Join-Path $out "Track-$version-setup.exe"
}
