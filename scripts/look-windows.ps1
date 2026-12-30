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
  $app = Start-Process target/debug/loudpaper.exe "--$window" -PassThru -RedirectStandardError "looks/$window.log" -RedirectStandardOutput "looks/$window.out.log"
  Start-Sleep 12
  Photo $window
  "${window}: " + $(if ($app.HasExited) { "ended by itself, $($app.ExitCode)" } else { "still open" })
  if (-not $app.HasExited) { Stop-Process $app }
  Get-Content "looks/$window.log" -Tail 25
  Start-Sleep 1
}
Remove-Item -Recurse -Force looks/data
exit 0
