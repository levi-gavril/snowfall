; Snowfall installer (Inno Setup 6). Per-user install: no administrator rights.
; Build:  iscc /DAppVersion=1.0.0 /DArch=x64 packaging\windows\snowfall.iss
#ifndef AppVersion
  #define AppVersion "1.0.0"
#endif
#ifndef Arch
  #define Arch "x64"
#endif

[Setup]
AppId={{8B7D3F2A-6C1E-4D59-9A8B-3E5F1C7D2A90}
AppName=Snowfall
AppVersion={#AppVersion}
AppVerName=Snowfall {#AppVersion}
AppPublisher=Levi Gavril
AppPublisherURL=https://levigav.com
AppSupportURL=https://github.com/levi-gavril/snowfall
AppUpdatesURL=https://github.com/levi-gavril/snowfall
DefaultDirName={localappdata}\Programs\Snowfall
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir=..\..\dist
OutputBaseFilename=Snowfall-Setup-{#Arch}
SetupIconFile=..\..\assets\icon\snowfall.ico
UninstallDisplayIcon={app}\Snowfall.exe
UninstallDisplayName=Snowfall
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no
#if Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked
Name: "startup"; Description: "Start Snowfall when I sign in"; Flags: unchecked

[Files]
Source: "..\..\dist\{#Arch}\Snowfall.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\..\docs\USER_GUIDE.md"; DestDir: "{app}"; DestName: "User Guide.md"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Snowfall"; Filename: "{app}\Snowfall.exe"
Name: "{autoprograms}\Snowfall Settings"; Filename: "{app}\Snowfall.exe"; Parameters: "--settings"
Name: "{autodesktop}\Snowfall"; Filename: "{app}\Snowfall.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Snowfall"; ValueData: """{app}\Snowfall.exe"" --autostart"; Tasks: startup; Flags: uninsdeletevalue
; Always remove a startup entry the app itself may have created.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "Snowfall"; Flags: uninsdeletevalue dontcreatekey

[Run]
Filename: "{app}\Snowfall.exe"; Description: "Start Snowfall now"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/IM Snowfall.exe /F"; Flags: runhidden; RunOnceId: "StopSnowfall"
