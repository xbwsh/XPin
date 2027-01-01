# Build the portable ZIP from a fixed file list. Existing tools, private ADB
# keys, recordings and unrelated files in OutputDirectory are never archived.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$OutputDirectory,
    [Parameter(Mandatory)][string[]]$Files,
    [switch]$Offline
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
Add-Type -AssemblyName System.IO.Compression
$cache = [IO.Directory]::CreateDirectory((Join-Path $PSScriptRoot '..\..\.build\devices')).FullName
$system = [Environment]::SystemDirectory
$android = 'https://dl.google.com/android/repository/platform-tools_r37.0.3-win.zip'
$androidHash = '89d108360a3bf2924d3bea837239edaccc22fd6ff5befd3787c4348a9fe4f09d'
$sdk = 'https://repo.huaweicloud.com/openharmony/os/6.0-Release/ohos-sdk-windows_linux-public.tar.gz'
$sdkHash = 'a315834ac133625efc912bd078f3e2b2550868d04aef1b5aa4f9679c8b3c9d8e'
$toolchain = 'windows/toolchains-windows-x64-6.0.0.47-Beta1.zip'
$toolsHash = '57835bb3b1e235ee5c5c1ff2939a6a685df18ee6774839cc0571e6210f943677'

function Test-XPinArchive([string]$Path, [string]$Digest) {
    if ((Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -ne $Digest) {
        throw "SHA-256 mismatch for $Path"
    }
}
function Get-XPinArchive([string]$Url, [string]$Digest) {
    $archive = Join-Path $cache ([IO.Path]::GetFileName($Url))
    if (!(Test-Path -LiteralPath $archive -PathType Leaf)) {
        if ($Offline) { throw "Missing $archive. Prepare the tools once without -Offline." }
        $temp = "$archive.part"
        & "$system\curl.exe" --fail --location --proto '=https' --proto-redir '=https' --retry 2 --output $temp $Url
        if ($LASTEXITCODE -ne 0) { throw "Download failed for $Url" }
        Test-XPinArchive $temp $Digest
        Move-Item -LiteralPath $temp -Destination $archive -Force
    } else {
        Test-XPinArchive $archive $Digest
    }
    return $archive
}

$adb = Get-XPinArchive $android $androidHash
$hdc = Join-Path $cache $toolchain
if (!(Test-Path -LiteralPath $hdc -PathType Leaf)) {
    $archive = Get-XPinArchive $sdk $sdkHash
    & "$system\tar.exe" -xf $archive -C $cache $toolchain
    if ($LASTEXITCODE -ne 0) { throw 'OpenHarmony SDK extraction failed.' }
}
Test-XPinArchive $hdc $toolsHash

$stage = [IO.Directory]::CreateDirectory((Join-Path $cache ("bundle-" + [guid]::NewGuid().ToString('N')))).FullName
$members = [ordered]@{}
function Expand-XPinTools([string]$Zip, [string]$Prefix, [string]$Folder, [string[]]$Names) {
    $inputZip = [IO.Compression.ZipFile]::OpenRead($Zip)
    try {
        [void][IO.Directory]::CreateDirectory((Join-Path $stage "tools/$Folder"))
        foreach ($name in $Names) {
            $entry = $inputZip.GetEntry("$Prefix/$name")
            if (!$entry -or !$entry.Length) { throw "Missing $name in $Zip" }
            $key = "tools/$Folder/$name"
            $path = Join-Path $stage $key
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $path)
            $members.Add($key, $path)
        }
    } finally { $inputZip.Dispose() }
}

try {
    foreach ($file in $Files) {
        $members.Add([IO.Path]::GetFileName($file), $file)
    }
    Expand-XPinTools $adb 'platform-tools' 'platform-tools' @('adb.exe','AdbWinApi.dll','AdbWinUsbApi.dll','NOTICE.txt','source.properties')
    Expand-XPinTools $hdc 'toolchains' 'openharmony' @('hdc.exe','libusb_shared.dll','NOTICE.txt')
    $members.Add('tools/DEVICE-TOOLS.md', (Join-Path $PSScriptRoot 'DEVICE-TOOLS.md'))
    $oldPath = $env:PATH
    try {
        $env:PATH = $system
        $info = & $members['tools/platform-tools/adb.exe'] version
        if ($LASTEXITCODE -ne 0 -or !($info -match 'Android Debug Bridge version 1\.0\.41') -or !($info -match 'Version 37\.0\.3-')) {
            throw 'Unexpected ADB version'
        }
        $version = & $members['tools/openharmony/hdc.exe'] -v
        if ($LASTEXITCODE -ne 0 -or !$version) { throw 'HDC self-check failed.' }
        Write-Output "Verified ADB 37.0.3 and HDC $version"
    } finally { $env:PATH = $oldPath }
    $name = 'XPin-Windows-x64.zip'
    $result = Join-Path $stage $name
    $outZip = [IO.Compression.ZipFile]::Open($result, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($key in $members.Keys) {
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($outZip, $members[$key], $key, [IO.Compression.CompressionLevel]::Optimal)
        }
    } finally { $outZip.Dispose() }
    $check = [IO.Compression.ZipFile]::OpenRead($result)
    try {
        if ($check.Entries.Count -ne $members.Count) { throw 'Unexpected ZIP entries.' }
        foreach ($key in $members.Keys) {
            if (!$check.GetEntry($key)) { throw "Missing $key in portable ZIP." }
            if ($key.StartsWith('tools/')) {
                $out = Join-Path $OutputDirectory $key
                [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($out))
                Copy-Item -LiteralPath $members[$key] -Destination $out -Force
            }
        }
    } finally { $check.Dispose() }
    Copy-Item -LiteralPath $result -Destination (Join-Path $OutputDirectory $name) -Force
} finally {
    # Only remove the private, randomly named staging directory from this run.
    if ([IO.Path]::GetDirectoryName($stage) -eq $cache -and [IO.Path]::GetFileName($stage) -match '^bundle-[a-f0-9]{32}$') {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
}
