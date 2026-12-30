; Bauen: makensis /DVERSION=0.17.0 installer.nsi, dazu bei Bedarf /DEXE=<Pfad zur Programmdatei>
Unicode true
!include MUI2.nsh
!ifndef EXE
  !define EXE "target\release\eve-handelstool.exe"
!endif
!ifndef VERSION
  !error "Bitte die Version angeben, zum Beispiel /DVERSION=0.17.0"
!endif
; Programmdatei, Ordner und Registrierung heißen weiter wie vor der Umbenennung, damit ein Update die alte Version ersetzt.
Name "Hamstero"
OutFile "Hamstero-Setup.exe"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\EVE-Handelstool"
SetCompressor /SOLID lzma
VIProductVersion "${VERSION}.0"
VIAddVersionKey /LANG=0 "ProductName" "Hamstero"
VIAddVersionKey /LANG=0 "FileDescription" "Hamstero Setup"
VIAddVersionKey /LANG=0 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "LegalCopyright" "EVE Online: (c) CCP hf."
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\EVE-Handelstool"
!define MUI_FINISHPAGE_RUN "$INSTDIR\eve-handelstool.exe"
!define MUI_FINISHPAGE_RUN_TEXT "$(START)"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
; Windows auf Deutsch zeigt Deutsch, jede andere Sprache Englisch
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "German"
LangString START ${LANG_ENGLISH} "Start Hamstero"
LangString START ${LANG_GERMAN} "Hamstero starten"
LangString WIPE ${LANG_ENGLISH} "Also delete your Client ID, login and saved data?"
LangString WIPE ${LANG_GERMAN} "Auch Client ID, Login und gespeicherte Daten löschen?"

Section
  nsExec::Exec 'taskkill /F /IM eve-handelstool.exe'
  Pop $0
  Sleep 500
  SetOutPath "$INSTDIR"
  File "/oname=eve-handelstool.exe" "${EXE}"
  WriteUninstaller "$INSTDIR\Deinstallieren.exe"
  Delete "$SMPROGRAMS\EVE-Handelstool.lnk"
  Delete "$DESKTOP\EVE-Handelstool.lnk"
  CreateShortcut "$SMPROGRAMS\Hamstero.lnk" "$INSTDIR\eve-handelstool.exe"
  CreateShortcut "$DESKTOP\Hamstero.lnk" "$INSTDIR\eve-handelstool.exe"
  WriteRegStr HKCU "${KEY}" "DisplayName" "Hamstero"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\eve-handelstool.exe"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Deinstallieren.exe"'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
SectionEnd

Section Uninstall
  nsExec::Exec 'taskkill /F /IM eve-handelstool.exe'
  Pop $0
  Sleep 500
  Delete "$INSTDIR\eve-handelstool.exe"
  Delete "$INSTDIR\Deinstallieren.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\EVE-Handelstool.lnk"
  Delete "$DESKTOP\EVE-Handelstool.lnk"
  Delete "$SMPROGRAMS\Hamstero.lnk"
  Delete "$DESKTOP\Hamstero.lnk"
  DeleteRegKey HKCU "${KEY}"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "EVE-Handelstool"
  MessageBox MB_YESNO|MB_DEFBUTTON2 "$(WIPE)" /SD IDNO IDNO fertig
  RMDir /r "$LOCALAPPDATA\eve-handelstool"
  fertig:
SectionEnd
