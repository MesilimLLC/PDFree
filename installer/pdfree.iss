#ifndef PackageSource
#define PackageSource "dist\PDFree"
#endif
#define PDFreeVersion "0.1.0"

[Setup]
AppId={{F1E43F6B-E1A1-4E37-A822-3B27F6BA07C3}
AppName=PDFree
AppVersion={#PDFreeVersion}
AppPublisher=Mesalim LLC
AppPublisherURL=https://github.com/MesilimLLC/PDFree
DefaultDirName={autopf}\PDFree
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
ChangesAssociations=yes
OutputDir=dist
OutputBaseFilename=PDFree-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\pdfree.exe
LicenseFile={#PackageSource}\LICENSE

[Files]
Source: "{#PackageSource}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autodesktop}\PDFree"; Filename: "{app}\pdfree.exe"; Tasks: desktopicon
Name: "{autoprograms}\PDFree"; Filename: "{app}\pdfree.exe"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Registry]
Root: HKCU; Subkey: "Software\Classes\PDFree.PDF"; ValueType: string; ValueName: ""; ValueData: "PDF document"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\PDFree.PDF"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "PDFree"; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\Classes\PDFree.PDF\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\pdfree.exe"",0"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\PDFree.PDF\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\pdfree.exe"" ""%1"""; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\pdfree.exe"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "PDFree"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\pdfree.exe\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\pdfree.exe"" ""%1"""; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\pdfree.exe\SupportedTypes"; ValueType: string; ValueName: ".pdf"; ValueData: ""; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\.pdf\OpenWithProgids"; ValueType: string; ValueName: "PDFree.PDF"; ValueData: ""; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\PDFree\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "PDFree"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\PDFree\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Open and edit PDF documents with PDFree."; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\PDFree\Capabilities"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: """{app}\pdfree.exe"",0"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\PDFree\Capabilities\FileAssociations"; ValueType: string; ValueName: ".pdf"; ValueData: "PDFree.PDF"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "PDFree"; ValueData: "Software\PDFree\Capabilities"; Flags: uninsdeletevalue
