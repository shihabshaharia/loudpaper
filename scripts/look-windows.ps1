# Opens each of Loudpaper's windows on GitHub's Windows and photographs the screen, into looks/. Its settings are its own.
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
New-Item -ItemType Directory -Force looks, looks/data | Out-Null
$env:LOUDPAPER_SETTINGS = "$PWD/looks/data/settings.txt"
$env:LOUDPAPER_MEETINGS = "$PWD/looks/data/Meetings"
$env:LOUDPAPER_NO_SOUND = "1"
function Photo($name) {
  $area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $picture = New-Object System.Drawing.Bitmap $area.Width, $area.Height
  [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
  $picture.Save("$PWD/looks/$name.png")
}
Photo "nothing"
foreach ($window in "set-up", "settings", "meetings") {
  $app = Start-Process target/debug/loudpaper.exe "--$window" -PassThru -NoNewWindow -RedirectStandardError "looks/$window.log" -RedirectStandardOutput "looks/$window.out.log"
  Start-Sleep 12
  Photo $window
  "${window}: " + $(if ($app.HasExited) { "ended by itself, $($app.ExitCode)" } else { "still open" })
  if (-not $app.HasExited) { Stop-Process $app }
  Get-Content "looks/$window.log" -Tail 25
  Start-Sleep 1
}
# the pill over another program, while a recording is dictated
$notes = Start-Process notepad -PassThru
Start-Sleep 4
$app = Start-Process target/debug/loudpaper.exe "--demo", "models/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/test_wavs/0.wav" -PassThru -NoNewWindow -RedirectStandardError looks/demo.log -RedirectStandardOutput looks/demo.out.log
foreach ($n in 1..8) { Start-Sleep 2; Photo "pill-$n" }
if (-not $app.HasExited) { Stop-Process $app }
Get-Content looks/demo.log, looks/demo.out.log -Tail 25
Stop-Process $notes -ErrorAction SilentlyContinue

# the talk key held, with a letter typed after it
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class Keys { [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra); }
"@
"setup = done" | Set-Content looks/data/settings.txt
$app = Start-Process target/debug/loudpaper.exe -PassThru -NoNewWindow -RedirectStandardError looks/key.log -RedirectStandardOutput looks/key.out.log
Start-Sleep 8
[Keys]::keybd_event(0xA3, 0, 1, [UIntPtr]::Zero); Start-Sleep 2; Photo "held"; [Keys]::keybd_event(0xA3, 0, 3, [UIntPtr]::Zero)
Start-Sleep 3
"--- the talk key"
Get-Content looks/key.log -Tail 25
if (-not $app.HasExited) { Stop-Process $app }
Remove-Item -Recurse -Force looks/data
exit 0
