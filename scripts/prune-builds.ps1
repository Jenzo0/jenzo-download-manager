# Keeps ONLY the current version in build/{installers,portable,extension}
# and cleans bloated Cargo target caches so build/ never balloons in size.
param(
  [string]$Mode = "post",
  [switch]$CleanTarget
)
$ErrorActionPreference = "SilentlyContinue"
$root = Split-Path -Parent $PSScriptRoot
$repoRoot = Split-Path -Parent $root
$buildDir = Join-Path $repoRoot "build"
$currentVer = (Get-Content (Join-Path $root "app\src-tauri\tauri.conf.json") | ConvertFrom-Json).version

if ($Mode -eq "pre-extension") {
  $extDir = Join-Path $buildDir "extension"
  if (Test-Path $extDir) {
    Get-ChildItem -Path $extDir -Force | Remove-Item -Recurse -Force
  }
  exit 0
}

# 1. Installers: keep ONLY current version setup/msi files
$instDir = Join-Path $buildDir "installers"
if (Test-Path $instDir) {
  Get-ChildItem -Path $instDir -File | Where-Object {
    $_.Name -notlike "*_$currentVer*" -and $_.Name -notlike "*-$currentVer*"
  } | Remove-Item -Force
}

# 2. Portable: keep ONLY current version portable folder and ZIP
$portDir = Join-Path $buildDir "portable"
if (Test-Path $portDir) {
  Get-ChildItem -Path $portDir -Directory | Where-Object {
    $_.Name -ne "Jenzo-$currentVer-portable"
  } | Remove-Item -Recurse -Force
  Get-ChildItem -Path $portDir -File | Where-Object {
    $_.Name -ne "Jenzo-$currentVer-windows-x64-portable.zip"
  } | Remove-Item -Force
}

# 3. Extension: remove any archived old v* subfolders
$extDir = Join-Path $buildDir "extension"
if (Test-Path $extDir) {
  Get-ChildItem -Path $extDir -Directory -Filter "v*" | Remove-Item -Recurse -Force
}

# 4. Target cache hygiene: remove debug/incremental/tmp bloat (or full target when -CleanTarget)
function Remove-DirFast([string]$Path) {
  if (-not (Test-Path $Path)) { return }
  Remove-Item -LiteralPath $Path -Recurse -Force -ErrorAction SilentlyContinue
  if (Test-Path $Path) {
    cmd /c "rd /s /q `"$Path`"" > $null 2>&1
  }
  if (Test-Path $Path) {
    Remove-Item -LiteralPath $Path -Recurse -Force -ErrorAction SilentlyContinue
  }
}

$targetDir = Join-Path $buildDir "target"
if (Test-Path $targetDir) {
  if ($CleanTarget) {
    Remove-DirFast $targetDir
  } else {
    foreach ($rel in @("debug", "dist", "tmp", "release\bundle", "release\incremental")) {
      Remove-DirFast (Join-Path $targetDir $rel)
    }
    Get-ChildItem -Path $targetDir -Directory | Where-Object { $_.Name -like "*-windows-*" } | ForEach-Object {
      foreach ($sub in @("debug", "release\incremental", "release\bundle")) {
        Remove-DirFast (Join-Path $_.FullName $sub)
      }
    }
  }
}
