# Build in an x64 Developer PowerShell, or use the workspace-local toolchain.
[CmdletBinding()]
param(
    [switch]$LocalTools,
    [switch]$Offline,
    [switch]$Test,
    [switch]$DirectOnly,
    [switch]$WithDeviceTools = $true,
    [string]$OutputDirectory = (Join-Path $PSScriptRoot 'dist')
)
$ErrorActionPreference = 'Stop'
$previous = @{}
function Set-XPinProcessValue([string] $Name, [string] $Value) {
    if (-not $previous.ContainsKey($Name)) {
        $previous[$Name] = [Environment]::GetEnvironmentVariable($Name, 'Process')
    }
    [Environment]::SetEnvironmentVariable($Name, $Value, 'Process')
}
function Invoke-XPinCargo([string[]] $Options) {
    $common = @('--locked')
    if ($Offline) { $common += '--offline' }
    & cargo @Options @common
    if ($LASTEXITCODE -ne 0) { throw "Cargo failed with exit code $LASTEXITCODE." }
}

$destination = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
Push-Location -LiteralPath $PSScriptRoot
try {
    if ($LocalTools) {
        $cache = Join-Path $PSScriptRoot '.build\gpui'
        $kits = Join-Path $cache 'winsdk\c'
        $where = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio\Installer\vswhere.exe'
        $install = & $where -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
        if (-not $install) { throw 'Install the x64 Visual C++ toolset.' }
        $vcRoot = Join-Path $install 'VC'
        $vc = (Get-ChildItem -LiteralPath "$vcRoot\Tools\MSVC" -Directory |
            Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1).FullName
        $ver = (Get-ChildItem -LiteralPath "$kits\Include" -Directory |
            Where-Object { Test-Path -LiteralPath "$kits\bin\$($_.Name)\x64\fxc.exe" } |
            Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1).Name
        $inc = "$kits\Include\$ver"
        if (-not $ver -or -not (Test-Path -LiteralPath "$cache\cargo\bin\cargo.exe")) {
            throw 'Local Rust / SDK cache is missing. Use a Developer PowerShell without -LocalTools.'
        }
        Set-XPinProcessValue CARGO_HOME "$cache\cargo"
        Set-XPinProcessValue RUSTUP_HOME "$cache\rustup"
        Set-XPinProcessValue CARGO_BUILD_JOBS '6'
        Set-XPinProcessValue VCToolsInstallDir "$vc\"
        Set-XPinProcessValue VSCMD_ARG_TGT_ARCH 'x64'
        Set-XPinProcessValue VCINSTALLDIR "$vcRoot\"
        Set-XPinProcessValue WindowsSdkDir "$kits\"
        Set-XPinProcessValue WindowsSDKVersion "$ver\"
        Set-XPinProcessValue WindowsSdkVerBinPath "$kits\bin\$ver\"
        Set-XPinProcessValue LIB "$vc\lib\x64;$kits\um\x64;$kits\ucrt\x64"
        Set-XPinProcessValue INCLUDE "$vc\include;$inc\ucrt;$inc\shared;$inc\um;$inc\winrt;$inc\cppwinrt"
        Set-XPinProcessValue PATH "$vc\bin\Hostx64\x64;$kits\bin\$ver\x64;$cache\cargo\bin;$env:PATH"
        Set-XPinProcessValue GPUI_FXC_PATH "$kits\bin\$ver\x64\fxc.exe"
        Set-XPinProcessValue CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER "$vc\bin\Hostx64\x64\link.exe"
        Set-XPinProcessValue CARGO_TARGET_DIR "$cache\target"
        [void][System.IO.Directory]::CreateDirectory("$cache\tmp")
        Set-XPinProcessValue TEMP "$cache\tmp"
        Set-XPinProcessValue TMP "$cache\tmp"
    } else {
        if (-not $env:GPUI_FXC_PATH) {
            $fxc = Get-Command fxc.exe -ErrorAction SilentlyContinue
            if ($fxc) { Set-XPinProcessValue GPUI_FXC_PATH $fxc.Source }
        }
        Set-XPinProcessValue CARGO_TARGET_DIR (Join-Path $PSScriptRoot 'target')
    }
    if (!$DirectOnly) {
        $archive = & .\platform\windows\perf\build-recorder.ps1 -OutputDirectory (Join-Path $PSScriptRoot '.build\android')
        Set-XPinProcessValue XPIN_ANDROID_RECORDER "$archive"
    } else {
        Set-XPinProcessValue XPIN_ANDROID_RECORDER ''
    }
    if ($Test) {
        Invoke-XPinCargo @('test','--workspace')
        Invoke-XPinCargo @('build','-p','xpin-ios')
        & .\platform\windows\tests\test.ps1 -Collector (Join-Path $env:CARGO_TARGET_DIR 'debug\XPin.Capture.exe')
    }
    if ($LocalTools) { Set-XPinProcessValue CARGO_TARGET_DIR "$cache\optimized" }
    Invoke-XPinCargo @('build','--release')
    [void][System.IO.Directory]::CreateDirectory($destination)
    foreach ($file in @('XPin.exe','XPin.Capture.exe','xpin-ios.exe','IOS.md')) {
        $src = Join-Path $env:CARGO_TARGET_DIR "release\$file"
        $out = Join-Path $destination $file
        if (-not (Test-Path -LiteralPath $out) -or
            (Get-FileHash -LiteralPath $src).Hash -ne (Get-FileHash -LiteralPath $out).Hash) {
            Copy-Item -LiteralPath $src -Destination $out
        }
    }
    $native = Join-Path $destination 'xpin-ios.exe'
    $check = (& $native check) | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0 -or !$check.Ready) { throw 'Native iOS helper failed its startup probe.' }
    Copy-Item -LiteralPath '.\crates\xpin-ios\MIT-Jackson-Coxson.txt' -Destination $destination
    Copy-Item -LiteralPath '.\LICENSE','.\README.md' -Destination $destination
    $zip = Join-Path $destination 'XPin-Windows-x64.zip'
    $bundle = @('XPin.exe','XPin.Capture.exe','xpin-ios.exe','IOS.md','LICENSE','README.md','MIT-Jackson-Coxson.txt') |
        ForEach-Object { Join-Path $destination $_ }
    if ($WithDeviceTools) {
        & .\platform\windows\prepare-device-tools.ps1 -OutputDirectory $destination -Files $bundle -Offline:$Offline
    } else {
        # A developer build must never replace the portable download.
        $zip = Join-Path $destination 'XPin-Windows-x64-dev.zip'
        Compress-Archive -LiteralPath $bundle -DestinationPath $zip -Force
    }
    Write-Output "Built $destination\XPin.exe and $zip"
} finally {
    Pop-Location
    foreach ($key in $previous.Keys) {
        # PowerShell 7.5+ preserves empty strings. A variable that did not
        # exist must be restored to null, not set to an empty value.
        if ($null -eq $previous[$key]) {
            [Environment]::SetEnvironmentVariable($key, [NullString]::Value, 'Process')
        } else {
            [Environment]::SetEnvironmentVariable($key, $previous[$key], 'Process')
        }
    }
}
