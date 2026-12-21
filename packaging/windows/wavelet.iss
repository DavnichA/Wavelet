; Inno Setup script for the Wavelet installer.
; Built in CI:  iscc /DAppVersion=0.1.0 packaging\windows\wavelet.iss
#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif

[Setup]
AppId={{6F1D2A44-6B1E-4F0B-9C58-2B7C6A9E7A10}
AppName=Wavelet
AppVersion={#AppVersion}
AppPublisher=DavnichA
DefaultDirName={autopf}\Wavelet
DefaultGroupName=Wavelet
UninstallDisplayIcon={app}\wavelet.exe
SetupIconFile=..\..\assets\icon.ico
OutputDir=..\..\dist
OutputBaseFilename=Wavelet-{#AppVersion}-windows-x64-setup
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
WizardStyle=modern
LicenseFile=..\..\LICENSE

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "ukrainian"; MessagesFile: "compiler:Languages\Ukrainian.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\..\target\release\wavelet.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Registry]
; Make Wavelet appear in Explorer's "Open with" list for audio files (it does not become the default app).
Root: HKA; Subkey: "Software\Classes\Applications\wavelet.exe"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "Wavelet"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\wavelet.exe\shell\open\command"; ValueType: string; ValueData: """{app}\wavelet.exe"" ""%1"""; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\wavelet.exe\SupportedTypes"; ValueType: string; ValueName: ".mp3"; ValueData: ""; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\wavelet.exe\SupportedTypes"; ValueType: string; ValueName: ".flac"; ValueData: ""; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\wavelet.exe\SupportedTypes"; ValueType: string; ValueName: ".ogg"; ValueData: ""; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\wavelet.exe\SupportedTypes"; ValueType: string; ValueName: ".wav"; ValueData: ""; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\wavelet.exe\SupportedTypes"; ValueType: string; ValueName: ".m4a"; ValueData: ""; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\wavelet.exe\SupportedTypes"; ValueType: string; ValueName: ".aac"; ValueData: ""; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\wavelet.exe\SupportedTypes"; ValueType: string; ValueName: ".mp4"; ValueData: ""; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\wavelet.exe\SupportedTypes"; ValueType: string; ValueName: ".m3u"; ValueData: ""; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\wavelet.exe\SupportedTypes"; ValueType: string; ValueName: ".m3u8"; ValueData: ""; Flags: uninsdeletekey

[Icons]
Name: "{group}\Wavelet"; Filename: "{app}\wavelet.exe"
Name: "{autodesktop}\Wavelet"; Filename: "{app}\wavelet.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\wavelet.exe"; Description: "{cm:LaunchProgram,Wavelet}"; Flags: nowait postinstall skipifsilent
