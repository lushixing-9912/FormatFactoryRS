; 格式工厂 · Rust 版 —— Inno Setup 6 安装脚本
; 构建：ISCC.exe installer.iss（需要同目录 assets/ 与 ..\dist\win\ 下的 Windows 产物）

#define MyAppName "格式工厂 · Rust 版"
#define MyAppShortName "格式工厂"
#define MyAppVersion "1.1.0"
#define MyAppPublisher "FormatFactory Rust"
#define MyAppExeName "FormatFactory.exe"
#define MyAppId "{{7E2C1B7A-4F4D-4D1C-9A0B-6C2F5A8E3D11}"
#define InstallMarker ".ff_install_marker"

[Setup]
AppId={#MyAppId}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppCopyright=Copyright (C) 2026 FormatFactory Rust Project
VersionInfoVersion=1.1.0.0
VersionInfoCompany={#MyAppPublisher}
VersionInfoDescription={#MyAppName} 安装程序
VersionInfoProductName={#MyAppName}
VersionInfoProductVersion={#MyAppVersion}

DefaultDirName={autopf}\FormatFactory
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
DisableWelcomePage=no
AllowNoIcons=yes
PrivilegesRequired=admin
PrivilegesRequiredOverridesAllowed=commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0

OutputDir=..\dist\installer
OutputBaseFilename=FormatFactory-Setup-{#MyAppVersion}
SetupIconFile=..\assets\app.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName}

WizardStyle=modern polar hidebevels
WizardSizePercent=120
WizardBackImageFile=assets\wizard_back_596x432.png,assets\wizard_back_796x576.png,assets\wizard_back_994x720.png
WizardImageFile=assets\wizard_hero_336x643.png
WizardSmallImageFile=assets\wizard_small_147.png
WizardImageStretch=yes
WizardBackColor=#f4f3ef
WizardImageBackColor=none
WizardSmallImageBackColor=none

LicenseFile=LICENSE.txt

Compression=lzma2/max
SolidCompression=yes
LZMANumBlockThreads=2
SetupLogging=yes
CloseApplications=no
RestartIfNeededByRun=no
ShowLanguageDialog=no
EnableDirDoesntExistWarning=yes

[Languages]
Name: "chinesesimplified"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式(&D)"; GroupDescription: "附加任务："; Flags: checkedonce

[Files]
Source: "..\dist\win\FormatFactory.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\win\程序\引擎\ffmpeg.exe"; DestDir: "{app}\程序\引擎"; Flags: ignoreversion
Source: "..\dist\win\程序\引擎\ffprobe.exe"; DestDir: "{app}\程序\引擎"; Flags: ignoreversion
Source: "LICENSE.txt"; DestDir: "{app}"; DestName: "许可协议.txt"; Flags: ignoreversion
Source: "THIRD-PARTY.txt"; DestDir: "{app}"; DestName: "第三方组件许可.txt"; Flags: ignoreversion
Source: "使用说明.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "marker.txt"; DestDir: "{app}"; DestName: "{#InstallMarker}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"
Name: "{group}\使用说明"; Filename: "{app}\使用说明.txt"
Name: "{group}\卸载 {#MyAppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppShortName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "立即启动 {#MyAppName}"; Flags: nowait postinstall skipifsilent

[Code]
function GetFileAttributesW(FileName: String): DWORD; external 'GetFileAttributesW@kernel32.dll stdcall';

function IsSameOrUnder(const Path, Dir: String): Boolean;
var
  P, D: String;
begin
  P := LowerCase(RemoveBackslashUnlessRoot(Path));
  D := LowerCase(RemoveBackslashUnlessRoot(Dir));
  Result := (P = D) or ((Length(P) > Length(D)) and (Copy(P, 1, Length(D) + 1) = D + '\'));
end;

function SafeBaseDir(const Base: String): Boolean;
var
  B, Drive, P: String;
  Attr: DWORD;
begin
  Result := False;
  B := RemoveBackslashUnlessRoot(Base);
  // 拒绝盘符根、空路径与过短路径（例如 C:\ 只有 3 个字符）
  if Length(B) < 4 then Exit;
  if Copy(B, 2, 2) <> ':\' then Exit;
  if Pos('..', B) > 0 then Exit;
  // 拒绝盘符后出现额外冒号、通配符或引号，避免异常路径被写入/清理
  if Pos(':', Copy(B, 3, Length(B))) > 0 then Exit;
  if (Pos('*', B) > 0) or (Pos('?', B) > 0) or (Pos('"', B) > 0) or (Pos('|', B) > 0) then Exit;
  Drive := ExtractFileDrive(B);
  // 拒绝系统关键根目录（正常安装目录应为其子目录）
  if CompareText(B, Drive) = 0 then Exit;
  if IsSameOrUnder(B, Drive + '\Windows') then Exit;
  if CompareText(B, Drive + '\Program Files') = 0 then Exit;
  if CompareText(B, Drive + '\Program Files (x86)') = 0 then Exit;
  if CompareText(B, Drive + '\Users') = 0 then Exit;
  if CompareText(B, Drive + '\ProgramData') = 0 then Exit;
  // 安装目录及其每一级已有父目录都不能是链接 / 挂载点
  P := B;
  while Length(P) > 3 do
  begin
    Attr := GetFileAttributesW(P);
    if (Attr <> $FFFFFFFF) and ((Attr and FILE_ATTRIBUTE_REPARSE_POINT) <> 0) then Exit;
    P := RemoveBackslashUnlessRoot(ExtractFilePath(P));
  end;
  Result := True;
end;

procedure InitializeWizard();
begin
  WizardForm.Caption := '{#MyAppName} 安装向导';
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if CurPageID = wpSelectDir then
  begin
    if not SafeBaseDir(WizardDirValue) then
    begin
      MsgBox('为了安全，不能安装到盘符根目录、Windows 系统目录、包含 .. 或链接/挂载点的路径。' + #13#10 +
        '请选择程序专用文件夹，例如 C:\Program Files\FormatFactory。', mbError, MB_OK);
      Result := False;
    end;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  // 静默安装、命令行 /DIR= 或升级跳过目录页时也必须经过同一套安全校验
  if not SafeBaseDir(WizardDirValue) then
  begin
    Result := '为了安全，安装目录不能是盘符根目录、Windows 系统目录、包含 .. 通配符或链接/挂载点的路径。' + #13#10 +
      '请改用程序专用文件夹，例如 C:\Program Files\FormatFactory。';
  end;
end;

procedure RemoveOwnedSubdir(const SubName: String);
var
  Base, Target, Parent: String;
  Attr: DWORD;
begin
  Base := RemoveBackslashUnlessRoot(ExpandConstant('{app}'));
  if not SafeBaseDir(Base) then
  begin
    Log('跳过数据清理：安装目录未通过安全校验: ' + Base);
    Exit;
  end;
  // 只清理本次安装器创建的目录（带安装标记），否则不动
  if not FileExists(Base + '\{#InstallMarker}') then
  begin
    Log('跳过数据清理：未找到安装标记: ' + Base);
    Exit;
  end;
  // 白名单：只允许清理这三个应用自有子目录
  if (SubName <> '配置') and (SubName <> '日志') and (SubName <> '试转预览') then Exit;
  Target := Base + '\' + SubName;
  Parent := RemoveBackslashUnlessRoot(ExtractFilePath(Target));
  if CompareText(Parent, Base) <> 0 then Exit;
  if not DirExists(Target) then Exit;
  Attr := GetFileAttributesW(Target);
  if (Attr <> $FFFFFFFF) and ((Attr and FILE_ATTRIBUTE_REPARSE_POINT) <> 0) then
  begin
    Log('跳过数据清理：目标为符号链接或挂载点: ' + Target);
    Exit;
  end;
  Log('清理应用数据目录: ' + Target);
  if not DelTree(Target, True, True, True) then
    Log('清理未完全成功: ' + Target);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
  begin
    if not UninstallSilent then
    begin
      if MsgBox('是否同时删除本程序生成的“配置”“日志”“试转预览”文件夹？' + #13#10 + #13#10 +
        '“FFOutput”输出文件夹及其中已转换的文件绝不会被删除；' + #13#10 +
        '安装目录以外的任何文件也不会被触碰。', mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
      begin
        Log('用户确认：清理本程序自有的配置、日志、试转预览目录');
        RemoveOwnedSubdir('配置');
        RemoveOwnedSubdir('日志');
        RemoveOwnedSubdir('试转预览');
      end
      else
        Log('用户选择：保留配置、日志、试转预览等用户数据');
    end
    else
      Log('静默卸载：保留用户数据（配置、日志、试转预览、FFOutput）');
  end;
end;