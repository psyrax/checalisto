; Installer for clinic staff: one file, offline, in Spanish.
; The program goes to Program Files; the data lives in ProgramData and is never touched here.
Unicode true
!include MUI2.nsh
!include x64.nsh
!include WinVer.nsh
!include FileFunc.nsh
!include Sections.nsh

!define APP "Checalisto"
!define EXE "Checalisto.exe"
!define DATA "$APPDATA\Checalisto"
!define UNINST "Software\Microsoft\Windows\CurrentVersion\Uninstall\Checalisto"

Name "${APP}"
OutFile "..\dist\Instalar-Checalisto-${VERSION}.exe"
InstallDir "$PROGRAMFILES64\${APP}"
RequestExecutionLevel admin
SetCompressor /SOLID lzma
ManifestDPIAware true
BrandingText "${APP} ${VERSION}"
VIProductVersion "${NUMERIC}.0"
VIAddVersionKey "ProductName" "${APP}"
VIAddVersionKey "FileDescription" "Instalador de ${APP}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "GPL-3.0"

!define MUI_ICON "..\crates\app\assets\icon.ico"
!define MUI_UNICON "..\crates\app\assets\icon.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "art\welcome.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "art\welcome.bmp"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_RIGHT
!define MUI_HEADERIMAGE_BITMAP "art\header.bmp"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TEXT "Se va a instalar Checalisto, el checador de entrada y salida.$\r$\n$\r$\nNo necesita internet ni cuentas. Si ya lo tenías instalado, se actualiza y tus datos se conservan.$\r$\n$\r$\nEs software libre (GPL-3.0). Se entrega tal cual, sin garantía y sin soporte.$\r$\n$\r$\nToca Siguiente para continuar."
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "Abrir el checador ahora"
!define MUI_FINISHPAGE_RUN_FUNCTION OpenApp
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!define MUI_UNCONFIRMPAGE_TEXT_TOP "Se va a quitar el programa. Los registros de los empleados NO se borran: se quedan en C:\ProgramData\Checalisto."
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Spanish"

; /UPDATE: the app itself started this installer, stays open meanwhile, and reopens the new version.
Var Updating

; Through Explorer, so the app does not inherit the installer's administrator rights.
Function OpenApp
  Exec '"$WINDIR\explorer.exe" "$INSTDIR\${EXE}"'
FunctionEnd

; Windows refuses to write a running program, which is exactly what must be checked.
!macro WaitUntilClosed un
Function ${un}WaitUntilClosed
  again:
    IfFileExists "$INSTDIR\${EXE}" 0 closed
    ClearErrors
    FileOpen $0 "$INSTDIR\${EXE}" a
    IfErrors 0 free
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "El checador está abierto. Ciérralo y toca Reintentar." /SD IDCANCEL IDRETRY again
    SetErrorLevel 5
    Abort "El checador está abierto. No se cambió nada."
  free:
    FileClose $0
  closed:
FunctionEnd
!macroend
!insertmacro WaitUntilClosed ""
!insertmacro WaitUntilClosed "un."

Section "Programa" SecApp
  SectionIn RO
  ${If} $Updating == 0
    Call WaitUntilClosed
  ${EndIf}
  SetOutPath "$INSTDIR"
  ; Written next to the old one and swapped by renaming, which Windows allows even while it runs.
  ; A full disk or a power cut never leaves half a program.
  SetOverwrite try
  ClearErrors
  File "/oname=${EXE}.nuevo" "..\target\windows\x86_64-pc-windows-gnu\release\${EXE}"
  ${If} ${Errors}
    Delete "$INSTDIR\${EXE}.nuevo"
    SetErrorLevel 2
    Abort "No se pudo copiar el programa. Revisa que haya espacio en el disco."
  ${EndIf}
  Delete "$INSTDIR\${EXE}.viejo"
  ClearErrors
  ${If} ${FileExists} "$INSTDIR\${EXE}"
    Rename "$INSTDIR\${EXE}" "$INSTDIR\${EXE}.viejo"
  ${EndIf}
  ${IfNot} ${Errors}
    Rename "$INSTDIR\${EXE}.nuevo" "$INSTDIR\${EXE}"
    ${If} ${Errors}
      Rename "$INSTDIR\${EXE}.viejo" "$INSTDIR\${EXE}"
      SetErrors
    ${EndIf}
  ${EndIf}
  ${If} ${Errors}
    Delete "$INSTDIR\${EXE}.nuevo"
    SetErrorLevel 5
    Abort "No se pudo reemplazar el programa. No se cambió nada."
  ${EndIf}
  Delete /REBOOTOK "$INSTDIR\${EXE}.viejo"
  SetRebootFlag false
  SetOverwrite on
  File "..\target\Licencias.txt"
  WriteUninstaller "$INSTDIR\Desinstalar.exe"

  ; Everyone who uses this PC punches on the same data, so all users need to write there.
  CreateDirectory "${DATA}"
  nsExec::ExecToLog 'icacls "${DATA}" /grant "*S-1-5-32-545:(OI)(CI)M"'
  Pop $0
  StrCmp $0 "0" +2
    DetailPrint "Aviso: no se pudieron ajustar los permisos de la carpeta de datos ($0)."

  CreateShortcut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\${EXE}"

  WriteRegStr HKLM "${UNINST}" "DisplayName" "${APP}"
  WriteRegStr HKLM "${UNINST}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINST}" "DisplayIcon" "$INSTDIR\${EXE}"
  WriteRegStr HKLM "${UNINST}" "Publisher" "${APP}"
  WriteRegStr HKLM "${UNINST}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINST}" "UninstallString" '"$INSTDIR\Desinstalar.exe"'
  WriteRegStr HKLM "${UNINST}" "QuietUninstallString" '"$INSTDIR\Desinstalar.exe" /S'
  WriteRegDWORD HKLM "${UNINST}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINST}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKLM "${UNINST}" "EstimatedSize" $0
SectionEnd

Section "Icono en el escritorio" SecDesktop
  CreateShortcut "$DESKTOP\${APP}.lnk" "$INSTDIR\${EXE}"
SectionEnd

Section "Abrir al iniciar Windows" SecStartup
  CreateShortcut "$SMSTARTUP\${APP}.lnk" "$INSTDIR\${EXE}"
SectionEnd

; A failed write ends the install on the spot; do not leave half a program filling the disk.
Function .onInstFailed
  Delete "$INSTDIR\${EXE}.nuevo"
FunctionEnd

Function .onInit
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
    MessageBox MB_ICONSTOP "El checador necesita Windows 10 u 11 de 64 bits." /SD IDOK
    SetErrorLevel 3
    Abort
  ${EndIf}
  SetRegView 64
  SetShellVarContext all
  StrCpy $Updating 0
  ${GetParameters} $1
  ClearErrors
  ${GetOptions} $1 "/UPDATE" $2
  ${IfNot} ${Errors}
    StrCpy $Updating 1
  ${EndIf}
  ; An update keeps the shortcuts as they were left.
  ReadRegStr $0 HKLM "${UNINST}" "InstallLocation"
  ${If} $0 != ""
    StrCpy $INSTDIR $0
    ${IfNot} ${FileExists} "$DESKTOP\${APP}.lnk"
      !insertmacro UnselectSection ${SecDesktop}
    ${EndIf}
    ${IfNot} ${FileExists} "$SMSTARTUP\${APP}.lnk"
      !insertmacro UnselectSection ${SecStartup}
    ${EndIf}
  ${EndIf}
FunctionEnd

Function un.onInit
  SetRegView 64
  SetShellVarContext all
FunctionEnd

Section "Uninstall"
  Call un.WaitUntilClosed
  Delete "$SMPROGRAMS\${APP}.lnk"
  Delete "$DESKTOP\${APP}.lnk"
  Delete "$SMSTARTUP\${APP}.lnk"
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\${EXE}.viejo"
  Delete "$INSTDIR\Licencias.txt"
  Delete "$INSTDIR\Desinstalar.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKLM "${UNINST}"
  MessageBox MB_OK|MB_ICONINFORMATION "El programa se quitó. Los registros siguen en:$\r$\n${DATA}" /SD IDOK
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecApp} "El checador y su acceso en el menú Inicio."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "Un icono para abrirlo desde el escritorio."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecStartup} "El checador se abre solo al encender la computadora. Recomendado en recepción."
!insertmacro MUI_FUNCTION_DESCRIPTION_END
