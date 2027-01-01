; The setup. It only asks what is wanted: the program itself knows how to install and remove itself, so there is one way to do it.
; ISCC setup\edgewise.iss /DVersion=0.10.0 /DSource=..\target\release\edgewise.exe /DName=edgewise-setup
#define Arch Pos("arm64", Name) ? "arm64" : "x64compatible"
[Setup]
AppId=Edgewise
AppName=Edgewise
AppVersion={#Version}
AppVerName=Edgewise {#Version}
AppPublisher=0x10e
AppPublisherURL=https://github.com/0x10e/edgewise
VersionInfoVersion={#Version}
ArchitecturesAllowed={#Arch}
MinVersion=10.0.22000
PrivilegesRequired=lowest
CreateAppDir=no
Uninstallable=no
DisableWelcomePage=no
DisableReadyPage=yes
DisableProgramGroupPage=yes
WizardStyle=modern dynamic
SetupIconFile=..\crates\shell\res\edgewise.ico
LicenseFile=..\LICENSE
Compression=lzma2/max
SolidCompression=yes
OutputDir=..\target\setup
OutputBaseFilename={#Name}

[Languages]
Name: en; MessagesFile: compiler:Default.isl
Name: tr; MessagesFile: compiler:Languages\Turkish.isl
Name: de; MessagesFile: compiler:Languages\German.isl
Name: fr; MessagesFile: compiler:Languages\French.isl
Name: es; MessagesFile: compiler:Languages\Spanish.isl

[CustomMessages]
Files=Replace File Explorer: folders and Win+E open in Edgewise, with the sizes of folders
Auto=Start with Windows
Old=Remove the earlier version (Smooth) and keep its settings
Group=What should Edgewise do?
tr.Files=Dosya Gezgini yerine geç: klasörler ve Win+E Edgewise'da açılır, klasör boyutlarıyla birlikte
tr.Auto=Windows ile başlat
tr.Old=Eski sürümü (Smooth) kaldır, ayarlarını koru
tr.Group=Edgewise ne yapsın?
de.Files=Explorer ersetzen: Ordner und Win+E öffnen sich in Edgewise, mit der Größe der Ordner
de.Auto=Mit Windows starten
de.Old=Die frühere Version (Smooth) entfernen und ihre Einstellungen behalten
de.Group=Was soll Edgewise tun?
fr.Files=Remplacer l'Explorateur de fichiers : les dossiers et Win+E s'ouvrent dans Edgewise, avec la taille des dossiers
fr.Auto=Démarrer avec Windows
fr.Old=Supprimer la version précédente (Smooth) et garder ses réglages
fr.Group=Que doit faire Edgewise ?
es.Files=Sustituir el Explorador de archivos: las carpetas y Win+E se abren en Edgewise, con el tamaño de las carpetas
es.Auto=Iniciar con Windows
es.Old=Quitar la versión anterior (Smooth) y conservar sus ajustes
es.Group=¿Qué debe hacer Edgewise?

[Tasks]
Name: explorer; Description: {cm:Files}; GroupDescription: {cm:Group}
Name: autostart; Description: {cm:Auto}; GroupDescription: {cm:Group}
Name: replace; Description: {cm:Old}; GroupDescription: {cm:Group}; Check: Earlier

[Files]
Source: {#Source}; DestDir: {tmp}; DestName: edgewise.exe; Flags: ignoreversion deleteafterinstall

[Run]
Filename: {tmp}\edgewise.exe; Parameters: --install{code:Wanted}; Flags: runasoriginaluser

[Code]
function Left(Name, File: String): Boolean;
begin
  Result := FileExists(ExpandConstant('{localappdata}\Programs\') + Name + '\' + File)
    or RegValueExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', Name);
end;
function Earlier: Boolean;
begin
  Result := Left('Smooth', 'smooth.exe') or DirExists(ExpandConstant('{localappdata}\Smooth Desktop'));
end;
function Wanted(Unused: String): String;
begin
  Result := '';
  if WizardIsTaskSelected('explorer') then Result := Result + ' explorer';
  if WizardIsTaskSelected('autostart') then Result := Result + ' autostart';
  if WizardIsTaskSelected('replace') then Result := Result + ' replace';
end;
