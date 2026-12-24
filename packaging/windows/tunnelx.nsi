Unicode true
RequestExecutionLevel user
!include "MUI2.nsh"
!include "x64.nsh"
!define REGKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\TunnelX"
!define MUI_ICON "..\..\apps\desktop\src-tauri\icons\icon.ico"
Name "TunnelX ${VERSION}"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\TunnelX"
SetCompressor /SOLID lzma
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "TunnelX"
VIAddVersionKey "FileDescription" "TunnelX per-user setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "TunnelX"
!ifdef SIGNTOOL
!uninstfinalize '"${SIGNTOOL}" sign /sha1 ${THUMBPRINT} /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 "%1"' = 0
!endif

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_TEXT "TunnelX requires Microsoft Edge WebView2. Start TunnelX Daemon from the Start menu before opening TunnelX. The daemon starts automatically at your next sign-in."
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "SimpChinese"

; Refuse a partial update while the current user's executable is in use.
!macro CheckUnlocked file
  ${If} ${FileExists} "$INSTDIR\${file}"
    System::Call 'kernel32::CreateFileW(w "$INSTDIR\${file}", i 0x40000000, i 0, p 0, i 3, i 0, p 0) p.r0'
    ${If} $0 == -1
      MessageBox MB_ICONSTOP "Close TunnelX, tunnelx and tunnelxd before continuing." /SD IDOK
      SetErrorLevel 2
      Abort
    ${EndIf}
    System::Call 'kernel32::CloseHandle(p r0)'
  ${EndIf}
!macroend

!macro Prepare
  SetShellVarContext current
  SetRegView 64
  !insertmacro CheckUnlocked "tunnelx.exe"
  !insertmacro CheckUnlocked "tunnelxd.exe"
  !insertmacro CheckUnlocked "tunnelx-gui.exe"
!macroend

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "TunnelX requires 64-bit Windows." /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

Section "TunnelX"
  !insertmacro Prepare
  SetOutPath "$INSTDIR"
  File "${BIN}\tunnelx.exe"
  File "${BIN}\tunnelxd.exe"
  File "${BIN}\tunnelx-gui.exe"
!ifdef GNU_LOADER
  File "${BIN}\WebView2Loader.dll"
!endif
  File "..\..\apps\desktop\public\OFL.txt"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\TunnelX.lnk" "$INSTDIR\tunnelx-gui.exe"
  CreateShortcut "$SMPROGRAMS\TunnelX Daemon.lnk" "$INSTDIR\tunnelxd.exe" "--desktop" "" 0 SW_SHOWMINIMIZED
  CreateShortcut "$SMSTARTUP\TunnelX Daemon.lnk" "$INSTDIR\tunnelxd.exe" "--desktop" "" 0 SW_SHOWMINIMIZED
  WriteRegStr HKCU "${REGKEY}" "DisplayName" "TunnelX"
  WriteRegStr HKCU "${REGKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${REGKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${REGKEY}" "DisplayIcon" "$INSTDIR\tunnelx-gui.exe"
  WriteRegStr HKCU "${REGKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${REGKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${REGKEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  !insertmacro Prepare
  Delete "$SMPROGRAMS\TunnelX.lnk"
  Delete "$SMPROGRAMS\TunnelX Daemon.lnk"
  Delete "$SMSTARTUP\TunnelX Daemon.lnk"
  Delete "$INSTDIR\tunnelx.exe"
  Delete "$INSTDIR\tunnelxd.exe"
  Delete "$INSTDIR\tunnelx-gui.exe"
!ifdef GNU_LOADER
  Delete "$INSTDIR\WebView2Loader.dll"
!endif
  Delete "$INSTDIR\OFL.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${REGKEY}"
SectionEnd
