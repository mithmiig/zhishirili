; 凡日历 Inno Setup 安装脚本（兼容 Inno Setup 6.5+ / 7）
; 基于知时日历（Mad-hu/zhishi-calendar, MIT）改造
; 由 tools/package.py 调用：
;   ISCC.exe /DAppVersion=1.1.7 /DStageDir=... /DOutDir=... installer\zhishi-calendar.iss

#ifndef AppVersion
  #define AppVersion "1.1.0"
#endif
#ifndef StageDir
  #define StageDir "..\dist\stage\ZhishiCalendar"
#endif
#ifndef OutDir
  #define OutDir "..\dist"
#endif

[Setup]
; AppId 固定不变：后续版本覆盖升级、卸载识别都靠它
AppId={{7E0F4C2A-5D1B-4A6E-9B3C-2F8D1E6A9C4B}
AppName=凡日历
AppVersion={#AppVersion}
AppVerName=凡日历 {#AppVersion}
AppPublisher=mithmiig
AppPublisherURL=https://github.com/mithmiig/zhishirili
AppSupportURL=https://github.com/mithmiig/zhishirili/issues
AppUpdatesURL=https://github.com/mithmiig/zhishirili/releases
VersionInfoVersion={#AppVersion}
VersionInfoProductName=凡日历
VersionInfoProductVersion={#AppVersion}
VersionInfoDescription=凡日历安装程序
VersionInfoCompany=mithmiig
DefaultDirName={autopf}\ZhishiCalendar
DefaultGroupName=凡日历
DisableProgramGroupPage=yes
DisableReadyPage=no
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir={#OutDir}
OutputBaseFilename=ZhishiCalendar-{#AppVersion}-Setup-x64
SetupIconFile=..\zhishi-calendar\assets\icon.ico
UninstallDisplayIcon={app}\zhishi-calendar.exe
UninstallDisplayName=凡日历
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
SetupLogging=yes
CloseApplications=no
RestartApplications=no
LicenseFile=..\LICENSE
AllowNoIcons=yes

[Languages]
Name: "chinese"; MessagesFile: "ChineseSimplified.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#StageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\凡日历"; Filename: "{app}\zhishi-calendar.exe"
Name: "{group}\{cm:UninstallProgram,凡日历}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\凡日历"; Filename: "{app}\zhishi-calendar.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\zhishi-calendar.exe"; Description: "{cm:LaunchProgram,凡日历}"; Flags: nowait postinstall skipifsilent

[Code]
{ 安装/卸载前先让正在运行的凡日历正常退出（恢复任务栏时钟并卸载钩子）。
  1.1.0 起支持 --exit；旧版 1.0.0 不支持时会再等 5 秒后强制结束。 }
procedure StopRunningApp();
var
  I: Integer;
  ResultCode: Integer;
  ExePath: String;
begin
  ExePath := ExpandConstant('{app}\zhishi-calendar.exe');
  if not FileExists(ExePath) then
    Exit;
  Exec(ExePath, '--exit', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  for I := 1 to 20 do
  begin
    if FindWindowByWindowName('凡日历') = 0 then
      Exit;
    Sleep(250);
  end;
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM zhishi-calendar.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Sleep(500);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopRunningApp();
  Result := '';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    StopRunningApp();
end;
