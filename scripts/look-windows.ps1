# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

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
[Keys]::keybd_event(0xA2, 0, 0, [UIntPtr]::Zero); [Keys]::keybd_event(0x5B, 0, 1, [UIntPtr]::Zero); Start-Sleep 2; Photo "held"
[Keys]::keybd_event(0x5B, 0, 3, [UIntPtr]::Zero); [Keys]::keybd_event(0xA2, 0, 2, [UIntPtr]::Zero)
Start-Sleep 3
"--- the talk key"
Get-Content looks/key.log -Tail 25
if (-not $app.HasExited) { Stop-Process $app }

# setup's step for the talk key: waiting, offering a way on once nothing was heard, and the key heard
"" | Set-Content looks/data/settings.txt
$app = Start-Process target/debug/loudpaper.exe "--set-up" -PassThru -NoNewWindow -RedirectStandardError looks/talk-key.log -RedirectStandardOutput looks/talk-key.out.log
Start-Sleep 8
foreach ($n in 1..3) { [Keys]::keybd_event(0x0D, 0, 0, [UIntPtr]::Zero); [Keys]::keybd_event(0x0D, 0, 2, [UIntPtr]::Zero); Start-Sleep 2; Photo "talk-key-$n" }
Start-Sleep 7; Photo "talk-key-unheard"
[Keys]::keybd_event(0xA2, 0, 0, [UIntPtr]::Zero); [Keys]::keybd_event(0x5B, 0, 1, [UIntPtr]::Zero); Start-Sleep 1
[Keys]::keybd_event(0x5B, 0, 3, [UIntPtr]::Zero); [Keys]::keybd_event(0xA2, 0, 2, [UIntPtr]::Zero); Start-Sleep 1; Photo "talk-key-heard"
"--- setup's talk key"
Get-Content looks/talk-key.log -Tail 25
if (-not $app.HasExited) { Stop-Process $app }

# the window as Windows has windows: a right click's own menu and what it does, dark, and back where it was left
Add-Type @"
using System; using System.Runtime.InteropServices;
public struct Rect { public int Left, Top, Right, Bottom; }
public static class Screen2 {
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr window, int x, int y, int wide, int high, bool draw);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, int x, int y, uint data, UIntPtr extra);
}
"@
$said = "$env:LOCALAPPDATA/Loudpaper/Dictations.txt"
New-Item -ItemType Directory -Force (Split-Path $said) | Out-Null
"`tNotepad`tSee you on Tuesday`n`tWord`tThe second draft is ready`n" | Set-Content -NoNewline -Encoding utf8NoBOM $said
function Place($app) { $app.Refresh(); $r = New-Object Rect; [Screen2]::GetWindowRect($app.MainWindowHandle, [ref]$r) | Out-Null; $r }
function Press([byte]$key) { [Keys]::keybd_event($key, 0, 0, [UIntPtr]::Zero); [Keys]::keybd_event($key, 0, 2, [UIntPtr]::Zero); Start-Sleep -Milliseconds 400 }
foreach ($look in "light", "dark") {
  "setup = done`nlook = $look" | Set-Content looks/data/settings.txt
  $app = Start-Process target/debug/loudpaper.exe "--meetings" -PassThru -NoNewWindow -RedirectStandardError "looks/native-$look.log" -RedirectStandardOutput looks/native.out.log
  Start-Sleep 8
  $r = Place $app
  "opened at $($r.Left) $($r.Top) $($r.Right) $($r.Bottom)"
  if ($look -eq "light") { [Screen2]::MoveWindow($app.MainWindowHandle, 40, 30, 900, 600, $true) | Out-Null; Start-Sleep 2; $r = Place $app; "moved to $($r.Left) $($r.Top) $($r.Right) $($r.Bottom)" }
  Photo "native-$look"
  Set-Clipboard "nothing"
  [Screen2]::SetCursorPos($r.Left + 480, $r.Top + 210) | Out-Null
  Start-Sleep 1
  [Screen2]::mouse_event(8, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [Screen2]::mouse_event(16, 0, 0, 0, [UIntPtr]::Zero)
  Start-Sleep 2
  Photo "right-click-$look"
  Press 0x28; Press 0x0D
  Start-Sleep 1
  "$look, copied from the menu: $(Get-Clipboard)"
  Photo "after-$look"
  Get-Content looks/data/window.txt
  Get-Content "looks/native-$look.log" -Tail 12
  if (-not $app.HasExited) { Stop-Process $app } else { "it ended by itself, $($app.ExitCode)" }
  Start-Sleep 1
}
Remove-Item -Recurse -Force looks/data
exit 0
