# Installs the .exe or .msi silently, checks that libmpv loads and that the app stays
# open. Meant for CI: it replaces an installed Popcorn and leaves it installed.
#
# Usage: packaging\windows\test-install.ps1 -Installer <path to the .exe or .msi>
param([Parameter(Mandatory = $true)][string]$Installer)
$ErrorActionPreference = "Stop"

if ($Installer.EndsWith(".msi")) {
  $setup = Start-Process msiexec -ArgumentList "/i", "`"$Installer`"", "/qn", "/norestart" -Wait -PassThru
  $folder = Join-Path $env:ProgramFiles "Popcorn"
} else {
  $setup = Start-Process -FilePath $Installer -ArgumentList "/S" -Wait -PassThru
  $folder = Join-Path $env:LOCALAPPDATA "Popcorn"
}
if ($setup.ExitCode -ne 0) { throw "The installer failed (exit code $($setup.ExitCode))" }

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

# The first start prepares WebView2, which can take long on a busy machine. The
# app has really started once its library exists.
$library = Join-Path $env:APPDATA "Popcorn\popcorn.db"
$clock = [Diagnostics.Stopwatch]::StartNew()
$process = Start-Process -FilePath $app -PassThru
while (-not (Test-Path $library) -and -not $process.HasExited -and $clock.Elapsed.TotalSeconds -lt 90) {
  Start-Sleep -Milliseconds 200
}
if (-not $process.HasExited -and -not (Test-Path $library)) {
  Stop-Process -Id $process.Id
  throw "Popcorn made no library in 90 seconds"
}
Write-Host ("The library is there after {0:n1} s" -f $clock.Elapsed.TotalSeconds)
Start-Sleep -Seconds 10
if ($process.HasExited) { throw "Popcorn closed by itself (exit code $($process.ExitCode))" }
Stop-Process -Id $process.Id
Write-Host "Popcorn starts and stays open"
