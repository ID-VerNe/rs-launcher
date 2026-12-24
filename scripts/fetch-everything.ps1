param(
    [string]$Version = "1.4.1.1032",
    [string]$Arch = "x64",
    [string]$OutDir = (Join-Path $PSScriptRoot "..\vendor\everything")
)

$ErrorActionPreference = "Stop"

$url = "https://www.voidtools.com/Everything-$Version.$Arch.zip"
$tmpZip = Join-Path $env:TEMP "Everything-$Version.$Arch.zip"

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

Write-Host "Downloading $url ..."
Invoke-WebRequest -Uri $url -OutFile $tmpZip -UseBasicParsing

$hash = (Get-FileHash -Path $tmpZip -Algorithm SHA256).Hash
Write-Host "SHA256: $hash"

$extractTmp = Join-Path $env:TEMP "everything_extract_$PID"
if (Test-Path $extractTmp) { Remove-Item -Recurse -Force $extractTmp }
Expand-Archive -Path $tmpZip -DestinationPath $extractTmp -Force

$exeSrc = Join-Path $extractTmp "Everything.exe"
if (-not (Test-Path $exeSrc)) {
    throw "Everything.exe not found inside archive."
}

Copy-Item -Path $exeSrc -Destination (Join-Path $OutDir "Everything.exe") -Force
$licenseSrc = Join-Path $extractTmp "License.txt"
if (Test-Path $licenseSrc) {
    Copy-Item -Path $licenseSrc -Destination (Join-Path $OutDir "License.txt") -Force
}

Remove-Item -Recurse -Force $extractTmp
Remove-Item -Force $tmpZip

Write-Host "Staged Everything $Version ($Arch) in $OutDir"
Get-ChildItem $OutDir | Select-Object Name, Length
