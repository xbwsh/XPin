# The test CLIs live outside dist and never forward commands to real devices.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Collector,
    [switch]$SkipRust
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..\..')).Path
$collectorPath = (Resolve-Path -LiteralPath $Collector).Path
$bin = [IO.Directory]::CreateDirectory((Join-Path $root '.build\tests\tools')).FullName
$csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$opts = @('/nologo','/utf8output','/codepage:65001','/platform:x64','/langversion:5')
& $collectorPath --self-test
if ($LASTEXITCODE -ne 0) { throw 'Sampler tests failed.' }
& $csc @opts "/out:$bin\adb.exe" (Join-Path $PSScriptRoot 'MockTool.cs')
if ($LASTEXITCODE -ne 0) { throw 'Could not build fixture CLI.' }
foreach ($name in 'hdc','idevice_id','ideviceinfo') {
    Copy-Item -LiteralPath "$bin\adb.exe" -Destination "$bin\$name.exe" -Force
}
$files = (Get-ChildItem -File -Filter '*.cs' -LiteralPath (Join-Path $PSScriptRoot '..\core')).FullName
& $csc @opts "/out:$bin\DeviceTests.exe" /r:System.Runtime.Serialization.dll $files (Join-Path $PSScriptRoot 'DeviceTests.cs')
if ($LASTEXITCODE -ne 0) { throw 'Could not build device tests.' }
& "$bin\DeviceTests.exe"
if ($LASTEXITCODE -ne 0) { throw 'Device tests failed.' }
Write-Output 'Device, identity, wireless confirmation and cancellation tests passed.'
$python = Get-Command python.exe -ErrorAction SilentlyContinue
if ($python -and $python.Source -notmatch '\\Microsoft\\WindowsApps\\') {
    & $python.Source -I -X utf8 -B (Join-Path $PSScriptRoot 'test_apple.py') $collectorPath $bin
    if ($LASTEXITCODE -ne 0) { throw 'Apple bridge integration tests failed.' }
    & $python.Source -I -X utf8 -B (Join-Path (Split-Path $collectorPath) 'IOSBridge.py') --self-test
    if ($LASTEXITCODE -ne 0) { throw 'iOS frame analysis tests failed.' }
} else {
    Write-Warning 'Python unavailable. Skipping Apple bridge integration tests.'
}
$thermal = (Get-ChildItem -File -Filter '*.cs' -LiteralPath (Join-Path $PSScriptRoot '..\thermal')).FullName
& $csc @opts "/out:$bin\ThermalTests.exe" /r:System.Runtime.Serialization.dll /r:System.IO.Compression.dll $files $thermal (Join-Path $PSScriptRoot 'ThermalTests.cs')
if ($LASTEXITCODE -ne 0) { throw 'Could not build thermal tests.' }
& "$bin\ThermalTests.exe"
if ($LASTEXITCODE -ne 0) { throw 'Thermal tests failed.' }
if (!$SkipRust) {
    $oldCollector = $env:XPIN_TEST_COLLECTOR
    $oldTools = $env:XPIN_TEST_TOOLS
    Push-Location -LiteralPath $root
    try {
        $env:XPIN_TEST_COLLECTOR = $collectorPath
        $env:XPIN_TEST_TOOLS = $bin
        & cargo test --offline --locked -p xpin-gpui capture_roundtrip -- --ignored
        if ($LASTEXITCODE -ne 0) { throw 'Capture integration test failed.' }
    } finally {
        Pop-Location
        $env:XPIN_TEST_COLLECTOR = $oldCollector
        $env:XPIN_TEST_TOOLS = $oldTools
    }
}
