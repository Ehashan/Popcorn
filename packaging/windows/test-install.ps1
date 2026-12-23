# Installs the .exe silently, checks that libmpv loads and that the app stays
# open. Meant for CI: it replaces an installed Popcorn and leaves it installed.
#
# Usage: packaging\windows\test-install.ps1 -Installer <path to the .exe>
param([Parameter(Mandatory = $true)][string]$Installer)
$ErrorActionPreference = "Stop"

$setup = Start-Process -FilePath $Installer -ArgumentList "/S" -Wait -PassThru
if ($setup.ExitCode -ne 0) { throw "The installer failed (exit code $($setup.ExitCode))" }

$folder = Join-Path $env:LOCALAPPDATA "Popcorn"
$app = Join-Path $folder "popcorn.exe"
$dll = Join-Path $folder "libmpv-2.dll"
foreach ($file in $app, $dll, (Join-Path $folder "licenses\THIRD_PARTY.md")) {
  if (-not (Test-Path $file)) { throw "Not installed: $file" }
}

Add-Type -Namespace Popcorn -Name Loader -MemberDefinition @"
[DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
public static extern System.IntPtr LoadLibraryW(string path);
"@
if ([Popcorn.Loader]::LoadLibraryW($dll) -eq [IntPtr]::Zero) {
  $code = [Runtime.InteropServices.Marshal]::GetLastWin32Error()
  throw "libmpv-2.dll does not load (error $code)"
}
Write-Host "libmpv loads"

$process = Start-Process -FilePath $app -PassThru
Start-Sleep -Seconds 10
if ($process.HasExited) { throw "Popcorn closed by itself (exit code $($process.ExitCode))" }
Stop-Process -Id $process.Id
Write-Host "Popcorn starts and stays open"
