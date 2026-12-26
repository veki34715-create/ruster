# Builds the Ruster Windows release: portable zip, optional Inno Setup installer,
# optional Authenticode signing (set WINDOWS_CERTIFICATE_BASE64 and
# WINDOWS_CERTIFICATE_PASSWORD), and a SHA-256 checksum file.
param(
    [switch]$SkipInstaller,
    [switch]$SkipSign
)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

$Version = (Select-String -Path 'Cargo.toml' -Pattern '^version = "([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
if (-not $Version) { throw 'Could not read version from Cargo.toml' }

$Name = "ruster-$Version-windows-x86_64"
$Dist = Join-Path $Root 'dist'
$Stage = Join-Path ([IO.Path]::GetTempPath()) "$Name-stage"
if (Test-Path $Stage) { Remove-Item -Recurse -Force $Stage }
New-Item -ItemType Directory -Force -Path $Stage, $Dist | Out-Null

Write-Host "Building Ruster $Version for Windows (x86_64)..."
cargo build --release --locked --features native-window
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }

$Exe = Join-Path $Stage 'ruster.exe'
Copy-Item 'target\release\ruster.exe' $Exe
Copy-Item 'README.md' $Stage
Copy-Item 'LICENSE' $Stage
if (Test-Path 'web\assets\inter-LICENSE.txt') {
    Copy-Item 'web\assets\inter-LICENSE.txt' (Join-Path $Stage 'INTER-LICENSE.txt')
}

function Find-SignTool {
    $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
    if (-not (Test-Path $kits)) { return $null }
    Get-ChildItem $kits -Recurse -Filter 'signtool.exe' -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -match '\\x64\\' } |
        Sort-Object FullName -Descending |
        Select-Object -First 1
}

function Invoke-Sign([string]$Path) {
    if ($SkipSign) { return }
    if (-not $env:WINDOWS_CERTIFICATE_BASE64) {
        Write-Host 'WINDOWS_CERTIFICATE_BASE64 is not set; skipping code signing.'
        return
    }
    $signtool = Find-SignTool
    if (-not $signtool) {
        Write-Host 'signtool.exe was not found; skipping code signing.'
        return
    }
    $pfx = Join-Path ([IO.Path]::GetTempPath()) 'ruster-signing.pfx'
    try {
        [IO.File]::WriteAllBytes($pfx, [Convert]::FromBase64String($env:WINDOWS_CERTIFICATE_BASE64))
        & $signtool.FullName sign /fd SHA256 /f $pfx /p $env:WINDOWS_CERTIFICATE_PASSWORD /tr 'http://timestamp.digicert.com' /td SHA256 $Path
        if ($LASTEXITCODE -ne 0) { throw "Code signing failed for $Path" }
        Write-Host "Signed $Path"
    } finally {
        Remove-Item $pfx -Force -ErrorAction SilentlyContinue
    }
}

Invoke-Sign $Exe

$Zip = Join-Path $Dist "$Name.zip"
if (Test-Path $Zip) { Remove-Item $Zip -Force }
Compress-Archive -Path (Join-Path $Stage '*') -DestinationPath $Zip
$Outputs = @($Zip)

if (-not $SkipInstaller) {
    $Iscc = $null
    $command = Get-Command 'iscc.exe' -ErrorAction SilentlyContinue
    if ($command) { $Iscc = $command.Source }
    if (-not $Iscc) {
        foreach ($candidate in @("${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe")) {
            if (Test-Path $candidate) { $Iscc = $candidate; break }
        }
    }
    if ($Iscc) {
        & $Iscc "/DAppVersion=$Version" "/DStageDir=$Stage" "/O$Dist" (Join-Path $Root 'scripts\ruster.iss')
        if ($LASTEXITCODE -ne 0) { throw 'Inno Setup failed' }
        $Setup = Join-Path $Dist "ruster-$Version-windows-x86_64-setup.exe"
        if (-not (Test-Path $Setup)) { throw "Installer was not created: $Setup" }
        Invoke-Sign $Setup
        $Outputs += $Setup
    } else {
        Write-Host 'Inno Setup (ISCC.exe) was not found; skipping the installer.'
    }
}

$Sums = Join-Path $Dist 'SHA256SUMS-windows.txt'
$lines = foreach ($file in $Outputs) {
    $hash = (Get-FileHash -Algorithm SHA256 -Path $file).Hash.ToLowerInvariant()
    "$hash  $(Split-Path -Leaf $file)"
}
Set-Content -Path $Sums -Value ($lines -join "`n") -Encoding ascii

Write-Host 'Packaged:'
$Outputs | ForEach-Object { Write-Host "  $_" }
Write-Host "  $Sums"
