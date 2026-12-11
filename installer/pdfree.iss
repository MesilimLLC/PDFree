#ifndef PackageSource
#define PackageSource "dist\PDFree"
#endif

[Setup]
AppId={{F1E43F6B-E1A1-4E37-A822-3B27F6BA07C3}
AppName=PDFree
AppVersion={#PDFreeVersion}
VersionInfoVersion={#PDFreeNumericVersion}
VersionInfoTextVersion={#PDFreeVersion}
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
; Use installer-owned identities. The portable script owns PDFree.PDF and
; Applications\pdfree.exe; the installer advertises its own ProgID instead.
Root: HKCU; Subkey: "Software\Classes\PDFree.Installed.PDF"; ValueType: string; ValueName: ""; ValueData: "PDF document"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\PDFree.Installed.PDF"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "PDFree"
Root: HKCU; Subkey: "Software\Classes\PDFree.Installed.PDF\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\pdfree.exe"",0"
Root: HKCU; Subkey: "Software\Classes\PDFree.Installed.PDF\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\pdfree.exe"" ""%1"""
Root: HKCU; Subkey: "Software\Classes\.pdf\OpenWithProgids"; ValueType: string; ValueName: "PDFree.Installed.PDF"; ValueData: ""; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\PDFree\InstalledCapabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "PDFree"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\PDFree\InstalledCapabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Open and edit PDF documents with PDFree."
Root: HKCU; Subkey: "Software\PDFree\InstalledCapabilities"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: """{app}\pdfree.exe"",0"
Root: HKCU; Subkey: "Software\PDFree\InstalledCapabilities\FileAssociations"; ValueType: string; ValueName: ".pdf"; ValueData: "PDFree.Installed.PDF"
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "PDFree.Installed"; ValueData: "Software\PDFree\InstalledCapabilities"; Flags: uninsdeletevalue
