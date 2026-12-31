# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

# Makes the package for the Microsoft Store out of loudpaper.exe. It isn't signed: the Store does that.
#   scripts/store/pack.ps1 target/release/loudpaper.exe
param([Parameter(Mandatory)] [string] $Program)
$ErrorActionPreference = "Stop"
$kit = (Get-ChildItem "${env:ProgramFiles(x86)}/Windows Kits/10/bin/10.*/x64/makeappx.exe" | Sort-Object { [version]$_.Directory.Parent.Name })[-1].DirectoryName
$version = (Select-String -Path Cargo.toml -Pattern '^version = "(\d+)\.(\d+)\.(\d+)').Matches[0].Groups
# the Store takes no version that begins with 0, and keeps the last number for itself: 0.1.1 is 1.1.1.0 there
$version = "$([int]$version[1].Value + 1).$($version[2].Value).$($version[3].Value).0"
$folder = "store/files"
Remove-Item -Recurse -Force store -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$folder/licences" | Out-Null
Copy-Item $Program "$folder/loudpaper.exe"
Copy-Item -Recurse scripts/store/pictures $folder
Copy-Item LICENSE "$folder/licences/Loudpaper.txt"
Copy-Item NOTICE, THIRD_PARTY_NOTICES.md, licenses/* "$folder/licences" -ErrorAction SilentlyContinue
(Get-Content -Raw scripts/store/AppxManifest.xml).Replace('Version="VERSION"', "Version=`"$version`"") | Set-Content "$folder/AppxManifest.xml"
# which picture is for which size
& "$kit/makepri.exe" createconfig /cf store/pri.xml /dq en-US /o | Out-Null
& "$kit/makepri.exe" new /pr $folder /cf store/pri.xml /of "$folder/resources.pri" /mn "$folder/AppxManifest.xml" /o
if ($LASTEXITCODE) { exit $LASTEXITCODE }
& "$kit/makeappx.exe" pack /d $folder /p "store/Loudpaper-$version.msix" /o
if ($LASTEXITCODE) { exit $LASTEXITCODE }
Get-Item store/*.msix | Select-Object Name, Length
