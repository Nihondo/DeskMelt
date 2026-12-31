; Installer of one Windows app of DeskMelt (W-133), built by scripts/build-windows-installer.sh, which passes:
;   NAME       "DeskMelt" or "DeskMelt Server": the folder, the shortcut and the entry in Settings > Apps
;   EXE        the app
;   MCP        (client only) the MCP helper beside it
;   SERVICE    (server only) the input service, an optional component (W-136)
;   VERSION, FILES (folder of the executables and WinSparkle.dll), ROOT (the repository), OUTPUT
;
; For the signed-in user only, so neither installing nor updating asks for an administrator. The folder is fixed: the
; server's login startup and its firewall permission name the path of the exe.
;
; An update is this same installer started by WinSparkle with /UPDATE (`sparkle:installerArguments` of the appcast): it
; asks nothing, waits until the old app has ended, and starts the new one.
;
; With the optional component of the server, which controls windows of apps that run as administrator, the server and the
; service are in Program Files: the service must be able to trust the server's files. This installer itself still runs
; without administrator rights. It starts a second copy of itself with them (/ELEVATED=…), which touches only Program Files
; and what the service registers, and nothing else is ever started with them from a folder that the user can write to.

Unicode true
ManifestDPIAware true
ManifestSupportedOS all
RequestExecutionLevel user
SetCompressor /SOLID lzma

!include MUI2.nsh
!include FileFunc.nsh
!include LogicLib.nsh
!include Sections.nsh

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
; Where the app is: $INSTDIR, or ${PROTECTED} with the component. uninstall.exe and the licenses are always in $INSTDIR.
Var AppFolder
!ifdef SERVICE
  ; `server_folder` and `service_folder` of dm-win/src/elevated_permission.rs.
  !define PROTECTED "$PROGRAMFILES64\DeskMelt\Server"
  !define SERVICE_FOLDER "$PROGRAMFILES64\DeskMelt\InputService"
  ; "", or what the copy with administrator rights does: "install" or "remove".
  Var Elevated
  ; Exit codes of that copy, beside 0: nothing is installed or an old version is unchanged; the server is there, but not
  ; the service.
  !define NOT_INSTALLED 1
  !define NO_SERVICE 3
!endif

!define MUI_ICON "${ROOT}/Apps/DeskMeltRust/crates/deskmelt-server-win/resources/deskmelt.ico"
!define MUI_UNICON "${MUI_ICON}"
; scripts/make-installer-art.sh; PickPicture replaces it with the one that fits.
!define MUI_WELCOMEFINISHPAGE_BITMAP "${ROOT}/packaging/windows/welcome-en-100.bmp"
!define MUI_CUSTOMFUNCTION_GUIINIT PickPicture
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipInUpdate
!insertmacro MUI_PAGE_WELCOME
!ifdef SERVICE
  !define MUI_PAGE_CUSTOMFUNCTION_PRE SkipInUpdate
  !insertmacro MUI_PAGE_COMPONENTS
!endif
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$AppFolder\${EXE}"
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

!ifdef SERVICE
LangString Component ${LANG_ENGLISH} "Control of administrator windows"
LangString Component ${LANG_JAPANESE} "管理者のウィンドウの操作"
LangString AboutApp ${LANG_ENGLISH} "Shares the windows of this PC with your other devices."
LangString AboutApp ${LANG_JAPANESE} "この PC のウィンドウを、ほかの端末から使えるようにします。"
LangString AboutComponent ${LANG_ENGLISH} "Lets connected devices control administrator windows and User Account Control prompts, once you allow it in the server's settings. Every update then asks for an administrator."
LangString AboutComponent ${LANG_JAPANESE} "管理者のウィンドウとユーザー アカウント制御を、接続した端末から操作できるようにします。使うには、サーバの設定での許可も必要です。更新のたびに、管理者の承認が必要になります。"
LangString AsAdministrator ${LANG_ENGLISH} "Waiting for an administrator's approval…"
LangString AsAdministrator ${LANG_JAPANESE} "管理者の承認を待っています…"
LangString Refused ${LANG_ENGLISH} "An administrator did not approve the change. Nothing was changed."
LangString Refused ${LANG_JAPANESE} "管理者の承認が得られませんでした。何も変更していません。"
LangString ElevatedFailed ${LANG_ENGLISH} "The files in Program Files could not be changed."
LangString ElevatedFailed ${LANG_JAPANESE} "Program Files のファイルを変更できませんでした。"
LangString NoService ${LANG_ENGLISH} "${NAME} was installed, but the control of administrator windows does not work. Restart Windows and install again."
LangString NoService ${LANG_JAPANESE} "${NAME} はインストールしましたが、管理者のウィンドウの操作は使えません。Windows を再起動してから、もう一度インストールしてください。"

; The list of the components page. The last section does the work, after what is chosen here.
Section "${NAME}" SEC_APP
  SectionIn RO
SectionEnd
Section /o "$(Component)" SEC_SERVICE
SectionEnd
!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SEC_APP} "$(AboutApp)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SEC_SERVICE} "$(AboutComponent)"
!insertmacro MUI_FUNCTION_DESCRIPTION_END
!endif

; The copy in Program Files is every user's. It is this user's only when their registration says so: another account may have
; installed the component, and removing or updating this user's app must not touch it, also when their own exe is gone.
!macro FindTheApp
  StrCpy $AppFolder $INSTDIR
!ifdef SERVICE
  ${If} ${FileExists} "${PROTECTED}\${EXE}"
    ReadRegStr $R0 HKCU "${UNINSTALL_KEY}" "DisplayIcon"
    ${If} $R0 == "${PROTECTED}\${EXE}"
      StrCpy $AppFolder "${PROTECTED}"
    ${EndIf}
  ${EndIf}
!endif
!macroend

Function un.onInit
  !insertmacro FindTheApp
FunctionEnd

Function .onInit
  !insertmacro FindTheApp
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/UPDATE" $R1
  ${If} ${Errors}
    StrCpy $IsUpdate 0
  ${Else}
    StrCpy $IsUpdate 1
    SetAutoClose true
  ${EndIf}
!ifdef SERVICE
  ; Without a copy of their own, the server that asked for the update is the one in Program Files.
  ${If} $IsUpdate = 1
  ${AndIfNot} ${FileExists} "$INSTDIR\${EXE}"
  ${AndIf} ${FileExists} "${PROTECTED}\${EXE}"
    StrCpy $AppFolder "${PROTECTED}"
  ${EndIf}
  ClearErrors
  ${GetOptions} $R0 "/ELEVATED=" $Elevated
  ${If} ${Errors}
    StrCpy $Elevated ""
  ${EndIf}
  ; As it is installed, until the user chooses something else; an update asks nothing.
  ${If} $AppFolder != $INSTDIR
    !insertmacro SelectSection ${SEC_SERVICE}
  ${EndIf}
!endif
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

; Goes on once the app has ended: Windows opens the file of a running program for reading only. In Program Files it always
; does so without administrator rights; there the server's lock is looked at (`win::instance_lock`). ATTEMPTS: how often to
; look, four times a second, before asking the user.
!macro WaitForTheAppToEnd ATTEMPTS
  DetailPrint "$(Waiting)"
  ${Do}
    StrCpy $R2 0
    ${Do}
      ${IfNot} ${FileExists} "$AppFolder\${EXE}"
        ${Break}
      ${EndIf}
!ifdef SERVICE
      ${If} $AppFolder != $INSTDIR
      ${AndIf} $Elevated == ""
        System::Call 'kernel32::OpenMutexW(i 0x100000, i 0, w "Local\DeskMelt.Server.default") p .R3'
        ${If} $R3 P= 0
          ${Break}
        ${EndIf}
        System::Call 'kernel32::CloseHandle(p R3)'
      ${Else}
!endif
      ClearErrors
      FileOpen $R3 "$AppFolder\${EXE}" a
      ${IfNot} ${Errors}
        FileClose $R3
        ${Break}
      ${EndIf}
!ifdef SERVICE
      ${EndIf}
!endif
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

!ifdef SERVICE
; Starts FILE with administrator rights, which asks for them, and waits until it has ended. $R0: its exit code, or "refused".
!macro RunAsAdministrator FILE PARAMETERS
  DetailPrint "$(AsAdministrator)"
  ; SHELLEXECUTEINFOW with SEE_MASK_NOCLOSEPROCESS, for the handle of the process in its last field.
  System::Call '*(i 60, i 0x40, p $HWNDPARENT, w "runas", w "${FILE}", w "${PARAMETERS}", p 0, i 0, p 0, p 0, p 0, p 0, i 0, p 0, p 0) p .R8'
  System::Call 'shell32::ShellExecuteExW(p R8) i .R0'
  System::Call '*$R8(i, i, p, p, p, p, p, i, p, p, p, p, i, p, p .R9)'
  System::Free $R8
  ${If} $R0 = 0
    StrCpy $R0 "refused"
  ${Else}
    ; Approved: in an update the running server ends only now (`win::update_approval`).
    ${If} $IsUpdate = 1
      System::Call 'kernel32::OpenEventW(i 2, i 0, w "Local\DeskMelt.Server.UpdateApproved") p .R8'
      ${If} $R8 P<> 0
        System::Call 'kernel32::SetEvent(p R8)'
        System::Call 'kernel32::CloseHandle(p R8)'
      ${EndIf}
    ${EndIf}
    System::Call 'kernel32::WaitForSingleObject(p R9, i -1)'
    System::Call 'kernel32::GetExitCodeProcess(p R9, *i .R0)'
    System::Call 'kernel32::CloseHandle(p R9)'
  ${EndIf}
!macroend

; After RunAsAdministrator: goes on after 0 and NO_SERVICE. An update leaves the user with the server that was there: a second
; copy of one that still runs ends by itself.
!macro StopUnlessDone
  ${If} $R0 != 0
  ${AndIf} $R0 != ${NO_SERVICE}
    ${If} $IsUpdate = 1
      Exec '"$AppFolder\${EXE}"'
    ${ElseIf} $R0 == "refused"
      MessageBox MB_OK|MB_ICONEXCLAMATION "$(Refused)" /SD IDOK
    ${Else}
      MessageBox MB_OK|MB_ICONSTOP "$(ElevatedFailed)" /SD IDOK
    ${EndIf}
    SetErrorLevel 1
    ${If} $IsUpdate = 1
      Quit
    ${EndIf}
    Abort
  ${EndIf}
!macroend

; "Launch at login", when it starts the copy at FROM.
!macro MoveLoginStartup FROM TO
  ReadRegStr $R0 HKCU "${RUN_KEY}" "${NAME}"
  ${If} $R0 == '"${FROM}\${EXE}"'
    WriteRegStr HKCU "${RUN_KEY}" "${NAME}" '"${TO}\${EXE}"'
  ${EndIf}
!macroend

; The copy with administrator rights. No plug-in, no page and nothing of the user's: it may be another user's account.
Function RunElevated
  StrCpy $R7 0 ; whether the server was here before
  ${If} ${FileExists} "${PROTECTED}\${EXE}"
    StrCpy $R7 1
  ${EndIf}
  StrCpy $AppFolder "${PROTECTED}"
  !insertmacro WaitForTheAppToEnd 120
  StrCpy $R0 0
  ClearErrors
  ; The service's exe, too, runs from a folder that only administrators can write to.
  SetOutPath "${SERVICE_FOLDER}\setup"
  File "${FILES}/${SERVICE}"
  ${If} $Elevated == "install"
    SetOutPath "${PROTECTED}"
    File "${FILES}/${EXE}"
    File "${FILES}/WinSparkle.dll"
    ${If} ${Errors}
      StrCpy $R0 ${NOT_INSTALLED}
    ${Else}
      ExecWait '"${SERVICE_FOLDER}\setup\${SERVICE}" --install-service --server "${PROTECTED}\${EXE}"' $R1
      ${If} ${Errors}
      ${OrIf} $R1 <> 0
        StrCpy $R0 ${NO_SERVICE}
      ${EndIf}
    ${EndIf}
    ; Installed for the first time, it is there as a whole or not at all.
    ${If} $R0 <> 0
    ${AndIf} $R7 = 0
      StrCpy $R0 ${NOT_INSTALLED}
      SetOutPath "$WINDIR"
      ExecWait '"${SERVICE_FOLDER}\setup\${SERVICE}" --uninstall-service'
    ${EndIf}
  ${Else}
    SetOutPath "$WINDIR"
    ExecWait '"${SERVICE_FOLDER}\setup\${SERVICE}" --uninstall-service' $R1
    ${If} ${Errors}
    ${OrIf} $R1 <> 0
      StrCpy $R0 ${NOT_INSTALLED}
    ${EndIf}
  ${EndIf}
  SetOutPath "$WINDIR"
  Delete "${SERVICE_FOLDER}\setup\${SERVICE}"
  RMDir "${SERVICE_FOLDER}\setup"
  RMDir "${SERVICE_FOLDER}"
  RMDir "$PROGRAMFILES64\DeskMelt"
  SetErrorLevel $R0
FunctionEnd
!endif

Section "-install"
!ifdef SERVICE
  ${If} $Elevated != ""
    Call RunElevated
    Quit
  ${EndIf}
!endif
  ${If} $IsUpdate = 1
!ifdef SERVICE
    ; Asks for the administrator while the server still runs: a connected device may have to answer.
    ${If} $AppFolder == $INSTDIR
      !insertmacro WaitForTheAppToEnd 120
    ${EndIf}
!else
    !insertmacro WaitForTheAppToEnd 120
!endif
  ${Else}
    !insertmacro WaitForTheAppToEnd 4
  ${EndIf}
!ifdef SERVICE
  ; First: when it is refused, nothing has changed.
  ${If} ${SectionIsSelected} ${SEC_SERVICE}
    !insertmacro RunAsAdministrator "$EXEPATH" "/S /ELEVATED=install"
    !insertmacro StopUnlessDone
    ${If} $R0 = ${NO_SERVICE}
    ${AndIf} $IsUpdate = 0
      MessageBox MB_OK|MB_ICONEXCLAMATION "$(NoService)" /SD IDOK
    ${EndIf}
    StrCpy $AppFolder "${PROTECTED}"
    Delete "$INSTDIR\${EXE}"
    Delete "$INSTDIR\WinSparkle.dll"
    !insertmacro MoveLoginStartup "$INSTDIR" "${PROTECTED}"
  ${ElseIf} $AppFolder != $INSTDIR
    !insertmacro RunAsAdministrator "$EXEPATH" "/S /ELEVATED=remove"
    !insertmacro StopUnlessDone
    StrCpy $AppFolder $INSTDIR
    !insertmacro MoveLoginStartup "${PROTECTED}" "$INSTDIR"
  ${EndIf}
!endif
  SetOutPath "$INSTDIR"
!ifdef MCP
  !insertmacro MoveMcpAway
  File "${FILES}/${MCP}"
!endif
  ${If} $AppFolder == $INSTDIR
    File "${FILES}/${EXE}"
    File "${FILES}/WinSparkle.dll"
  ${EndIf}
  File "/oname=LICENSE.txt" "${ROOT}/LICENSE"
  File "${ROOT}/THIRD_PARTY_NOTICES.md"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  ; An update leaves the Start menu as the user has it.
  ${If} $IsUpdate = 0
    CreateShortcut "$SMPROGRAMS\${NAME}.lnk" "$AppFolder\${EXE}"
  ${EndIf}

  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$AppFolder\${EXE}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "DeskMelt"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $R5 $R6 $R7
!ifdef SERVICE
  ${If} $AppFolder != $INSTDIR
    ${GetSize} "$PROGRAMFILES64\DeskMelt" "/S=0K" $R4 $R6 $R7
    IntOp $R5 $R5 + $R4
  ${EndIf}
!endif
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" $R5

  ${If} $IsUpdate = 1
    Exec '"$AppFolder\${EXE}"'
  ${EndIf}
SectionEnd

; The settings, the saved servers and the pairing code stay.
Section "Uninstall"
  !insertmacro WaitForTheAppToEnd 4
!ifdef SERVICE
  ${If} $AppFolder != $INSTDIR
    ; The service removes itself and the server beside it (`install::uninstall`).
    !insertmacro RunAsAdministrator "${SERVICE_FOLDER}\${SERVICE}" "--uninstall-service"
    !insertmacro StopUnlessDone
  ${EndIf}
!endif
!ifdef MCP
  !insertmacro MoveMcpAway
  ; What the client registers for its notifications.
  DeleteRegKey HKCU "Software\Classes\AppUserModelId\DeskMelt.Client"
!else
  ; "Launch at login", unless it starts another copy.
  ReadRegStr $R0 HKCU "${RUN_KEY}" "${NAME}"
  ${If} $R0 == '"$AppFolder\${EXE}"'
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
