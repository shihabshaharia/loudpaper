# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

# Tries the Store's package on GitHub's Windows: put in, opened, its talk key pressed, and taken off again. It's signed
# for that with a certificate made here, which is gone with the machine; the one for the Store stays unsigned.
#   scripts/store/try.ps1 tests.exe    where tests.exe is the app's own tests, some of which run as the package
param([Parameter(Mandatory)] [string] $Tests)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class Keys { [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra); }
"@
New-Item -ItemType Directory -Force looks | Out-Null
$bad = 0
function Is($what, $good) { "$(if ($good) { 'ok ' } else { 'BAD' }) $what"; if (-not $good) { $script:bad++ } }
function Photo($name) {
  $area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $picture = New-Object System.Drawing.Bitmap $area.Width, $area.Height
  [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
  $picture.Save("$PWD/looks/$name.png")
}
$publisher = ([xml](Get-Content store/files/AppxManifest.xml)).Package.Identity.Publisher
$made = New-SelfSignedCertificate -Type Custom -Subject $publisher -KeyUsage DigitalSignature -CertStoreLocation Cert:\CurrentUser\My `
  -TextExtension @("2.5.29.37={text}1.3.6.1.5.5.7.3.3", "2.5.29.19={text}")
Export-Certificate -Cert $made -FilePath store/try.cer | Out-Null
Import-Certificate -FilePath store/try.cer -CertStoreLocation Cert:\LocalMachine\TrustedPeople | Out-Null
$signed = "$PWD/store/try.msix"
Copy-Item (Get-Item store/Loudpaper-*.msix) $signed
$signtool = (Get-ChildItem "${env:ProgramFiles(x86)}/Windows Kits/10/bin/10.*/x64/signtool.exe")[-1].FullName
& $signtool sign /fd SHA256 /sha1 $made.Thumbprint $signed
New-Item -Force HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock | Out-Null
Set-ItemProperty HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock AllowDevelopmentWithoutDevLicense 1 -Type DWord
Import-Module Appx -UseWindowsPowerShell -WarningAction SilentlyContinue
Add-AppxPackage $signed
$package = Get-AppxPackage ShihabShaharia.Loudpaper
Is "it goes in: $($package.PackageFullName)" ($null -ne $package)
if (-not $package) { exit 1 }
Is "its name is the one the Store gave it" ($package.PackageFamilyName -eq "ShihabShaharia.Loudpaper_yaj6z8evdkznm")
$opens = "shell:AppsFolder\$($package.PackageFamilyName)!Loudpaper"
$data = "$env:LOCALAPPDATA/Packages/$($package.PackageFamilyName)/LocalCache/Local/Loudpaper"

Start-Process explorer.exe $opens
Start-Sleep 14
Photo "store-first"
Start-Process explorer.exe $opens
Start-Sleep 4
Is "one copy runs, opened twice" (@(Get-Process loudpaper -ErrorAction SilentlyContinue).Count -eq 1)
"--- its log"; Get-Content "$data/Loudpaper.log" -Tail 20
Is "what it writes is kept with the package, and goes with it" (Test-Path "$data/Loudpaper.log")

Get-Process loudpaper -ErrorAction SilentlyContinue | Stop-Process; Start-Sleep 2
"setup = done`nwrite meeting summaries = no" | Set-Content "$data/settings.txt"
Start-Process explorer.exe $opens
$fetched = $false
foreach ($n in 1..60) {
  Start-Sleep 5
  $size = (Get-ChildItem $data -Recurse -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum
  # the app says so itself once a model is in and checked: sizes change with each new model
  if (Select-String "$data/Loudpaper.log" -Pattern "^fetch: English ready to use" -Quiet -ErrorAction SilentlyContinue) { $fetched = $true; break }
}
Is "the speech models come: $([int]($size / 1MB)) MB" $fetched
Start-Sleep 10
# no microphone here, which it should say once it hears the key
[Keys]::keybd_event(0xA3, 0, 1, [UIntPtr]::Zero); Start-Sleep 2; Photo "store-talk-key"; [Keys]::keybd_event(0xA3, 0, 3, [UIntPtr]::Zero)
Start-Sleep 3
"--- its log after the talk key"; Get-Content "$data/Loudpaper.log" -Tail 25
Is "it doesn't look for new versions" (-not (Select-String "$data/Loudpaper.log" -Pattern "updates:" -Quiet))
Get-Process loudpaper -ErrorAction SilentlyContinue | Stop-Process; Start-Sleep 2

# the tests that need to be the package: opening at login, and typing into another program
foreach ($test in "store::tests::", "typing_for_real") {
  $out = "$PWD/store/out-$($test -replace '\W').txt"
  $run = "/c `"`"$((Resolve-Path $Tests).Path)`" $test --ignored --test-threads=1 --nocapture > `"$out`" 2>&1`""
  Invoke-CommandInDesktopPackage -PackageFamilyName $package.PackageFamilyName -AppId Loudpaper -Command "$env:SystemRoot\System32\cmd.exe" -Args $run -PreventBreakaway
  foreach ($n in 1..45) { Start-Sleep 2; if (Select-String $out -Pattern "^test result" -Quiet -ErrorAction SilentlyContinue) { break } }
  "--- $test"; Get-Content $out -Tail 40
  Is "$test as the package" (Select-String $out -Pattern "^test result: ok\. [1-9]" -Quiet -ErrorAction SilentlyContinue)
}
Remove-AppxPackage $package.PackageFullName
Start-Sleep 3
Is "nothing is left once it's taken off" (-not (Test-Path $data))
"$bad bad"
exit $bad
