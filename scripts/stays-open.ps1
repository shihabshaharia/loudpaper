# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

# On GitHub's Windows: closes each of Loudpaper's windows and sees that it goes on, then dictates a recording with no
# window open. Before, the last window closed ended the app. Its settings are its own. Takes the program to try.
param([string]$Program = "target/release/loudpaper.exe")
New-Item -ItemType Directory -Force stays | Out-Null
$env:LOUDPAPER_SETTINGS = "$PWD/stays/settings.txt"
$env:LOUDPAPER_MEETINGS = "$PWD/stays/Meetings"
$env:LOUDPAPER_NO_SOUND = "1"
$env:LOUDPAPER_MODELS = "$PWD/models"
$wrong = 0
function Say($what, $right) { "$(if ($right) { 'ok   ' } else { 'WRONG' }) $what"; if (-not $right) { $script:wrong++ } }
Add-Type @"
using System; using System.Runtime.InteropServices; using System.Text;
public static class Win {
  delegate bool Each(IntPtr window, IntPtr extra);
  [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr extra);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int most);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder text, int most);
  public static string Seen = "";
  [DllImport("user32.dll")] static extern IntPtr SendMessageTimeout(IntPtr window, uint message, IntPtr a, IntPtr b, uint flags, uint most, out IntPtr result);
  // how long a process's windows take to answer, in ms: how busy its main thread is
  public static long Answers(uint wanted) {
    var clock = System.Diagnostics.Stopwatch.StartNew();
    EnumWindows((window, _) => {
      uint process; GetWindowThreadProcessId(window, out process);
      IntPtr result; if (process == wanted && IsWindowVisible(window)) SendMessageTimeout(window, 0, IntPtr.Zero, IntPtr.Zero, 0, 10000, out result);
      return true;
    }, IntPtr.Zero);
    return clock.ElapsedMilliseconds;
  }
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window, uint message, IntPtr a, IntPtr b);
  [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
  // how many windows of a process can be seen; each asked to close, as its X does, if `close`
  public static int Windows(uint wanted, bool close) {
    int n = 0; Seen = "";
    EnumWindows((window, _) => {
      uint process; GetWindowThreadProcessId(window, out process);
      if (process == wanted && IsWindowVisible(window)) {
        var title = new StringBuilder(200); var kind = new StringBuilder(200);
        GetWindowText(window, title, 200); GetClassName(window, kind, 200);
        Seen += "  window: " + title + " (" + kind + ")\n";
        n++; if (close) PostMessage(window, 0x10, IntPtr.Zero, IntPtr.Zero);
      }
      return true;
    }, IntPtr.Zero);
    return n;
  }
}
"@
# the first time PowerShell runs this it gets ready: not the app's doing
"with no app there: $([Win]::Answers(0)) and $([Win]::Answers(0)) ms"
foreach ($window in "set-up", "meetings", "settings") {
  "$(if ($window -eq 'set-up') { '' } else { 'setup = done' })" | Set-Content stays/settings.txt
  $app = Start-Process $Program "--$window" -PassThru -NoNewWindow -RedirectStandardError "stays/$window.log" -RedirectStandardOutput stays/out.log
  # asked as it opens, twice a second: when it doesn't answer, and for how long
  $opening = [Diagnostics.Stopwatch]::StartNew()
  $worst = 0
  while ($opening.Elapsed.TotalSeconds -lt 12) {
    $at = $opening.Elapsed.TotalSeconds; $ms = [Win]::Answers($app.Id)
    if ($at -gt 3 -and $ms -gt $worst) { $worst = $ms }
    if ($ms -gt 200) { "  $([math]::Round($at, 1)) s after it was opened it took $ms ms to answer" }
    Start-Sleep -Milliseconds 500
  }
  Say "$window answers at once: $worst ms at worst" ($worst -lt 1000)
  Say "$window is open" ([Win]::Windows($app.Id, $false) -gt 0)
  [Win]::Seen
  "it answers in $([Win]::Answers($app.Id)), $([Win]::Answers($app.Id)) and $([Win]::Answers($app.Id)) ms"
  [Win]::Windows($app.Id, $true) | Out-Null
  "and while closing in $([Win]::Answers($app.Id)) ms"
  # how long it takes: this machine draws without a graphics chip
  $clock = [Diagnostics.Stopwatch]::StartNew()
  while ([Win]::Windows($app.Id, $false) -gt 0 -and $clock.Elapsed.TotalSeconds -lt 20) { Start-Sleep -Milliseconds 100 }
  Say "$window closed: no window left, after $([math]::Round($clock.Elapsed.TotalSeconds, 1)) s" ([Win]::Windows($app.Id, $false) -eq 0)
  [Win]::Seen
  Say "$window closed: still running" (-not $app.HasExited)
  if ($window -eq "meetings" -and -not $app.HasExited) {
    # the talk key with every window closed: heard, and the pill that says there's no microphone here comes and goes
    [Win]::keybd_event(0xA2, 0, 0, [UIntPtr]::Zero); [Win]::keybd_event(0x5B, 0, 1, [UIntPtr]::Zero); Start-Sleep 2
    [Win]::keybd_event(0x5B, 0, 3, [UIntPtr]::Zero); [Win]::keybd_event(0xA2, 0, 2, [UIntPtr]::Zero)
    Start-Sleep 12
    Say "the talk key was heard" ([bool](Select-String -Path "stays/$window.log" -Pattern "Start" -Quiet))
    Say "the pill came and went: still running" (-not $app.HasExited)
  }
  Get-Content "stays/$window.log" -Tail 15
  if (-not $app.HasExited) { Stop-Process $app }
  Start-Sleep 2
}
# a recording dictated with no window open; it ends by itself 15 s after the words are in, so well before that it must
# still be there, its pill gone
"setup = done" | Set-Content stays/settings.txt
$clip = (Get-ChildItem models/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/test_wavs/*.wav)[0].FullName
$began = Get-Date
$app = Start-Process $Program "--demo", "`"$clip`"" -PassThru -NoNewWindow -RedirectStandardError stays/demo.log -RedirectStandardOutput stays/demo.out.log
$app.WaitForExit(90000) | Out-Null
Get-Content stays/demo.log -Tail 25
Say "dictated with no window open" ([bool](Select-String -Path stays/demo.log -Pattern "ready .* s after it was asked for" -Quiet))
Say "Quit ends it" ($app.HasExited)
"it ran for $([int]((Get-Date) - $began).TotalSeconds) s"
# four minutes without a stop, as hands-free: a long one once ended the app on the Mac. With all three languages, each
# model is loaded and has its say about which was spoken.
"setup = done`nlanguages = English, Bangla, Hindi" | Set-Content stays/settings.txt
$long = "$PWD/stays/long.wav"
python -c "import sys, wave; r = wave.open(sys.argv[1]); w = wave.open(sys.argv[2], 'wb'); w.setparams(r.getparams()); d = r.readframes(r.getnframes()); [w.writeframes(d) for _ in range(32)]; w.close()" $clip $long
$app = Start-Process $Program "--demo", "`"$long`"" -PassThru -NoNewWindow -RedirectStandardError stays/long.log -RedirectStandardOutput stays/long.out.log
$app.WaitForExit(480000) | Out-Null
Get-Content stays/long.log -Tail 25
Say "four minutes were read" ([bool](Select-String -Path stays/long.log -Pattern "ready .* s after it was asked for" -Quiet))
Say "and it went on until it was done" ($app.HasExited -and $app.ExitCode -eq 0)
Say "nothing in the log says it broke" (-not (Select-String -Path stays/long.log -Pattern "panicked" -Quiet))
if (-not $app.HasExited) { Stop-Process $app }
exit $wrong
