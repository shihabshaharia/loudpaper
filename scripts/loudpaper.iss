; SPDX-FileCopyrightText: 2026 Shihab Shaharia
; SPDX-License-Identifier: AGPL-3.0-only

; Makes the Windows installer: iscc /DVersion=0.1.1 scripts\loudpaper.iss, after cargo build --release -p voice-app.
; For the person who runs it only, so Windows asks for no administrator.
[Setup]
AppId={{6E1C6C0B-6B0F-4B52-9E3C-6C1D5F0A7A11}
AppName=Loudpaper
AppVersion={#Version}
AppPublisher=Loudpaper
AppPublisherURL=https://loudpaper.oclasp.com
DefaultDirName={localappdata}\Programs\Loudpaper
PrivilegesRequired=lowest
DisableProgramGroupPage=yes
DisableDirPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19041
SetupIconFile=..\crates\app\icon\Loudpaper.ico
UninstallDisplayIcon={app}\Loudpaper.ico
OutputDir=..\installer
OutputBaseFilename=Loudpaper-{#Version}-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=force

[Files]
Source: "..\target\release\loudpaper.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\crates\app\icon\Loudpaper.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}\licences"; DestName: "Loudpaper.txt"
Source: "..\THIRD_PARTY_NOTICES.md"; DestDir: "{app}\licences"
Source: "..\licenses\*"; DestDir: "{app}\licences"

[Icons]
Name: "{userprograms}\Loudpaper"; Filename: "{app}\loudpaper.exe"; IconFilename: "{app}\Loudpaper.ico"
; how fast this computer reads, shown in Notepad: for test versions
Name: "{userprograms}\Loudpaper speed test"; Filename: "{app}\loudpaper.exe"; Parameters: "--speed-test"; IconFilename: "{app}\Loudpaper.ico"

[Run]
Filename: "{app}\loudpaper.exe"; Description: "Open Loudpaper"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/f /im loudpaper.exe"; Flags: runhidden; RunOnceId: "Close"
Filename: "{sys}\reg.exe"; Parameters: "delete HKCU\Software\Microsoft\Windows\CurrentVersion\Run /v Loudpaper /f"; Flags: runhidden; RunOnceId: "Login"
