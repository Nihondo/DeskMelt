; Installer of one Windows app of DeskMelt (W-133), built by scripts/build-windows-installer.sh, which passes:
;   NAME       "DeskMelt" or "DeskMelt Server": the folder, the shortcut and the entry in Settings > Apps
;   EXE        the app
;   MCP        (client only) the MCP helper beside it
;   VERSION, FILES (folder of the executables and WinSparkle.dll), ROOT (the repository), OUTPUT
;
; For the signed-in user only, so neither installing nor updating asks for an administrator. The folder is fixed: the
; server's login startup and its firewall permission name the path of the exe.
;
; An update is this same installer started by WinSparkle with /UPDATE (`sparkle:installerArguments` of the appcast): it
; asks nothing, waits until the old app has ended, and starts the new one.

Unicode true
ManifestDPIAware true
ManifestSupportedOS all
RequestExecutionLevel user
SetCompressor /SOLID lzma

!include MUI2.nsh
!include FileFunc.nsh
!include LogicLib.nsh

!define RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${NAME}"

Name "${NAME}"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\${NAME}"
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"
BrandingText "${NAME} ${VERSION}"

VIProductVersion "${VERSION}.0"
; The same in every signed file (.signpath/).
VIAddVersionKey "ProductName" "DeskMelt"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "${NAME} Setup"
VIAddVersionKey "LegalCopyright" "MIT License"

Var IsUpdate

!define MUI_ICON "${ROOT}/Apps/DeskMeltRust/crates/deskmelt-server-win/resources/deskmelt.ico"
!define MUI_UNICON "${MUI_ICON}"
; scripts/make-installer-art.sh; PickPicture replaces it with the one that fits.
!define MUI_WELCOMEFINISHPAGE_BITMAP "${ROOT}/packaging/windows/welcome-en-100.bmp"
!define MUI_CUSTOMFUNCTION_GUIINIT PickPicture
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipInUpdate
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipInUpdate
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Japanese"

LangString StillRunning ${LANG_ENGLISH} "${NAME} is running. Quit it, then click Retry."
LangString StillRunning ${LANG_JAPANESE} "${NAME} が起動しています。終了してから［再試行］をクリックしてください。"
LangString Waiting ${LANG_ENGLISH} "Waiting for ${NAME} to quit…"
LangString Waiting ${LANG_JAPANESE} "${NAME} の終了を待っています…"

Function .onInit
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/UPDATE" $R1
  ${If} ${Errors}
    StrCpy $IsUpdate 0
  ${Else}
    StrCpy $IsUpdate 1
    SetAutoClose true
  ${EndIf}
FunctionEnd

Function SkipInUpdate
  ${If} $IsUpdate = 1
    Abort
  ${EndIf}
FunctionEnd

; The pages stretch their picture to its place, whose shape follows the language's font and whose size the display scale.
!macro PictureFor LANGUAGE
  ${If} $R0 <= 96
    File "/oname=$PLUGINSDIR\modern-wizard.bmp" "${ROOT}/packaging/windows/welcome-${LANGUAGE}-100.bmp"
  ${ElseIf} $R0 <= 144
    File "/oname=$PLUGINSDIR\modern-wizard.bmp" "${ROOT}/packaging/windows/welcome-${LANGUAGE}-150.bmp"
  ${Else}
    File "/oname=$PLUGINSDIR\modern-wizard.bmp" "${ROOT}/packaging/windows/welcome-${LANGUAGE}-200.bmp"
  ${EndIf}
!macroend

Function PickPicture
  System::Call "user32::GetDpiForSystem() i.R0"
  ${If} $LANGUAGE = ${LANG_JAPANESE}
    !insertmacro PictureFor ja
  ${Else}
    !insertmacro PictureFor en
  ${EndIf}
FunctionEnd

; Goes on once the app has ended: Windows opens the file of a running program for reading only. ATTEMPTS:
; how often to look, four times a second, before asking the user.
!macro WaitForTheAppToEnd ATTEMPTS
  DetailPrint "$(Waiting)"
  ${Do}
    StrCpy $R2 0
    ${Do}
      ${IfNot} ${FileExists} "$INSTDIR\${EXE}"
        ${Break}
      ${EndIf}
      ClearErrors
      FileOpen $R3 "$INSTDIR\${EXE}" a
      ${IfNot} ${Errors}
        FileClose $R3
        ${Break}
      ${EndIf}
      IntOp $R2 $R2 + 1
      Sleep 250
    ${LoopUntil} $R2 >= ${ATTEMPTS}
    ${If} $R2 < ${ATTEMPTS}
      ${Break}
    ${EndIf}
    ${If} ${Cmd} `MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(StillRunning)" /SD IDCANCEL IDCANCEL`
      SetErrorLevel 1
      Abort
    ${EndIf}
  ${Loop}
!macroend

!ifdef MCP
; An AI tool may be running the helper, and it is not ours to end. A running program can be moved away, though: it goes
; on from the temporary folder until the tool ends it. That folder may be on another drive, where a running program cannot
; go: then it stays beside the app under another name, and the next install or uninstall deletes it.
!macro MoveMcpAway
  Delete "$INSTDIR\${MCP}.*.old"
  Delete "$INSTDIR\${MCP}"
  ${If} ${FileExists} "$INSTDIR\${MCP}"
    GetTempFileName $R4
    Delete "$R4"
    Rename "$INSTDIR\${MCP}" "$R4"
    ${If} ${FileExists} "$INSTDIR\${MCP}"
      ; What a move to another drive may have copied there.
      Delete "$R4"
      System::Call "kernel32::GetTickCount() i.R4"
      Rename "$INSTDIR\${MCP}" "$INSTDIR\${MCP}.$R4.old"
    ${EndIf}
  ${EndIf}
!macroend
!endif

Section
  ${If} $IsUpdate = 1
    !insertmacro WaitForTheAppToEnd 120
  ${Else}
    !insertmacro WaitForTheAppToEnd 4
  ${EndIf}
  SetOutPath "$INSTDIR"
!ifdef MCP
  !insertmacro MoveMcpAway
  File "${FILES}/${MCP}"
!endif
  File "${FILES}/${EXE}"
  File "${FILES}/WinSparkle.dll"
  File "/oname=LICENSE.txt" "${ROOT}/LICENSE"
  File "${ROOT}/THIRD_PARTY_NOTICES.md"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  ; An update leaves the Start menu as the user has it.
  ${If} $IsUpdate = 0
    CreateShortcut "$SMPROGRAMS\${NAME}.lnk" "$INSTDIR\${EXE}"
  ${EndIf}

  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${EXE}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "DeskMelt"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $R5 $R6 $R7
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" $R5

  ${If} $IsUpdate = 1
    Exec '"$INSTDIR\${EXE}"'
  ${EndIf}
SectionEnd

; The settings, the saved servers and the pairing code stay.
Section "Uninstall"
  !insertmacro WaitForTheAppToEnd 4
!ifdef MCP
  !insertmacro MoveMcpAway
  ; What the client registers for its notifications.
  DeleteRegKey HKCU "Software\Classes\AppUserModelId\DeskMelt.Client"
!else
  ; "Launch at login", unless it starts another copy.
  ReadRegStr $R0 HKCU "${RUN_KEY}" "${NAME}"
  ${If} $R0 == '"$INSTDIR\${EXE}"'
    DeleteRegValue HKCU "${RUN_KEY}" "${NAME}"
  ${EndIf}
!endif
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\WinSparkle.dll"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\THIRD_PARTY_NOTICES.md"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${NAME}.lnk"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
SectionEnd
