Unicode true
RequestExecutionLevel user
SetCompressor /SOLID lzma
!include "MUI2.nsh"
!include "x64.nsh"

!define PRODUCT "EhViewer for Windows 11"
!define APP "EhViewer-Windows11.exe"
!define FOLDER "$LOCALAPPDATA\Programs\EhViewer-Windows11"
!define LINK "$SMPROGRAMS\EhViewer for Windows 11 (x64).lnk"
!define REGKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\EhViewer-Windows11-x64"

Name "${PRODUCT}"
OutFile "..\release\EhViewer-Windows11-${VERSION}-x64-setup.exe"
InstallDir "${FOLDER}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${PRODUCT}"
VIAddVersionKey "FileDescription" "${PRODUCT} Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "EhViewer contributors"
!define MUI_ICON "..\assets\icon.ico"
!define MUI_UNICON "..\assets\icon.ico"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

Function .onInit
    ${IfNot} ${RunningX64}
        Abort
    ${EndIf}
    StrCpy $INSTDIR "${FOLDER}"
FunctionEnd

Section
    SetShellVarContext current
    SetOutPath "$INSTDIR"
    File /oname=${APP} "..\release\EhViewer-Windows11-${VERSION}-x64.exe"
    WriteUninstaller "$INSTDIR\Uninstall.exe"
    CreateShortcut "${LINK}" "$INSTDIR\${APP}"
    WriteRegStr HKCU "${REGKEY}" "DisplayName" "${PRODUCT} (x64)"
    WriteRegStr HKCU "${REGKEY}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${REGKEY}" "DisplayIcon" "$INSTDIR\${APP}"
    WriteRegStr HKCU "${REGKEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${REGKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
    WriteRegDWORD HKCU "${REGKEY}" "NoModify" 1
    WriteRegDWORD HKCU "${REGKEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
    SetShellVarContext current
    StrCmp "$INSTDIR" "${FOLDER}" +2
    Abort
    Delete "$INSTDIR\${APP}"
    IfFileExists "$INSTDIR\${APP}" 0 +2
    Abort
    Delete "${LINK}"
    DeleteRegKey HKCU "${REGKEY}"
    Delete "$INSTDIR\Uninstall.exe"
    RMDir "$INSTDIR"
SectionEnd
