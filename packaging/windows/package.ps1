# Builds the Windows installers (.exe and .msi) with libmpv inside.
#
# Usage, from anywhere:
#   powershell -ExecutionPolicy Bypass -File packaging\windows\package.ps1
# Options:
#   -Bundles nsis    build only the .exe installer (default: nsis,msi)
# Needs: Rust, the Visual C++ build tools, tauri-cli v2, and MSYS2 for the
# first build of libmpv. The script says how to get whatever is missing.
# Plain ASCII on purpose: Windows PowerShell 5 misreads anything else.
param(
  [string]$Bundles = "nsis,msi",
  [string]$Msys2 = "C:\msys64"
)
$ErrorActionPreference = "Stop"

$Root = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$OutDir = Join-Path $Root "build\windows"
$Dll = Join-Path $OutDir "libmpv-2.dll"
$LibmpvScript = Join-Path $PSScriptRoot "build-libmpv.sh"
$LimitBytes = 50000000

function Step($text) { Write-Host ""; Write-Host "==> $text" }
function Has($name) { [bool](Get-Command $name -ErrorAction SilentlyContinue) }
function Check($what) {
  if ($LASTEXITCODE -ne 0) { throw "$what failed (exit code $LASTEXITCODE)" }
}

# The same stamp that build-libmpv.sh writes and checks.
function LibmpvIsReady {
  $stamp = Join-Path $OutDir ".build-stamp"
  if (-not ((Test-Path $Dll) -and (Test-Path $stamp) -and (Test-Path (Join-Path $OutDir "licenses")))) {
    return $false
  }
  $hash = (Get-FileHash $LibmpvScript -Algorithm SHA256).Hash
  return (Get-Content $stamp -Raw).Trim() -eq $hash
}

# ---- What is missing? ------------------------------------------------------
$needLibmpv = -not (LibmpvIsReady)
$missing = @()
if (-not (Has "cargo")) {
  $missing += "Rust:              winget install Rustlang.Rustup"
}
$vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
$vc = $null
if (Test-Path $vswhere) {
  $vc = & $vswhere -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
}
if (-not $vc) {
  $missing += 'Visual C++ tools:  winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"'
}
if ($needLibmpv -and -not (Test-Path (Join-Path $Msys2 "usr\bin\bash.exe"))) {
  $missing += "MSYS2:             winget install MSYS2.MSYS2   (or pass -Msys2 <folder>)"
}
if ($needLibmpv -and $Root.Contains(" ")) {
  $missing += "A folder without spaces in its path. This one is: $Root"
}
if ($missing.Count -gt 0) {
  Write-Host "Missing:"
  $missing | ForEach-Object { Write-Host "  $_" }
  Write-Host "Install these, open a new PowerShell window, and run this script again."
  exit 1
}

Push-Location $Root
try {
  if (-not (Has "cargo-tauri")) {
    Step "Installing the Tauri CLI (once)"
    cargo install tauri-cli --version "^2" --locked
    Check "Installing tauri-cli"
  }

  # ---- libmpv --------------------------------------------------------------
  if ($needLibmpv) {
    $bash = Join-Path $Msys2 "usr\bin\bash.exe"
    $env:MSYSTEM = "MINGW64"
    $env:CHERE_INVOKING = "1"
    $packages = "mingw-w64-x86_64-gcc mingw-w64-x86_64-meson mingw-w64-x86_64-ninja " +
      "mingw-w64-x86_64-pkgconf mingw-w64-x86_64-nasm mingw-w64-x86_64-zlib " +
      "mingw-w64-x86_64-libiconv make diffutils curl"
    & $bash -lc "pacman -Q $packages >/dev/null 2>&1"
    if ($LASTEXITCODE -ne 0) {
      Step "Installing build tools into MSYS2 (once)"
      # The first update may replace MSYS2's own core and stop there.
      & $bash -lc "pacman -Syu --noconfirm"
      & $bash -lc "pacman -Su --noconfirm --needed $packages"
      Check "Installing MSYS2 packages"
    }
    Step "Building libmpv (only when its script changes; this takes a while)"
    & $bash -lc "bash packaging/windows/build-libmpv.sh"
    Check "Building libmpv"
  } else {
    Step "libmpv is up to date"
  }

  # ---- The app -------------------------------------------------------------
  Step "Building Popcorn"
  # tauri.windows.conf.json is picked up by its name.
  cargo tauri build --bundles $Bundles
  Check "Building Popcorn"
} finally {
  Pop-Location
}

$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root "src-tauri\target" }
$version = (Get-Content (Join-Path $Root "src-tauri\tauri.conf.json") -Raw | ConvertFrom-Json).version
$bundle = Join-Path $target "release\bundle"
$files = @(Get-ChildItem -LiteralPath $bundle -Recurse -File)
$installers = @($files | Where-Object {
    $_.Name.StartsWith("Popcorn_${version}_") -and ($_.Extension -in ".exe", ".msi")
  })
if ($installers.Count -eq 0) {
  throw "No installer for version $version in $bundle. Found: $($files.FullName -join ', ')"
}
Step "Done"
foreach ($file in $installers) {
  Write-Host ("  {0}  ({1:N1} MB)" -f $file.FullName, ($file.Length / 1e6))
  if ($file.Length -gt $LimitBytes) { throw "$($file.Name) is over the 50 MB limit" }
}
