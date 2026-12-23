# What test-playback.mjs needs from Windows itself: real key presses, the state
# of the app's window, and pictures of the screen. Loaded, not run.
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Popcorn -Name Win -MemberDefinition @"
[DllImport("user32")] public static extern bool SetForegroundWindow(System.IntPtr h);
[DllImport("user32")] public static extern System.IntPtr GetForegroundWindow();
[DllImport("user32")] public static extern bool ShowWindow(System.IntPtr h, int how);
[DllImport("user32")] public static extern bool IsZoomed(System.IntPtr h);
"@

function AppWindow {
  $app = Get-Process popcorn -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
  if (-not $app) { throw "Popcorn has no window" }
  $app.MainWindowHandle
}
# Goes to whatever has the keyboard, as a real key press does.
function Press([string]$keys) {
  $window = AppWindow
  if ([Popcorn.Win]::GetForegroundWindow() -ne $window) {
    [void][Popcorn.Win]::SetForegroundWindow($window)
    Start-Sleep -Milliseconds 200
  }
  [System.Windows.Forms.SendKeys]::SendWait($keys)
}
function Maximize { [void][Popcorn.Win]::ShowWindow((AppWindow), 3) }
function IsMaximized { [Popcorn.Win]::IsZoomed((AppWindow)) }
function Normal { [void][Popcorn.Win]::ShowWindow((AppWindow), 9) }
function CloseApp { [void](Get-Process popcorn).CloseMainWindow() }
function AppRuns { [bool](Get-Process popcorn -ErrorAction SilentlyContinue) }

# Saves a picture of the screen. Prints how much of the middle is lit (percent)
# and a checksum of it, which changes when the picture moves.
function Picture([string]$file) {
  $screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $image = New-Object System.Drawing.Bitmap $screen.Width, $screen.Height
  $canvas = [System.Drawing.Graphics]::FromImage($image)
  $canvas.CopyFromScreen(0, 0, 0, 0, $image.Size)
  $image.Save($file, [System.Drawing.Imaging.ImageFormat]::Png)
  $lit = 0; $sum = 0L
  for ($x = 0; $x -lt 30; $x++) {
    for ($y = 0; $y -lt 30; $y++) {
      $p = $image.GetPixel([int]($screen.Width * (0.3 + $x / 75)), [int]($screen.Height * (0.3 + $y / 75)))
      if ([Math]::Max($p.R, [Math]::Max($p.G, $p.B)) -gt 60) { $lit++ }
      $sum = ($sum * 31 + $p.ToArgb()) % 1000000007
    }
  }
  $canvas.Dispose(); $image.Dispose()
  "$([int]($lit / 9)) $sum"
}
# Whether the test pattern reaches both sides of the screen: it is red at the
# left edge and cyan at the right one.
function VideoFillsScreen {
  $screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $image = New-Object System.Drawing.Bitmap $screen.Width, $screen.Height
  $canvas = [System.Drawing.Graphics]::FromImage($image)
  $canvas.CopyFromScreen(0, 0, 0, 0, $image.Size)
  $good = 0
  for ($i = 0; $i -lt 20; $i++) {
    $y = [int]($screen.Height * (0.25 + $i / 40))
    $left = $image.GetPixel(8, $y)
    $right = $image.GetPixel($screen.Width - 9, $y)
    if ($left.R -gt 180 -and $left.G -lt 110 -and $left.B -lt 110) { $good++ }
    if ($right.R -lt 110 -and $right.G -gt 180 -and $right.B -gt 180) { $good++ }
  }
  $canvas.Dispose(); $image.Dispose()
  $good -ge 30
}

# The file that an open Explorer window points at.
function MarkedFile {
  foreach ($window in @((New-Object -ComObject Shell.Application).Windows())) {
    if ($window.Document.FocusedItem) { $window.Document.FocusedItem.Path }
  }
}
function CloseExplorer {
  foreach ($window in @((New-Object -ComObject Shell.Application).Windows())) { $window.Quit() }
}

# WebView2 may ignore the environment variable in a program that runs as an
# administrator, as everything does in CI. The policy works there too. Web
# views left over from an earlier start would keep their old arguments.
function AllowDebugging([int]$port) {
  Get-Process msedgewebview2 -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
  foreach ($root in "HKLM:", "HKCU:") {
    $key = "$root\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments"
    [void](New-Item $key -Force)
    [void](New-ItemProperty $key -Name "popcorn.exe" -Value "--remote-debugging-port=$port" -Force)
  }
}
function WebViewState {
  Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe' OR Name='popcorn.exe'" |
    ForEach-Object { "$($_.ProcessId) $($_.CommandLine)" }
  Get-NetTCPConnection -State Listen | Where-Object { $_.LocalPort -ge 9000 -and $_.LocalPort -lt 10000 } |
    ForEach-Object { "listening: $($_.LocalAddress):$($_.LocalPort)" }
}
