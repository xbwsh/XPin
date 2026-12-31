# Build the same API 26 app_process worker as scripts/build-app-catalog.sh.
# Only emit the absolute archive name to the success stream, for csc /resource.
[CmdletBinding()]
param([Parameter(Mandatory = $true)][string]$OutputDirectory)
$ErrorActionPreference = 'Stop'
$project = Split-Path -Parent $PSScriptRoot
$roots = @($env:ANDROID_HOME, $env:ANDROID_SDK_ROOT, (Join-Path $env:LOCALAPPDATA 'Android\Sdk'),
           (Join-Path $env:USERPROFILE 'AppData\Local\Android\Sdk'))
$sdk = $roots | Where-Object { $_ -and (Test-Path -LiteralPath (Join-Path $_ 'platforms')) -and
    (Test-Path -LiteralPath (Join-Path $_ 'build-tools')) } | Select-Object -First 1
$compiler = if ($env:JAVA_HOME) { Join-Path $env:JAVA_HOME 'bin\javac.exe' }
if (!$compiler -or !(Test-Path -LiteralPath $compiler)) {
    $compiler = (Get-Command javac.exe -ErrorAction SilentlyContinue | Select-Object -First 1).Source
}
if (!$sdk -or !$compiler) {
    Write-Warning 'Android SDK or JDK missing. Building with direct polling only.'
    return
}
$java = Join-Path (Split-Path -Parent $compiler) 'java.exe'
$platform = Get-ChildItem -Directory -LiteralPath (Join-Path $sdk 'platforms') |
    Where-Object { $_.Name -match '^android-\d+$' -and [int]$_.Name.Substring(8) -ge 26 -and
        (Test-Path -LiteralPath (Join-Path $_.FullName 'android.jar')) } |
    Sort-Object { [int]$_.Name.Substring(8) } -Descending | Select-Object -First 1
$tools = Get-ChildItem -Directory -LiteralPath (Join-Path $sdk 'build-tools') |
    Where-Object { $_.Name -match '^\d+\.\d+\.\d+$' -and
        (Test-Path -LiteralPath (Join-Path $_.FullName 'lib\d8.jar')) } |
    Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
if (!$tools -or !$platform -or !(Test-Path -LiteralPath $java)) {
    Write-Warning 'Android platform, D8 or Java missing. Building with direct polling only.'
    return
}
$android = Join-Path $platform.FullName 'android.jar'
$d8 = Join-Path $tools.FullName 'lib\d8.jar'
$dest = [IO.Directory]::CreateDirectory($OutputDirectory).FullName
$classes = [IO.Directory]::CreateDirectory((Join-Path $dest 'recorder-classes')).FullName
$archive = Join-Path $dest 'XPinRecorder.zip'
$sources = @('XPinRecorder.java','XPinRing.java','XPinCommand.java') |
    ForEach-Object { Join-Path $project "android\$_" }
& $compiler --release 8 -Xlint:-options -encoding UTF-8 -classpath $android -d $classes @sources | Out-Host
if ($LASTEXITCODE -ne 0) { throw 'Android worker compilation failed.' }
$inputClasses = @('XPinRecorder.class','XPinRing.class','XPinRing$Delta.class','XPinCommand.class') |
    ForEach-Object { Join-Path $classes $_ }
& $java -cp $d8 com.android.tools.r8.D8 --min-api 26 --lib $android --output $archive @inputClasses | Out-Host
if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $archive)) { throw 'D8 failed to package XPinRecorder.' }
Write-Output $archive
