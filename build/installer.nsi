; Captura native installer (NSIS, per-user, no admin). Build:
;   makensis /DVERSION=2.1.0-beta.1 /DEXE=C:\cap-target\release\captura.exe build\installer.nsi
; Installs next to / over the earlier Tauri version (same folder, same uninstall entry).
!include "MUI2.nsh"
!include "x64.nsh"

Name "Captura"
OutFile "Captura_${VERSION}_x64-setup.exe"
Unicode true
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Captura"
InstallDirRegKey HKCU "Software\Captura" ""
!define UNKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Captura"
!define MUI_ICON "..\src-tauri\icons\icon.ico"
!define MUI_UNICON "..\src-tauri\icons\icon.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\Captura.exe"

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Russian"
!insertmacro MUI_LANGUAGE "Spanish"
!insertmacro MUI_LANGUAGE "French"
!insertmacro MUI_LANGUAGE "SimpChinese"

; Offer Captura in Explorer's "Open with" list without taking over the default app.
!macro assoc EXT
  WriteRegStr HKCU "Software\Classes\.${EXT}\OpenWithProgids" "Captura.Image" ""
  WriteRegStr HKCU "Software\Classes\Applications\Captura.exe\SupportedTypes" ".${EXT}" ""
!macroend
!macro unassoc EXT
  DeleteRegValue HKCU "Software\Classes\.${EXT}\OpenWithProgids" "Captura.Image"
!macroend

Section "Captura"
  SetOutPath "$INSTDIR"
  ; a running copy would block the overwrite
  nsExec::Exec 'taskkill /F /IM Captura.exe'
  Sleep 500
  File "/oname=Captura.exe" "${EXE}"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Captura.lnk" "$INSTDIR\Captura.exe"
  WriteRegStr HKCU "Software\Captura" "" "$INSTDIR"
  WriteRegStr HKCU "${UNKEY}" "DisplayName" "Captura"
  WriteRegStr HKCU "${UNKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNKEY}" "Publisher" "Captura"
  WriteRegStr HKCU "${UNKEY}" "DisplayIcon" "$INSTDIR\Captura.exe"
  WriteRegStr HKCU "${UNKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNKEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${UNKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNKEY}" "NoRepair" 1
  WriteRegStr HKCU "Software\Classes\Captura.Image" "" "Captura image"
  WriteRegStr HKCU "Software\Classes\Captura.Image" "FriendlyTypeName" "Captura image"
  WriteRegStr HKCU "Software\Classes\Captura.Image\DefaultIcon" "" "$INSTDIR\Captura.exe,0"
  WriteRegStr HKCU "Software\Classes\Captura.Image\shell\open" "FriendlyAppName" "Captura"
  WriteRegStr HKCU "Software\Classes\Captura.Image\shell\open\command" "" '"$INSTDIR\Captura.exe" "%1"'
  WriteRegStr HKCU "Software\Classes\Applications\Captura.exe" "FriendlyAppName" "Captura"
  WriteRegStr HKCU "Software\Classes\Applications\Captura.exe\shell\open\command" "" '"$INSTDIR\Captura.exe" "%1"'
  !insertmacro assoc "jpg"
  !insertmacro assoc "jpeg"
  !insertmacro assoc "jfif"
  !insertmacro assoc "png"
  !insertmacro assoc "webp"
  !insertmacro assoc "gif"
  !insertmacro assoc "bmp"
  !insertmacro assoc "avif"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
SectionEnd

Section "Uninstall"
  nsExec::Exec 'taskkill /F /IM Captura.exe'
  Sleep 500
  !insertmacro unassoc "jpg"
  !insertmacro unassoc "jpeg"
  !insertmacro unassoc "jfif"
  !insertmacro unassoc "png"
  !insertmacro unassoc "webp"
  !insertmacro unassoc "gif"
  !insertmacro unassoc "bmp"
  !insertmacro unassoc "avif"
  DeleteRegKey HKCU "Software\Classes\Captura.Image"
  DeleteRegKey HKCU "Software\Classes\Applications\Captura.exe"
  ; remove the "Start with Windows" entry if it was turned on
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Captura"
  DeleteRegKey HKCU "${UNKEY}"
  DeleteRegKey HKCU "Software\Captura"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
  Delete "$SMPROGRAMS\Captura.lnk"
  Delete "$INSTDIR\Captura.exe"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
