; ------------------------------------------------------------------
; Prism 安装器 · Inno Setup 7
; 风格：modern dark polar（深色蓝色调，贴合 Liquid Glass 液态玻璃主题）
; per-user 安装（软件会向 exe 同级目录写索引缓存，不可装 Program Files）
; 内置 WebView2 运行时离线安装器：缺失时自动静默安装
;
; 构建前准备：
;   1) scripts/init-icons.ps1 生成 src-tauri/icons
;   2) installer/gen_assets.py 生成 wizard-image.png / wizard-small.png
;   3) 下载 WebView2 离线安装器到本目录：
;      https://go.microsoft.com/fwlink/?linkid=2124701
;      保存为 MicrosoftEdgeWebView2RuntimeInstallerX64.exe
;   4) 编译：ISCC.exe installer\installer.iss
;      可用 /DBinDir=... 指定二进制目录（默认 GNU target）
; ------------------------------------------------------------------

; 二进制目录：默认 GNU 工具链产物，可用 ISCC /DBinDir=... 覆盖（CI 用 MSVC）
#ifndef BinDir
  #define BinDir "..\src-tauri\target\x86_64-pc-windows-gnu\release"
#endif

[Setup]
; ---- 标识 ----
AppId={{7C2E9C1A-4B6E-4F3A-9D8B-1A2C3D4E5F60}
AppName=Prism
AppVersion=0.1.1
AppVerName=Prism 0.1.1
AppPublisher=Prism
AppPublisherURL=https://github.com/YLSHZ/prism
AppSupportURL=https://github.com/YLSHZ/prism/issues
AppComments=液态玻璃文件搜索
AppMutex=Prism_AppMutex

; ---- 包装 ----
OutputDir=..\dist
OutputBaseFilename=prism-setup
Compression=lzma2/ultra64
SolidCompression=yes
InternalCompressLevel=ultra
SetupIconFile=..\src-tauri\icons\icon.ico
UninstallDisplayIcon={app}\prism.exe
UninstallDisplayName=Prism
VersionInfoVersion=0.1.1.0
VersionInfoCompany=Prism
VersionInfoDescription=Prism 液态玻璃文件搜索安装程序
VersionInfoProductName=Prism
VersionInfoTextVersion=0.1.1
CloseApplications=force
CloseApplicationsFilter=prism.exe

; ---- 权限与默认路径：per-user，默认装到用户目录（可写，缓存落在 exe 同级） ----
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\Prism
DisableProgramGroupPage=yes
DefaultGroupName=Prism
AllowNoIcons=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

; ---- 界面：深色现代样式，保持高级感 ----
WizardStyle=modern dark polar includetitlebar
WizardSizePercent=110
WizardImageFile=wizard-image.png
WizardSmallImageFile=wizard-small.png
DisableWelcomePage=no
DisableDirPage=auto
DisableReadyPage=no
DisableFinishedPage=no
ShowLanguageDialog=no

; ---- 其他 ----
SetupLogging=yes
RestartApplications=no

; ---- 语言：仅简体中文 ----
[Languages]
Name: "chinesesimp"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"

; ---- 任务：询问是否创建桌面快捷方式 ----
[Tasks]
Name: "desktopicon"; Description: "在桌面创建快捷方式"; GroupDescription: "附加任务："; Flags: checkedonce

; ---- 文件 ----
; 主程序 + WebView2 Loader；WebView2 离线安装器按需解压到临时目录（dontcopy，不占安装目录）
[Files]
Source: "{#BinDir}\prism.exe"; DestDir: "{app}"; Flags: ignoreversion uninsrestartdelete
Source: "{#BinDir}\WebView2Loader.dll"; DestDir: "{app}"; Flags: ignoreversion uninsrestartdelete skipifsourcedoesntexist
Source: "MicrosoftEdgeWebView2RuntimeInstallerX64.exe"; DestDir: "{tmp}"; DestName: "WebView2Setup.exe"; Flags: dontcopy nocompression

; ---- 快捷方式 ----
; ---- 升级自旧版 GlassSearch 时清理旧快捷方式 ----
[InstallDelete]
Type: files; Name: "{autodesktop}\GlassSearch.lnk"
Type: files; Name: "{group}\GlassSearch.lnk"
Type: files; Name: "{group}\卸载 GlassSearch.lnk"

[Icons]
Name: "{group}\Prism"; Filename: "{app}\prism.exe"; Comment: "液态玻璃文件搜索"
Name: "{group}\卸载 Prism"; Filename: "{uninstallexe}"; Comment: "卸载 Prism"
Name: "{autodesktop}\Prism"; Filename: "{app}\prism.exe"; Comment: "液态玻璃文件搜索"; Tasks: desktopicon

; ---- 完成页：询问是否立即启动 ----
[Run]
Filename: "{app}\prism.exe"; Description: "立即启动 Prism"; Flags: nowait postinstall skipifsilent unchecked

; ---- 卸载：整目录移除 ----
[UninstallDelete]
Type: filesandordirs; Name: "{app}"

[Code]
const
  WV2_GUID = '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
  WV2_KEY     = 'Software\Microsoft\EdgeUpdate\Clients\' + WV2_GUID;
  WV2_KEY_WOW = 'Software\WOW6432Node\Microsoft\EdgeUpdate\Clients\' + WV2_GUID;

{ 查询已安装的 WebView2 运行时版本；返回空串表示未安装 }
function QueryWebView2Version(): String;
var
  v: String;
begin
  Result := '';
  v := '';
  if RegQueryStringValue(HKLM64, WV2_KEY_WOW, 'pv', v) and (v <> '') and (v <> '0.0.0.0') then
  begin Result := v; Exit; end;
  v := '';
  if RegQueryStringValue(HKLM32, WV2_KEY, 'pv', v) and (v <> '') and (v <> '0.0.0.0') then
  begin Result := v; Exit; end;
  v := '';
  if RegQueryStringValue(HKCU, WV2_KEY, 'pv', v) and (v <> '') and (v <> '0.0.0.0') then
  begin Result := v; Exit; end;
end;

{ 安装前：缺 WebView2 时自动静默安装（需要管理员权限时弹一次 UAC） }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
  Installer: String;
begin
  Result := '';
  NeedsRestart := False;

  if QueryWebView2Version() <> '' then
    Exit;

  if SuppressibleMsgBox(
       '检测到本机缺少 Microsoft Edge WebView2 运行时。' + #13#10 +
       'Prism 的界面依赖它渲染，安装程序将自动安装（约 1~2 分钟）。' + #13#10 + #13#10 +
       '如系统弹出权限确认窗口，请点击“是”。' + #13#10 + #13#10 +
       '是否继续安装？',
       mbConfirmation, MB_YESNO, IDYES) <> IDYES then
  begin
    Result := '安装已取消：缺少 WebView2 运行时，Prism 界面无法正常显示。';
    Exit;
  end;

  ExtractTemporaryFile('WebView2Setup.exe');
  Installer := ExpandConstant('{tmp}\WebView2Setup.exe');

  if IsAdmin then
    Exec(Installer, '/silent /install', '', SW_HIDE, ewWaitUntilTerminated, ResultCode)
  else if not ShellExec('runas', Installer, '/silent /install', '', SW_SHOWNORMAL, ewWaitUntilTerminated, ResultCode) then
  begin
    Result := '自动安装 WebView2 运行时被取消或无法启动。' + #13#10 +
      '请先手动安装 WebView2 运行时（https://developer.microsoft.com/microsoft-edge/webview2/），再重新运行本安装程序。';
    Exit;
  end;

  if QueryWebView2Version() = '' then
    Result := 'WebView2 运行时安装未成功（返回码 ' + IntToStr(ResultCode) + '）。' + #13#10 +
      '请手动安装 WebView2 运行时后重试。';
end;