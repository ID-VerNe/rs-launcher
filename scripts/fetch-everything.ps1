param(
    [string]$BundleVersion = "v0.11.0",
    [string]$BundleAsset = "Everything.v1.5.0.1416b_IbEverythingExt_v0.11.0.zip",
    [string]$ExpectedSha256 = "36ed74988d47f8577d19f329659141630509e05cc3a47be3c95100694289cebf",
    [string]$OutDir = (Join-Path $PSScriptRoot "..\vendor\everything")
)

$ErrorActionPreference = "Stop"

$expectedHash = $ExpectedSha256.Trim().ToLowerInvariant()
if ($expectedHash -notmatch '^[0-9a-f]{64}$') {
    throw "Invalid ExpectedSha256 value: '$ExpectedSha256'. Must be a 64-character hex SHA-256 digest."
}

$url = "https://github.com/Chaoses-Ib/IbEverythingExt/releases/download/$BundleVersion/$BundleAsset"
$tmpZip = Join-Path $env:TEMP $BundleAsset

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

Write-Host "Downloading $url ..."
$systemCurl = if ($env:SystemRoot) { Join-Path $env:SystemRoot "System32\curl.exe" } else { "C:\Windows\System32\curl.exe" }
if (Test-Path $systemCurl) {
    & $systemCurl -fsSL --retry 3 --proto =https --proto-redir =https -o $tmpZip -- $url
    if ($LASTEXITCODE -ne 0) {
        Invoke-WebRequest -Uri $url -OutFile $tmpZip -UseBasicParsing
    }
} else {
    Invoke-WebRequest -Uri $url -OutFile $tmpZip -UseBasicParsing
}

$hash = (Get-FileHash -Path $tmpZip -Algorithm SHA256).Hash.ToLowerInvariant()
Write-Host "SHA256: $hash"
if ($hash -ne $expectedHash) {
    Remove-Item -Force $tmpZip -ErrorAction SilentlyContinue
    throw "SHA-256 mismatch for $BundleAsset! Expected: $expectedHash, Actual: $hash"
}

$extractTmp = Join-Path $env:TEMP "everything_extract_$PID"
if (Test-Path $extractTmp) { Remove-Item -Recurse -Force $extractTmp }
Expand-Archive -Path $tmpZip -DestinationPath $extractTmp -Force

$exeItem = Get-ChildItem -Path $extractTmp -Recurse -Filter "Everything.exe" | Select-Object -First 1
if (-not $exeItem) {
    throw "Everything.exe not found inside archive."
}
$evRoot = $exeItem.Directory.FullName

# Clean stale staged files in OutDir while preserving directory itself.
Get-ChildItem -Path $OutDir -Force -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force

# Core Everything 1.5 portable files (No_Alpha_Instance keeps IPC class as EVERYTHING_TASKBAR_NOTIFICATION).
foreach ($name in @("Everything.exe", "Everything.lng", "No_Alpha_Instance", "WindowsCodecs.dll", "License.txt")) {
    $src = Join-Path $evRoot $name
    if (Test-Path $src) {
        Copy-Item -Path $src -Destination (Join-Path $OutDir $name) -Force
    }
}

# Ensure No_Alpha_Instance marker exists even if upstream changes packaging.
$noAlpha = Join-Path $OutDir "No_Alpha_Instance"
if (-not (Test-Path $noAlpha)) {
    New-Item -ItemType File -Path $noAlpha -Force | Out-Null
}

# Stage IbEverythingExt pinyin plugin (skip server plugins & auto-updater to keep bundle lean).
$pluginDllSrc = Join-Path $evRoot "Plugins\IbEverythingExt.dll"
if (-not (Test-Path $pluginDllSrc)) {
    throw "Plugins\IbEverythingExt.dll not found inside archive."
}
$pluginsOut = Join-Path $OutDir "Plugins"
$pluginCfgOut = Join-Path $pluginsOut "IbEverythingExt"
New-Item -ItemType Directory -Force -Path $pluginCfgOut | Out-Null
Copy-Item -Path $pluginDllSrc -Destination (Join-Path $pluginsOut "IbEverythingExt.dll") -Force

$cfgSrc = Join-Path $evRoot "Plugins\IbEverythingExt\config.yaml"
if (Test-Path $cfgSrc) {
    $cfg = Get-Content -Path $cfgSrc -Raw -Encoding UTF8
    # Enable pinyin search + partial match for live typing; disable Explorer injection & auto-update popups.
    $cfg = $cfg -replace '(?m)(^pinyin_search:[\s\S]*?^\s+enable:\s*)null\b', '${1}true'
    $cfg = $cfg -replace '(?m)(^pinyin_search:[\s\S]*?^\s+allow_partial_match:\s*)false\b', '${1}true'
    $cfg = $cfg -replace '(?m)(^\s+inject:\s*)true\b', '${1}false'
    $cfg = $cfg -replace '(?m)(^\s+inject_explorer:\s*)true\b', '${1}false'
    $cfg = $cfg -replace '(?m)(^update:[\s\S]*?^\s+check:\s*)true\b', '${1}false'
    Set-Content -Path (Join-Path $pluginCfgOut "config.yaml") -Value $cfg -Encoding UTF8 -NoNewline
}

Remove-Item -Recurse -Force $extractTmp
Remove-Item -Force $tmpZip

Write-Host "Staged Everything 1.5 + IbEverythingExt ($BundleVersion) in $OutDir"
Get-ChildItem -Recurse $OutDir | Select-Object FullName, Length
