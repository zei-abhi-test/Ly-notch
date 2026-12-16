<#
.SYNOPSIS
    Grants sparse MSIX package identity to an unpackaged LY-NOTCH debug/release build
    so WinRT APIs like UserNotificationListener work on Windows 10 (2004+) and Windows 11.

.DESCRIPTION
    Supports Windows 10 PowerShell 5.1+ cleanly without requiring Windows 11-only tools:
    1. Verifies OS build >= 19041 (Windows 10 2004+) and Developer Mode enabled.
    2. Uses Microsoft's `winapp create-debug-identity` CLI when installed.
    3. Otherwise generates a sparse AppxManifest.xml and either packs/signs via Windows SDK
       (`makeappx.exe` + `signtool.exe`) OR registers directly via
       `Add-AppxPackage -Register -ExternalLocation`.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/setup-dev-identity.ps1
#>
[CmdletBinding()]
param(
    [ValidateSet("debug", "release")]
    [string]$Profile = "release"
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot
$TargetDir = Join-Path $RepoRoot "target\$Profile"
$ExePath = Join-Path $TargetDir "ly-notch.exe"

$OsVersion = [System.Environment]::OSVersion.Version
if ($OsVersion.Major -lt 10 -or ($OsVersion.Major -eq 10 -and $OsVersion.Build -lt 19041)) {
    Write-Host "Sparse package identity requires Windows 10 build 19041 (2004) or later (detected $($OsVersion.Major).$($OsVersion.Minor).$($OsVersion.Build))." -ForegroundColor Yellow
    Write-Host "LY-NOTCH will continue running cleanly without toast notification capture." -ForegroundColor Yellow
    exit 1
}

$AppModelKey = Get-ItemProperty -Path "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock" -ErrorAction SilentlyContinue
if ($null -eq $AppModelKey -or $AppModelKey.AllowDevelopmentWithoutDevLicense -ne 1) {
    Write-Host "Developer Mode is disabled on this PC." -ForegroundColor Yellow
    Write-Host "To register sparse package identity:" -ForegroundColor Cyan
    Write-Host "  - Windows 10: Settings -> Update & Security -> For developers -> turn ON 'Developer Mode'" -ForegroundColor White
    Write-Host "  - Windows 11: Settings -> Privacy & security -> For developers -> turn ON 'Developer Mode'" -ForegroundColor White
    exit 1
}

if (-not (Test-Path $ExePath)) {
    throw "Binary not found at '$ExePath'. Run 'cargo build $(if ($Profile -eq 'release') {'--release '})' first."
}

$winapp = Get-Command winapp -ErrorAction SilentlyContinue
if ($null -ne $winapp) {
    Write-Host "Using winapp create-debug-identity on $ExePath..." -ForegroundColor Cyan
    & $winapp.Source create-debug-identity $ExePath
    if ($LASTEXITCODE -eq 0) {
        Write-Host "Debug package identity attached successfully." -ForegroundColor Green
        exit 0
    }
    throw "winapp create-debug-identity failed with exit code $LASTEXITCODE"
}

$WorkDir = Join-Path $RepoRoot "target\sparse-identity"
$LayoutDir = Join-Path $WorkDir "layout"
New-Item -ItemType Directory -Force -Path $LayoutDir | Out-Null

$Subject = "CN=LyNotchDev"
$ManifestPath = Join-Path $LayoutDir "AppxManifest.xml"
$MsixPath = Join-Path $WorkDir "LyNotch.Sparse.msix"

$ManifestXml = @"
<?xml version="1.0" encoding="utf-8"?>
<Package
  xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
  xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10"
  xmlns:uap10="http://schemas.microsoft.com/appx/manifest/uap/windows10/10"
  xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities"
  IgnorableNamespaces="uap uap10 rescap">
  <Identity Name="LyNotch.Dev" Publisher="$Subject" Version="0.1.0.0" ProcessorArchitecture="x64" />
  <Properties>
    <DisplayName>LY-NOTCH (Dev)</DisplayName>
    <PublisherDisplayName>LY-NOTCH Dev</PublisherDisplayName>
    <AllowExternalContent>true</AllowExternalContent>
  </Properties>
  <Dependencies>
    <TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.19041.0" MaxVersionTested="10.0.26100.0" />
  </Dependencies>
  <Resources>
    <Resource Language="en-US" />
  </Resources>
  <Applications>
    <Application Id="LyNotch" Executable="ly-notch.exe" uap10:TrustLevel="mediumIL" uap10:RuntimeBehavior="win32App">
      <uap:VisualElements DisplayName="LY-NOTCH" Description="Lightweight Windows Dynamic Island" BackgroundColor="#09090B" AppListEntry="none" />
    </Application>
  </Applications>
  <Capabilities>
    <rescap:Capability Name="runFullTrust" />
    <rescap:Capability Name="userNotificationListener" />
  </Capabilities>
</Package>
"@

# Write UTF-8 without BOM so makeappx.exe and Add-AppxPackage on Windows 10 PS 5.1 parse cleanly.
[System.IO.File]::WriteAllText($ManifestPath, $ManifestXml, [System.Text.UTF8Encoding]::new($false))

Get-AppxPackage -Name "LyNotch.Dev" -ErrorAction SilentlyContinue | Remove-AppxPackage -ErrorAction SilentlyContinue

$MakeAppx = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin\*\x64\makeappx.exe" -ErrorAction SilentlyContinue |
    Sort-Object FullName -Descending |
    Select-Object -First 1
$SignTool = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
    Sort-Object FullName -Descending |
    Select-Object -First 1

if ($null -ne $MakeAppx -and $null -ne $SignTool) {
    & $MakeAppx.FullName pack /d $LayoutDir /p $MsixPath /nv /o | Out-Null

    $Cert = Get-ChildItem Cert:\CurrentUser\My |
        Where-Object { $_.Subject -eq $Subject -and $_.EnhancedKeyUsageList.FriendlyName -contains "Code Signing" } |
        Select-Object -First 1

    if ($null -eq $Cert) {
        Write-Host "Creating local code-signing certificate '$Subject' in CurrentUser\My..." -ForegroundColor Yellow
        $Cert = New-SelfSignedCertificate -Type Custom -Subject $Subject -KeyUsage DigitalSignature -TextExtension @("2.5.29.37={text}1.3.6.1.5.5.7.3.3") -CertStoreLocation "Cert:\CurrentUser\My"
        $Store = New-Object System.Security.Cryptography.X509Certificates.X509Store("TrustedPeople", "CurrentUser")
        $Store.Open("ReadWrite")
        $Store.Add($Cert)
        $Store.Close()
    }

    & $SignTool.FullName sign /fd SHA256 /sha1 $Cert.Thumbprint $MsixPath | Out-Null
    Add-AppxPackage -Path $MsixPath -ExternalLocation $TargetDir -AllowUnsigned:$false
} else {
    Write-Host "Windows SDK tools not found; registering loose sparse AppxManifest directly via Developer Mode..." -ForegroundColor Cyan
    Add-AppxPackage -Register $ManifestPath -ExternalLocation $TargetDir
}

Write-Host "Sparse identity registered for $ExePath. Enable 'notifications = true' in config.toml and allow Notification Access in Windows Settings if prompted." -ForegroundColor Green
