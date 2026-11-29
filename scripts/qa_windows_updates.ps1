# Interactive acceptance on a disposable *native Windows* desktop. The two
# release directories come from package-windows.ps1 with the same -BaseUri.
# Serve the initially empty WebRoot at that URI throughout the test.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$FirstRelease,
    [Parameter(Mandatory)][string]$NextRelease,
    [Parameter(Mandatory)][string]$WebRoot
)
$ErrorActionPreference = 'Stop'
$name = 'io.github.koalexbear.Untethered'
if (Get-AppxPackage -Name $name) { throw 'Use a disposable Windows account with no Untethered package installed.' }
if ($env:UNTETHERED_PROFILE) { throw 'Unset UNTETHERED_PROFILE in the test account before running this check.' }
if (!(Test-Path -LiteralPath $WebRoot -PathType Container) -or (Get-ChildItem -Force -LiteralPath $WebRoot)) {
    throw 'WebRoot must be an existing empty directory for this test.'
}
function Read-Release($Directory) {
    $feed = Join-Path $Directory 'Untethered.appinstaller'
    $xml = [xml]::new()
    $xml.Load($feed)
    $main = $xml.AppInstaller.MainPackage
    if ($main.Name -ne $name) { throw 'Unexpected package identity.' }
    $file = Get-Item -LiteralPath (Join-Path $Directory ([uri]$main.Uri).Segments[-1])
    if ((Get-AuthenticodeSignature -LiteralPath $file.FullName).Status -ne 'Valid') { throw "Untrusted package: $file" }
    @{ Feed = $feed; Uri = $xml.AppInstaller.Uri; File = $file; Version = [version]$main.Version; Publisher = $main.Publisher }
}
function Confirm-Version($Release) {
    $pkg = Get-AppxPackage -Name $name
    if (!$pkg -or [version]$pkg.Version -ne $Release.Version -or $pkg.Publisher -ne $Release.Publisher) {
        throw "Expected installed version $($Release.Version) of $name."
    }
    $pkg
}
function Identity($Package) {
    $profile = Join-Path $env:LOCALAPPDATA "Packages\$($Package.PackageFamilyName)\LocalState\profile\matrix-sdk"
    $session = Get-Content -Raw -LiteralPath (Join-Path $profile 'session.json') | ConvertFrom-Json
    if (!$session.session.user_id -or !$session.session.device_id) { throw 'No signed-in Matrix device found.' }
    "$($session.session.user_id)|$($session.session.device_id)"
}
$first = Read-Release $FirstRelease
$next = Read-Release $NextRelease
if ($next.Version -le $first.Version -or $first.Publisher -ne $next.Publisher -or $first.Uri -ne $next.Uri) {
    throw 'Use increasing versions from the same publisher and feed URI.'
}
Copy-Item -LiteralPath $first.File.FullName -Destination $WebRoot
Copy-Item -LiteralPath $first.Feed -Destination $WebRoot
Start-Process $first.Uri
Read-Host 'Open the downloaded .appinstaller, install, sign in, and read a message in an encrypted room. Quit from the tray, then press Enter'
$old = Confirm-Version $first
$device = Identity $old

# Corrupt actual payload bytes, not ZIP metadata. The stale block map and
# signature must not authorize this replacement.
Add-Type -AssemblyName System.IO.Compression.FileSystem
$bad = Join-Path $WebRoot $next.File.Name
Copy-Item -LiteralPath $next.File.FullName -Destination $bad
$zip = [IO.Compression.ZipFile]::Open($bad, 'Update')
try {
    $stream = $zip.GetEntry('untethered-iced.exe').Open()
    try {
        $stream.Position = 1024
        $byte = $stream.ReadByte()
        if ($byte -lt 0) { throw 'Missing executable payload.' }
        $stream.Position = 1024
        $stream.WriteByte($byte -bxor 1)
    } finally { $stream.Dispose() }
} finally { $zip.Dispose() }
$rejected = $false
try { Add-AppxPackage -Path $bad -ErrorAction Stop }
catch { $rejected = $true; Write-Host "Tampered MSIX rejected: $($_.Exception.Message)" }
if (!$rejected) { throw 'Windows accepted the tampered update.' }
$null = Confirm-Version $first

Copy-Item -Force -LiteralPath $next.File.FullName -Destination $bad
Copy-Item -Force -LiteralPath $next.Feed -Destination (Join-Path $WebRoot 'Untethered.appinstaller')
Read-Host 'Launch Untethered from Start. Quit and relaunch to allow App Installer to finish updating. Confirm the same encrypted message opens without sign-in, then press Enter'
$new = Confirm-Version $next
if ($new.PackageFamilyName -ne $old.PackageFamilyName -or (Identity $new) -ne $device) {
    throw 'The update did not preserve the Matrix device.'
}
Write-Host "PASS: tampered update refused; upgraded $($old.Version) to $($new.Version) with the same device."
