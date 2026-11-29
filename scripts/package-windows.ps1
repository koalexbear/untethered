# Build an x64 MSIX and the App Installer feed for a self-hosted release.
# Requires Windows SDK MakeAppx and SignTool (x64) on PATH. The private key
# stays with the code-signing certificate in the current user's Personal store.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][version]$Version,
    [Parameter(Mandatory)][uri]$BaseUri,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-fA-F]{40}$')][string]$CertificateThumbprint,
    [uri]$TimestampUrl,
    # Supply an already-built self-contained x64 client, e.g. from CI.
    [string]$Executable,
    [string]$OutputDirectory = (Join-Path $PSScriptRoot '../.dev/windows-updates')
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$templates = Join-Path $root 'packaging/windows'
if ($Version.Major -le 0 -or $Version.Revision -lt 0 -or
    @($Version.Major, $Version.Minor, $Version.Build, $Version.Revision | Where-Object { $_ -gt 65535 }).Count) {
    throw 'Use a four-part MSIX version, e.g. 1.0.0.0 (major > 0; each part <= 65535).'
}
if (!$BaseUri.IsAbsoluteUri -or ($BaseUri.Scheme -ne 'https' -and
    !($BaseUri.Scheme -eq 'http' -and $BaseUri.IsLoopback)) -or $BaseUri.UserInfo -or
    $BaseUri.Query -or $BaseUri.Fragment -or !$BaseUri.AbsolutePath.EndsWith('/')) {
    throw 'BaseUri must be the HTTPS feed directory ending in / (HTTP loopback is allowed for QA).'
}
$makeAppx = (Get-Command makeappx.exe -CommandType Application).Source
$signTool = (Get-Command signtool.exe -CommandType Application).Source
$store = [Security.Cryptography.X509Certificates.X509Store]::new('My', 'CurrentUser')
$store.Open('ReadOnly')
try {
    $cert = $store.Certificates.Find('FindByThumbprint', $CertificateThumbprint, $false) | Select-Object -First 1
    if (!$cert -or !$cert.HasPrivateKey) { throw 'Signing certificate and private key not found in CurrentUser\My.' }
    $publisher = $cert.Subject
} finally { $store.Close() }

$output = [IO.Directory]::CreateDirectory($OutputDirectory).FullName
$release = Join-Path $output $Version.ToString()
if (Test-Path -LiteralPath $release) { throw "Release already exists: $release" }
if (!$Executable) {
    # A package installed on a fresh Windows desktop must not require the
    # build machine's Visual C++ runtime. Explicit --target keeps the flag
    # off the host's procedural macros and build tools.
    $manifest = Join-Path $root 'rust-client/Cargo.toml'
    $targetDir = Join-Path $root 'rust-client/target'
    $oldFlags = $env:CARGO_ENCODED_RUSTFLAGS
    try {
        $env:CARGO_ENCODED_RUSTFLAGS = '-Ctarget-feature=+crt-static'
        & cargo build --release --locked --target x86_64-pc-windows-msvc --bin untethered-iced --target-dir $targetDir --manifest-path $manifest
        if ($LASTEXITCODE) { throw 'Windows release build failed.' }
    } finally { $env:CARGO_ENCODED_RUSTFLAGS = $oldFlags }
    $Executable = Join-Path $targetDir 'x86_64-pc-windows-msvc/release/untethered-iced.exe'
}
$binary = Get-Item -LiteralPath $Executable
$reader = [IO.BinaryReader]::new($binary.OpenRead())
try {
    if ($reader.ReadUInt16() -ne 0x5a4d) { throw 'Not a Windows executable.' }
    $reader.BaseStream.Position = 0x3c
    $reader.BaseStream.Position = $reader.ReadUInt32()
    if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) { throw 'Expected an x64 PE executable.' }
} finally { $reader.Dispose() }

$temp = [IO.Directory]::CreateDirectory((Join-Path $output ([guid]::NewGuid().ToString()))).FullName
try {
    $payload = [IO.Directory]::CreateDirectory((Join-Path $temp 'payload')).FullName
    $ready = [IO.Directory]::CreateDirectory((Join-Path $temp 'ready')).FullName
    Copy-Item -LiteralPath $binary.FullName -Destination (Join-Path $payload 'untethered-iced.exe')
    Copy-Item -LiteralPath (Join-Path $templates 'Assets') -Destination $payload -Recurse
    $manifest = [xml]::new()
    $manifest.Load((Join-Path $templates 'AppxManifest.xml'))
    $id = $manifest.Package.Identity
    $id.SetAttribute('Version', $Version.ToString())
    $id.SetAttribute('Publisher', $publisher)
    $manifest.Save((Join-Path $payload 'AppxManifest.xml'))

    $file = "Untethered-$Version-x64.msix"
    $package = Join-Path $ready $file
    & $makeAppx pack /d $payload /p $package /h SHA256
    if ($LASTEXITCODE) { throw 'MakeAppx failed.' }
    $stamp = @()
    if ($TimestampUrl) { $stamp = @('/tr', $TimestampUrl.AbsoluteUri, '/td', 'SHA256') }
    & $signTool sign /fd SHA256 /s My /sha1 $CertificateThumbprint @stamp $package
    if ($LASTEXITCODE) { throw 'Signing failed.' }
    & $signTool verify /pa /v $package
    if ($LASTEXITCODE) { throw 'Package signature verification failed.' }

    $feedName = 'Untethered.appinstaller'
    $feed = [xml]::new()
    $feed.Load((Join-Path $templates $feedName))
    $feed.AppInstaller.SetAttribute('Uri', [uri]::new($BaseUri, $feedName).AbsoluteUri)
    $feed.AppInstaller.SetAttribute('Version', $Version.ToString())
    $main = $feed.AppInstaller.MainPackage
    foreach ($attr in 'Name', 'Publisher', 'Version', 'ProcessorArchitecture') {
        $main.SetAttribute($attr, $id.GetAttribute($attr))
    }
    $main.SetAttribute('Uri', [uri]::new($BaseUri, $file).AbsoluteUri)
    $feed.Save((Join-Path $ready $feedName))
    # Publish neither file locally unless the pair is complete. Renaming a
    # directory on this volume also refuses a concurrent build of this version.
    [IO.Directory]::Move($ready, $release)
    Write-Output $release
} finally { [IO.Directory]::Delete($temp, $true) }
