# Installs Loudpaper on GitHub's Windows as a person would, opens it, photographs it, and takes it off again.
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
New-Item -ItemType Directory -Force looks | Out-Null
Start-Process (Get-Item installer/*-setup.exe) "/VERYSILENT", "/SUPPRESSMSGBOXES" -Wait
$home_ = "$env:LOCALAPPDATA/Programs/Loudpaper"
if (-not (Test-Path "$home_/loudpaper.exe")) { "not installed"; exit 1 }
Start-Process "$home_/loudpaper.exe"
Start-Sleep 12
Start-Process "$home_/loudpaper.exe"
Start-Sleep 3
$running = @(Get-Process loudpaper -ErrorAction SilentlyContinue).Count
"copies running: $running"
$area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$picture = New-Object System.Drawing.Bitmap $area.Width, $area.Height
[System.Drawing.Graphics]::FromImage($picture).CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
$picture.Save("$PWD/looks/installed.png")
$info = (Get-Item "$home_/loudpaper.exe").VersionInfo
"what Windows says of it: $($info.FileDescription) $($info.FileVersion)"
"sharp on every screen: $([bool](Select-String -Path "$home_/loudpaper.exe" -Pattern 'PerMonitorV2' -Quiet))"
"--- its log"
Get-Content "$env:LOCALAPPDATA/Loudpaper/Loudpaper.log" -Tail 20
Start-Process "$home_/unins000.exe" "/VERYSILENT", "/SUPPRESSMSGBOXES" -Wait
Start-Sleep 3
"left after uninstalling: $(Test-Path "$home_/loudpaper.exe")"
if ($running -ne 1) { exit 1 }
exit 0
