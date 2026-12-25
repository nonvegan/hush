; The installer for Windows. Built by packaging/windows.sh.
; Installs for one user, so it needs no administrator rights.

Unicode true
ManifestDPIAware true
RequestExecutionLevel user
SetCompressor /SOLID lzma

!include FileFunc.nsh
!include LogicLib.nsh
!include MUI2.nsh
!include Sections.nsh

!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\Hush"
!define RUN "Software\Microsoft\Windows\CurrentVersion\Run"
; Spotify doesn't allow others to hand it out, so it isn't in the installer.
!define SOLOIST "https://soloist-builds.spotifycdn.com/soloist_release_windows_x86_64.zip"
; The programs of a 64-bit Windows, seen from this installer, which is a 32-bit program.
!define TOOLS "$WINDIR\Sysnative"
; Where Task Manager notes that an entry was turned off.
!define SWITCHES "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"

Name "Hush"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Hush"
BrandingText "Hush ${VERSION}"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_COMPONENTSPAGE_NODESC
!define MUI_COMPONENTSPAGE_TEXT_TOP "Soloist is Spotify's own small player, for playing on this computer. Using it means accepting Spotify's terms of use. It also needs a key, which you enter in the settings of Hush."
!define MUI_FINISHPAGE_RUN "$INSTDIR\Hush.exe"
!define MUI_UNCONFIRMPAGE_TEXT_TOP "Hush will be removed. Your settings and your session stay. To remove them too, cancel, and sign out in Hush first."
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

VIProductVersion "${VERSION}.0"
VIAddVersionKey /LANG=${LANG_ENGLISH} "ProductName" "Hush"
VIAddVersionKey /LANG=${LANG_ENGLISH} "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=${LANG_ENGLISH} "FileDescription" "Hush Setup"
VIAddVersionKey /LANG=${LANG_ENGLISH} "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=${LANG_ENGLISH} "LegalCopyright" ""

; Hush runs this installer with /restart when it updates itself.
Var RESTART

Function Restart
    ${If} $RESTART == 1
    ${AndIf} ${FileExists} "$INSTDIR\Hush.exe"
        Exec '"$INSTDIR\Hush.exe"'
    ${EndIf}
FunctionEnd

Function .onInstSuccess
    Call Restart
FunctionEnd

Section "Hush"
    SectionIn RO
    SetOutPath "$INSTDIR"
    File "/oname=Hush.new.exe" "${PROGRAM}"
    ; Windows doesn't replace a program while it runs. The new one asks the old one to quit.
    again:
    ClearErrors
    ExecWait '"$INSTDIR\Hush.new.exe" --quit' $0
    ${If} ${Errors}
    ${OrIf} $0 != 0
        MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Hush is still running. Quit it, then try again." /SD IDCANCEL IDRETRY again
        Delete "$INSTDIR\Hush.new.exe"
        Call Restart
        SetErrorLevel 1
        Quit
    ${EndIf}
    ; It gives up its lock a moment before it is gone.
    Sleep 500
    ClearErrors
    Delete "$INSTDIR\Hush.exe"
    Rename "$INSTDIR\Hush.new.exe" "$INSTDIR\Hush.exe"
    ${If} ${Errors}
        MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Windows doesn't let go of the old Hush.exe yet." /SD IDCANCEL IDRETRY again
        Delete "$INSTDIR\Hush.new.exe"
        Call Restart
        SetErrorLevel 1
        Quit
    ${EndIf}

    CreateShortcut "$SMPROGRAMS\Hush.lnk" "$INSTDIR\Hush.exe"
    WriteUninstaller "$INSTDIR\Uninstall.exe"
    WriteRegStr HKCU "${UNINSTALL}" "DisplayName" "Hush"
    WriteRegStr HKCU "${UNINSTALL}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${UNINSTALL}" "DisplayIcon" "$INSTDIR\Hush.exe"
    WriteRegStr HKCU "${UNINSTALL}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${UNINSTALL}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
    WriteRegStr HKCU "${UNINSTALL}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
    WriteRegDWORD HKCU "${UNINSTALL}" "NoModify" 1
    WriteRegDWORD HKCU "${UNINSTALL}" "NoRepair" 1
    SectionGetSize 0 $0
    WriteRegDWORD HKCU "${UNINSTALL}" "EstimatedSize" $0
SectionEnd

Section "Shortcut on the desktop" DESKTOP
    CreateShortcut "$DESKTOP\Hush.lnk" "$INSTDIR\Hush.exe"
SectionEnd

Section "Start together with Windows" STARTUP
    ; The same entry that the settings of Hush write.
    WriteRegStr HKCU "${RUN}" "Hush" '"$INSTDIR\Hush.exe" --background'
SectionEnd

; Not chosen by itself, so an update or a silent installation never downloads anything.
; Choosing it again brings the latest one, which is needed every 90 days.
Section /o "Soloist, to play on this computer (download from Spotify)" SOLOIST_PLAYER
    InitPluginsDir
    DetailPrint "Downloading Soloist from Spotify..."
    nsExec::ExecToLog '"${TOOLS}\curl.exe" --fail --silent --show-error --proto =https --connect-timeout 20 --max-time 900 --output "$PLUGINSDIR\soloist.zip" "${SOLOIST}"'
    Pop $0
    ${If} $0 == 0
        ; Hush looks here, and one folder further down.
        CreateDirectory "$LOCALAPPDATA\Programs\Soloist"
        DetailPrint "Unpacking Soloist..."
        nsExec::ExecToLog '"${TOOLS}\tar.exe" -xf "$PLUGINSDIR\soloist.zip" -C "$LOCALAPPDATA\Programs\Soloist"'
        Pop $0
    ${EndIf}
    ${If} $0 != 0
        MessageBox MB_OK|MB_ICONEXCLAMATION "Soloist could not be installed. Hush is, and works without it. Settings > This computer shows how to add Soloist." /SD IDOK
    ${EndIf}
SectionEnd

Section "-What wasn't chosen"
    ${IfNot} ${SectionIsSelected} ${DESKTOP}
        Delete "$DESKTOP\Hush.lnk"
    ${EndIf}
    ${IfNot} ${SectionIsSelected} ${STARTUP}
        DeleteRegValue HKCU "${RUN}" "Hush"
    ${EndIf}
    ; Windows keeps the pictures of programs and shortcuts. This asks it to look at them again.
    System::Call 'shell32::SHChangeNotify(i 0x2000, i 0x1005, w "$INSTDIR\Hush.exe", p 0)'
    System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0x1000, p 0, p 0)'
SectionEnd

Function .onInit
    ${GetParameters} $0
    ClearErrors
    ${GetOptions} $0 "/restart" $1
    ${IfNot} ${Errors}
        StrCpy $RESTART 1
    ${EndIf}
    ; An update keeps what was chosen before.
    ${If} ${FileExists} "$INSTDIR\Hush.exe"
        ${IfNot} ${FileExists} "$DESKTOP\Hush.lnk"
            !insertmacro UnselectSection ${DESKTOP}
        ${EndIf}
        ReadRegStr $0 HKCU "${RUN}" "Hush"
        ${If} $0 == ""
            !insertmacro UnselectSection ${STARTUP}
        ${EndIf}
    ${EndIf}
FunctionEnd

Section "Uninstall"
    again:
    ClearErrors
    ExecWait '"$INSTDIR\Hush.exe" --quit' $0
    ${IfNot} ${Errors}
    ${AndIf} $0 != 0
        MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Hush is still running. Quit it, then try again." /SD IDCANCEL IDRETRY again
        SetErrorLevel 1
        Quit
    ${EndIf}
    Sleep 500
    Delete "$INSTDIR\Hush.exe"
    Delete "$INSTDIR\Uninstall.exe"
    RMDir "$INSTDIR"
    Delete "$SMPROGRAMS\Hush.lnk"
    Delete "$DESKTOP\Hush.lnk"
    DeleteRegValue HKCU "${RUN}" "Hush"
    DeleteRegValue HKCU "${SWITCHES}" "Hush"
    DeleteRegKey HKCU "${UNINSTALL}"
SectionEnd
