param(
    [switch]$EmbedEverything,
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
$vendorDir = Join-Path $root "vendor\everything"
$evExe = Join-Path $vendorDir "Everything.exe"
$evLic = Join-Path $vendorDir "License.txt"
$distDir = Join-Path $root "dist"

if (-not (Test-Path $evExe)) {
    Write-Host "Everything.exe missing in vendor/everything, fetching..."
    & (Join-Path $PSScriptRoot "fetch-everything.ps1")
}

Push-Location $root
try {
    if (-not $SkipBuild) {
        if ($EmbedEverything) {
            Write-Host "Building release WITH embedded Everything..."
            cargo build --release --features embed-everything
        } else {
            Write-Host "Building standard lightweight release (side-by-side Everything)..."
            cargo build --release
        }
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed." }
    }

    $exeSrc = Join-Path $root "target\release\launcher.exe"
    if (-not (Test-Path $exeSrc)) { throw "Built binary not found: $exeSrc" }

    if ($EmbedEverything) {
        $stageDir = Join-Path $distDir "rs-launcher-embedded"
        if (Test-Path $stageDir) { Remove-Item -Recurse -Force $stageDir }
        New-Item -ItemType Directory -Force -Path $stageDir | Out-Null
        Copy-Item $exeSrc (Join-Path $stageDir "launcher.exe") -Force
        $licSrc = if (Test-Path $evLic) { $evLic } else { Join-Path $root "installer\Everything-License.txt" }
        if (Test-Path $licSrc) {
            Copy-Item $licSrc (Join-Path $stageDir "Everything-License.txt") -Force
        }
        $zipPath = Join-Path $distDir "rs-launcher-embedded.zip"
        if (Test-Path $zipPath) { Remove-Item -Force $zipPath }
        Compress-Archive -Path (Join-Path $stageDir "*") -DestinationPath $zipPath -Force
        Write-Host "Embedded bundle ready: $zipPath"
        Get-Item $zipPath, (Join-Path $stageDir "launcher.exe") | Select-Object Name, Length
    } else {
        $stageDir = Join-Path $distDir "rs-launcher-portable"
        $stageEv = Join-Path $stageDir "everything"
        if (Test-Path $stageDir) { Remove-Item -Recurse -Force $stageDir }
        New-Item -ItemType Directory -Force -Path $stageEv | Out-Null
        Copy-Item $exeSrc (Join-Path $stageDir "launcher.exe") -Force
        Copy-Item $evExe (Join-Path $stageEv "Everything.exe") -Force
        foreach ($extra in @("No_Alpha_Instance", "Everything.lng", "WindowsCodecs.dll")) {
            $extraSrc = Join-Path $vendorDir $extra
            if (Test-Path $extraSrc) {
                Copy-Item $extraSrc (Join-Path $stageEv $extra) -Force
            }
        }
        $pluginsSrc = Join-Path $vendorDir "Plugins"
        if (Test-Path $pluginsSrc) {
            Copy-Item -Path $pluginsSrc -Destination (Join-Path $stageEv "Plugins") -Recurse -Force
        }
        $licSrc = if (Test-Path $evLic) { $evLic } else { Join-Path $root "installer\Everything-License.txt" }
        if (Test-Path $licSrc) {
            Copy-Item $licSrc (Join-Path $stageEv "License.txt") -Force
        }
        @"
[Everything]
alpha_instance=0
run_in_background=1
run_as_admin=1
show_tray_icon=0
check_for_updates_on_startup=0
ipc=1
auto_include_fixed_volumes=1
auto_include_removable_volumes=0
create_usn_journal=1
show_window_on_startup=0
allow_multiple_instances=0
exclude_list_enabled=1
exclude_folders=node_modules;.pnpm;.pnpm-store;.npm;.yarn;bower_components;.venv;venv;.virtualenv;__pycache__;site-packages;.conda;miniconda3;anaconda3;.cargo;.rustup;*\target\debug;*\target\release;*\go\pkg;.gradle;.m2;.nuget;.git;.cache;$Recycle.Bin;*\WinSxS;*\WindowsApps;*\Windows\Recent;*\Windows\Prefetch;*\CrashDumps;*\WER\ReportArchive
"@ | Set-Content -Path (Join-Path $stageEv "Everything.ini") -Encoding ASCII
        if (Test-Path (Join-Path $stageEv "Plugins\IbEverythingExt.dll")) {
            @"
[IbEverythingExt.dll]
enabled=1
"@ | Set-Content -Path (Join-Path $stageEv "Plugins.ini") -Encoding ASCII
        }

        $zipPath = Join-Path $distDir "rs-launcher-portable.zip"
        if (Test-Path $zipPath) { Remove-Item -Force $zipPath }
        Compress-Archive -Path (Join-Path $stageDir "*") -DestinationPath $zipPath -Force
        Write-Host "Portable bundle ready: $zipPath"
        Get-Item $zipPath, (Join-Path $stageDir "launcher.exe"), (Join-Path $stageEv "Everything.exe") | Select-Object Name, Length

        $iscc = Get-Command iscc -ErrorAction SilentlyContinue
        if (-not $iscc -and (Test-Path "C:\Program Files (x86)\Inno Setup 6\ISCC.exe")) {
            $iscc = "C:\Program Files (x86)\Inno Setup 6\ISCC.exe"
        }
        if ($iscc) {
            Write-Host "Inno Setup detected, building installer..."
            & $iscc (Join-Path $root "installer\rs-launcher.iss")
        } else {
            Write-Host "Note: Inno Setup (ISCC.exe) not found; skipped .exe installer compilation. Run ISCC installer\rs-launcher.iss after installing Inno Setup 6."
        }
    }
} finally {
    Pop-Location
}
