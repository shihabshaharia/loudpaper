# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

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
# the English models, fetched as after setup, then the right Ctrl, as someone had it who set up before Ctrl+Win was
# suggested: there's no microphone here, and it should say so
Get-Process loudpaper | Stop-Process
Start-Sleep 2
$data = "$env:LOCALAPPDATA/Loudpaper"
"setup = done`nwrite meeting summaries = no`nhold to talk = fn" | Set-Content "$data/settings.txt"
$began = Get-Date
Start-Process "$home_/loudpaper.exe"
$fetched = $false
foreach ($n in 1..60) {
  Start-Sleep 5
  $size = (Get-ChildItem $data -Recurse -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum
  if ($size -eq $before -and $size -gt 600MB) { $fetched = $true; break }
  $before = $size
}
"models: $([int]($size / 1MB)) MB in $([int]((Get-Date) - $began).TotalSeconds) s, all there: $fetched"
Get-ChildItem $data -Recurse -Directory | ForEach-Object { $_.FullName.Substring($data.Length) }
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class Keys { [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra); }
"@
Start-Sleep 10
[Keys]::keybd_event(0xA3, 0, 1, [UIntPtr]::Zero); Start-Sleep 2
[System.Drawing.Graphics]::FromImage($picture).CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
$picture.Save("$PWD/looks/no-microphone.png")
[Keys]::keybd_event(0xA3, 0, 3, [UIntPtr]::Zero); Start-Sleep 3
"--- its log after that"
Get-Content "$data/Loudpaper.log" -Tail 30
Start-Process "$home_/unins000.exe" "/VERYSILENT", "/SUPPRESSMSGBOXES" -Wait
Start-Sleep 3
"left after uninstalling: $(Test-Path "$home_/loudpaper.exe")"
if ($running -ne 1) { exit 1 }
exit 0
