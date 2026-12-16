<#
.SYNOPSIS
    Grants sparse MSIX package identity to an unpackaged LY-NOTCH debug/release build
    so WinRT APIs like UserNotificationListener work during development.

.DESCRIPTION
    Prefers Microsoft's `winapp create-debug-identity` CLI when available, and otherwise
    generates a temporary sparse AppxManifest.xml, builds an unsigned sparse MSIX using
    Windows SDK `makeappx.exe`, signs it with a local dev certificate, and registers it
    via `Add-AppxPackage -ExternalLocation`.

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

if (-not (Test-Path $ExePath)) {
    throw "Binary not found at '$ExePath'. Run 'cargo build $(if ($Profile -eq 'release') {'--release '})--features notifications-winrt' first."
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

$MakeAppx = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin\*\x64\makeappx.exe" -ErrorAction SilentlyContinue |
    Sort-Object FullName -Descending |
    Select-Object -First 1
$SignTool = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
    Sort-Object FullName -Descending |
    Select-Object -First 1

if ($null -eq $MakeAppx -or $null -eq $SignTool) {
    throw "Neither 'winapp' CLI nor Windows 10/11 SDK (makeappx.exe / signtool.exe) was found."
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

Set-Content -Path $ManifestPath -Value $ManifestXml -Encoding UTF8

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

Get-AppxPackage -Name "LyNotch.Dev" -ErrorAction SilentlyContinue | Remove-AppxPackage -ErrorAction SilentlyContinue
Add-AppxPackage -Path $MsixPath -ExternalLocation $TargetDir -AllowUnsigned:$false

Write-Host "Sparse identity registered for $ExePath. Enable 'notifications = true' in config.toml and launch via AppUserModelId or ly-notch.exe." -ForegroundColor Green
