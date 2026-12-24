# Installs the app, opens it, searches, and opens the first match. Leaves pictures in smoke\.
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
function Picture($name) {
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $p = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  [System.Drawing.Graphics]::FromImage($p).CopyFromScreen(0, 0, 0, 0, $p.Size)
  $p.Save("$PWD\smoke\$name.png")
}
$server = Start-Process python -ArgumentList "-m http.server 8123 -d dist" -PassThru
Start-Sleep 3
$env:THATCLIP_RELEASE = "http://127.0.0.1:8123"
$env:THATCLIP_NO_OPEN = "1"
.\install.ps1
Stop-Process -Id $server.Id
$exe = Get-Item "$env:LOCALAPPDATA\ThatClip\thatclip.exe"
$env:THATCLIP_DATA = "$PWD\smoke\data"
$app = Start-Process $exe.FullName -PassThru
Start-Sleep 15
Picture "1-library"
[void](New-Object -ComObject WScript.Shell).AppActivate($app.Id)
[System.Windows.Forms.SendKeys]::SendWait("a colourful fractal")
Start-Sleep 8
Picture "2-search"
[System.Windows.Forms.SendKeys]::SendWait("{ENTER}"); Start-Sleep 1
[System.Windows.Forms.SendKeys]::SendWait("{ENTER}"); Start-Sleep 6
Picture "3-video"
if ($app.HasExited) { throw "ThatClip closed with code $($app.ExitCode)" }
Stop-Process -Id $app.Id
