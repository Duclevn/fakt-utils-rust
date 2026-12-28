Unicode true
RequestExecutionLevel user
ManifestDPIAware true
SetCompressor /SOLID lzma
AllowSkipFiles off

!include MUI2.nsh
!include Sections.nsh
!include x64.nsh
!include Win\WinDef.nsh
!include Win\COM.nsh
!include out\payload.nsh

; A test names others, so that it touches nothing of the user's.
!ifndef DIR
!define DIR "$LOCALAPPDATA\Fakt-utils"
!define ARP "Software\Microsoft\Windows\CurrentVersion\Uninstall\Fakt-utils"
!define MENUS "$SMPROGRAMS"
!define DESKS "$DESKTOP"
!define PINS "$APPDATA\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"
; The key of the current user that has the Path.
!define ENVKEY "Environment"
!endif
!define TAURIKEY "Software\Duc Le\Fakt-utils"
!define TAURI "fakt-utils-desktop.exe"
; The program up to R2.5.1-Alpha2.
!define FORMERLY "fakt-utils-editor.exe"
!define LNK "Fakt-utils.lnk"
; Where a link of another program, such as the Java app, has the name already.
!define OTHERLNK "Fakt-utils (Rust).lnk"

Name "Fakt-utils"
!ifdef CHECK_ONLY
OutFile "out\Rust-fakt-utils-R${VERSION}-windows-x64-CHECK-ONLY.exe"
!else
OutFile "out\Rust-fakt-utils-R${VERSION}-windows-x64-setup.exe"
!endif
InstallDir "${DIR}"
VIProductVersion "${VERSIONINFO}"
VIAddVersionKey "ProductName" "Fakt-utils"
VIAddVersionKey "CompanyName" "Fakt-utils"
VIAddVersionKey "LegalCopyright" "Copyright Le Minh Duc"
VIAddVersionKey "FileDescription" "Fakt-utils Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
!define MUI_ICON "assets\Fakt-utils.ico"
!define MUI_UNICON "assets\Fakt-utils.ico"
!insertmacro MUI_PAGE_LICENSE "assets\LICENSE"
!define MUI_COMPONENTSPAGE_NODESC
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!define MUI_WELCOMEFINISHPAGE_BITMAP "assets\setup-side.bmp"
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "Open Fakt-utils"
!define MUI_FINISHPAGE_RUN_FUNCTION OpenApp
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Var Previous
Var Target
Var Menu
Var Desk

; Read an existing current-user .lnk without following or running it.
!macro ReadTarget link
  StrCpy $Target ""
  ${If} ${FileExists} "${link}"
    !insertmacro ComHlpr_CreateInProcInstance ${CLSID_ShellLink} ${IID_IShellLink} r0 ""
    ${If} $0 P<> 0
      ${IUnknown::QueryInterface} $0 '("${IID_IPersistFile}",.r1).r3'
      ${If} $3 = 0
        Push "${link}"
        ${IPersistFile::Load} $1 '(s,${STGM_READ}).r3'
        ${If} $3 = 0
          ${IShellLink::GetPath} $0 '(.r2,${MAX_PATH},0,0).r3'
          ${If} $3 = 0
            StrCpy $Target $2
          ${EndIf}
        ${EndIf}
        ${IUnknown::Release} $1 ""
      ${EndIf}
      ${IUnknown::Release} $0 ""
    ${EndIf}
  ${EndIf}
!macroend

; Gives the link to write in `folder`, and in $Target where it leads if it is this app's already. One that
; leads nowhere is free to take: OneDrive brings the desktop of another computer, with its links.
!macro ChooseLink folder link
  StrCpy ${link} "${folder}\${LNK}"
  !insertmacro ReadTarget "${link}"
  ${If} $Target != ""
  ${AndIf} $Target != "$INSTDIR\${APP}"
  ${AndIf} $Target != "$INSTDIR\${TAURI}"
  ${AndIf} $Target != "$INSTDIR\${FORMERLY}"
    ${If} ${FileExists} "$Target"
      StrCpy ${link} "${folder}\${OTHERLNK}"
      !insertmacro ReadTarget "${link}"
    ${Else}
      StrCpy $Target ""
    ${EndIf}
  ${EndIf}
!macroend

!macro DeleteLink link
  !insertmacro ReadTarget "${link}"
  ${If} $Target == "$INSTDIR\${APP}"
    Delete "${link}"
  ${EndIf}
!macroend

; Never accept /D=, a registry path or an uninstaller's _?= as a destination.
!macro Context
  SetShellVarContext current
  SetRegView 64
  StrCpy $INSTDIR "${DIR}"
  ; The Java app's program has the name of this one. What tells it is the folder beside it.
  IfFileExists "$INSTDIR\javafx\*.*" conflict
  IfFileExists "$INSTDIR\Peppol-utils.exe" conflict
  ; Inno's data files distinguish it from NSIS, even with 8.3 aliases enabled.
  IfFileExists "$INSTDIR\unins*.dat" conflict
!macroend

; Refuse to proceed while the previous binary is in use.
!macro CheckClosed
  ${If} ${FileExists} "$INSTDIR\$Previous"
    ClearErrors
    FileOpen $0 "$INSTDIR\$Previous" a
    ${If} ${Errors}
      MessageBox MB_OK|MB_ICONSTOP "Close Fakt-utils and try again." /SD IDOK
      Abort
    ${EndIf}
    FileClose $0
  ${EndIf}
!macroend

Section "Fakt-utils" Main
  SectionIn RO
  ClearErrors
  SetOutPath "$INSTDIR"
  IfErrors failed
  SetOverwrite on
  !insertmacro InstallFiles
  WriteUninstaller "$INSTDIR\uninstall.exe"
  IfErrors failed

  WriteRegStr HKCU "${ARP}" "DisplayName" "Fakt-utils"
  WriteRegStr HKCU "${ARP}" "Publisher" "Fakt-utils"
  WriteRegStr HKCU "${ARP}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${ARP}" "DisplayIcon" "$INSTDIR\Fakt-utils.ico"
  WriteRegStr HKCU "${ARP}" "InstallLocation" '"$INSTDIR"'
  WriteRegStr HKCU "${ARP}" "MainBinaryName" "${APP}"
  WriteRegStr HKCU "${ARP}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${ARP}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${ARP}" "NoModify" 1
  WriteRegDWORD HKCU "${ARP}" "NoRepair" 1
  WriteRegDWORD HKCU "${ARP}" "EstimatedSize" ${SIZE_KB}
  CreateShortcut "$Menu" "$INSTDIR\${APP}" "" "$INSTDIR\Fakt-utils.ico"
  IfErrors failed

  ${If} $Previous == "${TAURI}"
    Delete "$INSTDIR\${TAURI}"
    DeleteRegValue HKCU "${TAURIKEY}" ""
    DeleteRegValue HKCU "${TAURIKEY}" "Installer Language"
    DeleteRegKey /ifempty HKCU "${TAURIKEY}"
    DeleteRegKey /ifempty HKCU "Software\Duc Le"
  ${EndIf}
  !insertmacro RemoveRetired
  ; A taskbar button of the program's former name would lead nowhere now.
  !insertmacro ReadTarget "${PINS}\${LNK}"
  ${If} $Target == "$INSTDIR\${FORMERLY}"
    CreateShortcut "${PINS}\${LNK}" "$INSTDIR\${APP}" "" "$INSTDIR\Fakt-utils.ico"
  ${EndIf}
  Goto done
failed:
  Abort "Could not install Fakt-utils."
done:
SectionEnd

; The folder goes into the Path. The app works without it, so a fault stops nothing.
Section "Command fakt-utils in the terminal" Command
SectionEnd

Section /o "Desktop shortcut" Desktop
  ClearErrors
  CreateShortcut "$Desk" "$INSTDIR\${APP}" "" "$INSTDIR\Fakt-utils.ico"
  ${If} ${Errors}
    Abort "Could not create the desktop shortcut."
  ${EndIf}
SectionEnd

Section -Finish
  ${If} ${SectionIsSelected} ${Command}
    nsExec::Exec '"$INSTDIR\fakt-utils.com" --add-to-path "${ENVKEY}"'
    WriteRegDWORD HKCU "${ARP}" "Command" 1
  ${Else}
    nsExec::Exec '"$INSTDIR\fakt-utils.com" --remove-from-path "${ENVKEY}"'
    WriteRegDWORD HKCU "${ARP}" "Command" 0
  ${EndIf}
  Pop $0
  ${If} $0 != 0
    DetailPrint "The Path could not be changed. The terminal finds fakt-utils only with its folder."
  ${EndIf}
  ${IfNot} ${SectionIsSelected} ${Desktop}
  ${AndIf} $Previous != ""
    !insertmacro ReadTarget "$Desk"
    ${If} $Target == "$INSTDIR\$Previous"
      Delete "$Desk"
    ${EndIf}
  ${EndIf}
SectionEnd

Function .onInit
  !ifdef CHECK_ONLY
    Abort "Compiler check only. Rebuild without the drive feature."
  !endif
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "Fakt-utils requires 64-bit Windows." /SD IDOK
    Abort
  ${EndIf}
  !insertmacro Context
  ReadRegStr $Previous HKCU "${ARP}" "MainBinaryName"
  ${If} $Previous == ""
    ReadRegStr $0 HKCU "${ARP}" "UninstallString"
    StrCmp $0 "" 0 conflict
  ${Else}
    ReadRegStr $0 HKCU "${ARP}" "InstallLocation"
    StrCmp $0 '"$INSTDIR"' 0 conflict
    ReadRegStr $0 HKCU "${ARP}" "UninstallString"
    StrCmp $0 '"$INSTDIR\uninstall.exe"' 0 conflict
    ${If} $Previous == "${TAURI}"
      ReadRegStr $0 HKCU "${ARP}" "Publisher"
      StrCmp $0 "Duc Le" 0 conflict
      ReadRegStr $0 HKCU "${TAURIKEY}" ""
      StrCmp $0 "$INSTDIR" 0 conflict
      IfFileExists "$INSTDIR\${TAURI}" 0 conflict
      IfFileExists "$INSTDIR\${APP}" conflict
    ${ElseIf} $Previous != "${APP}"
    ${AndIf} $Previous != "${FORMERLY}"
      Goto conflict
    ${Else}
      ReadRegStr $0 HKCU "${ARP}" "Publisher"
      StrCmp $0 "Fakt-utils" 0 conflict
    ${EndIf}
    !insertmacro CheckClosed
  ${EndIf}
  ; Who did not want the command does not get it with the next version.
  ClearErrors
  ReadRegDWORD $0 HKCU "${ARP}" "Command"
  ${IfNot} ${Errors}
  ${AndIf} $0 = 0
    !insertmacro UnselectSection ${Command}
  ${EndIf}
  !insertmacro ChooseLink "${MENUS}" $Menu
  !insertmacro ChooseLink "${DESKS}" $Desk
  ${If} $Target != ""
    !insertmacro SelectSection ${Desktop}
  ${EndIf}
  Return
conflict:
  MessageBox MB_OK|MB_ICONSTOP "Another version of Fakt-utils is installed in $INSTDIR, and setup cannot replace it. Uninstall Fakt-utils in Windows Settings > Apps, then run setup again." /SD IDOK
  Abort
FunctionEnd

; Not in the app's own folder: a program that runs in it keeps it from being removed.
Function OpenApp
  SetOutPath "$PROFILE"
  Exec '"$INSTDIR\${APP}"'
FunctionEnd

Function un.onInit
  !insertmacro Context
  ReadRegStr $Previous HKCU "${ARP}" "MainBinaryName"
  StrCmp $Previous "${APP}" 0 conflict
  ReadRegStr $0 HKCU "${ARP}" "InstallLocation"
  StrCmp $0 '"$INSTDIR"' 0 conflict
  ReadRegStr $0 HKCU "${ARP}" "UninstallString"
  StrCmp $0 '"$INSTDIR\uninstall.exe"' 0 conflict
  !insertmacro CheckClosed
  Return
conflict:
  MessageBox MB_OK|MB_ICONSTOP "Cannot verify this installation of Fakt-utils." /SD IDOK
  Abort
FunctionEnd

Section "Uninstall"
  !insertmacro DeleteLink "${MENUS}\${LNK}"
  !insertmacro DeleteLink "${MENUS}\${OTHERLNK}"
  !insertmacro DeleteLink "${DESKS}\${LNK}"
  !insertmacro DeleteLink "${DESKS}\${OTHERLNK}"
  nsExec::Exec '"$INSTDIR\fakt-utils.com" --remove-from-path "${ENVKEY}"'
  Pop $0
  ClearErrors
  !insertmacro RemoveFiles
  !insertmacro RemoveRetired
  ${If} ${Errors}
    Abort "Close Fakt-utils and retry uninstalling."
  ${EndIf}
  Delete "$INSTDIR\uninstall.exe"
  DeleteRegKey HKCU "${ARP}"
  RMDir "$INSTDIR"
SectionEnd
