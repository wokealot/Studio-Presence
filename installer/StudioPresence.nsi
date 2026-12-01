; StudioPresence per-user installer. No administrator rights are needed.
; Build: makensis /DVERSION=0.2.0 /DEXE=path\to\StudioPresence.exe /DSETTINGS=path\to\StudioPresenceSettings.exe /DPLUGIN=path\to\StudioPresence.rbxm /DOUT=out.exe StudioPresence.nsi

Unicode true
!include "MUI2.nsh"
!include "LogicLib.nsh"

!ifndef VERSION
  !define VERSION "0.0.0"
!endif
!ifndef EXE
  !define EXE "..\desktop\target\release\StudioPresence.exe"
!endif
!ifndef SETTINGS
  !define SETTINGS "..\desktop\target\release\StudioPresenceSettings.exe"
!endif
!ifndef PLUGIN
  !define PLUGIN "..\plugin\build\StudioPresence.rbxm"
!endif
!ifndef OUT
  !define OUT "StudioPresence-${VERSION}-setup.exe"
!endif

!define APP "StudioPresence"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP}"
!define RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"

Name "Studio Presence"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\${APP}"
InstallDirRegKey HKCU "Software\${APP}" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
BrandingText "Studio Presence ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${APP}"
VIAddVersionKey "FileDescription" "${APP} installer"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "MIT License"

!define MUI_ICON "..\desktop\assets\app.ico"
!define MUI_UNICON "..\desktop\assets\app.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP}.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Start Studio Presence now"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_COMPONENTS
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "${APP} (required)" SecApp
  SectionIn RO
  ; Stop running copies so the executables can be replaced.
  nsExec::Exec 'taskkill /IM "${APP}Settings.exe" /F'
  nsExec::Exec 'taskkill /IM "${APP}.exe" /F'
  SetOutPath "$INSTDIR"
  File "/oname=${APP}.exe" "${EXE}"
  File "/oname=${APP}Settings.exe" "${SETTINGS}"
  File "/oname=${APP}.rbxm" "${PLUGIN}"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Studio Presence.lnk" "$INSTDIR\${APP}.exe"
  WriteRegStr HKCU "Software\${APP}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "Studio Presence"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "${APP} contributors"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${APP}.exe"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Section "Roblox Studio plugin" SecPlugin
  IfSilent 0 install_plugin
  IfFileExists "$LOCALAPPDATA\Roblox\Plugins\${APP}.rbxm" install_plugin
  IfFileExists "$LOCALAPPDATA\Roblox\Plugins\${APP}.rbxmx" install_plugin done_plugin
install_plugin:
  ExecWait '"$INSTDIR\${APP}.exe" --install-plugin' $0
  ${If} $0 != 0
    DetailPrint "Could not install the Roblox Studio plugin."
    SetErrorLevel 1
  ${EndIf}
done_plugin:
SectionEnd

Section /o "Start with Windows" SecStartup
  WriteRegStr HKCU "${RUN_KEY}" "${APP}" '"$INSTDIR\${APP}.exe" --minimized'
SectionEnd

Section /o "Desktop shortcut" SecDesktop
  CreateShortcut "$DESKTOP\Studio Presence.lnk" "$INSTDIR\${APP}.exe"
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecApp} "The tray app that connects Roblox Studio to Discord, and its settings window."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecPlugin} "Installs the Studio plugin into your local Roblox plugins folder. Restart Studio afterwards."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecStartup} "Start minimized to the tray when you sign in to Windows."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "Adds a shortcut to your desktop."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "un.${APP}" UnSecApp
  SectionIn RO
  nsExec::Exec 'taskkill /IM "${APP}Settings.exe" /F'
  nsExec::Exec 'taskkill /IM "${APP}.exe" /F'
  Delete "$INSTDIR\${APP}.exe"
  Delete "$INSTDIR\${APP}Settings.exe"
  Delete "$INSTDIR\${APP}.rbxm"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Studio Presence.lnk"
  Delete "$DESKTOP\Studio Presence.lnk"
  Delete "$LOCALAPPDATA\Roblox\Plugins\${APP}.rbxm"
  Delete "$LOCALAPPDATA\Roblox\Plugins\${APP}.rbxmx"
  DeleteRegValue HKCU "${RUN_KEY}" "${APP}"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "Software\${APP}"
SectionEnd

Section /o "un.Settings and pairing" UnSecData
  RMDir /r "$APPDATA\${APP}"
  RMDir /r "$LOCALAPPDATA\${APP}"
SectionEnd

!insertmacro MUI_UNFUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${UnSecApp} "Removes the app, the Studio plugin, shortcuts and the startup entry."
  !insertmacro MUI_DESCRIPTION_TEXT ${UnSecData} "Also deletes your settings and pairing. Leave unticked to keep them for a reinstall."
!insertmacro MUI_UNFUNCTION_DESCRIPTION_END
