; Instalador de Kompas para Windows, hecho con NSIS 3.
;
; Uso, desde la carpeta del repositorio:
;   makensis -INPUTCHARSET UTF8 -DVERSION=1.0 -DEXE=ruta\kompas.exe -DSALIDA=ruta\instalador.exe instalador/kompas.nsi
;
; Instala solo para el usuario que lo abre, así que no pide permisos de administrador.

Unicode true
Target amd64-unicode
SetCompressor /SOLID lzma
RequestExecutionLevel user
ManifestDPIAware true

!include MUI2.nsh
!include FileFunc.nsh
!include LogicLib.nsh
!include WinVer.nsh

!define CLAVE "Software\Microsoft\Windows\CurrentVersion\Uninstall\Kompas"

Name "Kompas"
OutFile "${SALIDA}"
BrandingText "Kompas ${VERSION}"
; No puede ser $LOCALAPPDATA\Kompas: ahí guarda Kompas los stems.
InstallDir "$LOCALAPPDATA\Programs\Kompas"
InstallDirRegKey HKCU "${CLAVE}" "InstallLocation"

VIProductVersion "${VERSION}.0.0"
VIAddVersionKey "ProductName" "Kompas"
VIAddVersionKey "FileDescription" "Instalador de Kompas"
VIAddVersionKey "CompanyName" "Aleix"
VIAddVersionKey "LegalCopyright" "Aleix"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"

!define MUI_ICON "kompas.ico"
!define MUI_UNICON "kompas.ico"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_RIGHT
!define MUI_HEADERIMAGE_BITMAP "cabecera.bmp"
!define MUI_HEADERIMAGE_UNBITMAP "cabecera.bmp"
!define MUI_WELCOMEFINISHPAGE_BITMAP "lateral.bmp"
!define MUI_WELCOMEFINISHPAGE_BITMAP_STRETCH AspectFitHeight
!define MUI_ABORTWARNING

!define MUI_WELCOMEPAGE_TITLE "Instalar Kompas ${VERSION}"
!define MUI_WELCOMEPAGE_TEXT "Kompas se instala solo para tu usuario y no necesita permisos de administrador.$\r$\n$\r$\nSi ya tenías una versión anterior, se cambia por esta. Tus listas, ajustes y remezclas se conservan.$\r$\n$\r$\nPulsa Siguiente para continuar."
!insertmacro MUI_PAGE_WELCOME
!define MUI_PAGE_HEADER_TEXT "Carpeta"
!define MUI_PAGE_HEADER_SUBTEXT "Elige dónde instalar Kompas."
!define MUI_DIRECTORYPAGE_TEXT_TOP "Puedes dejar la carpeta que viene puesta o pulsar Examinar para elegir otra."
!define MUI_DIRECTORYPAGE_TEXT_DESTINATION "Carpeta"
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE ComprobarCarpeta
!insertmacro MUI_PAGE_DIRECTORY
!define MUI_PAGE_HEADER_TEXT "Accesos directos"
!define MUI_PAGE_HEADER_SUBTEXT "Elige qué quieres además del programa."
!define MUI_COMPONENTSPAGE_NODESC
!define MUI_COMPONENTSPAGE_TEXT_TOP "En el menú Inicio se crea siempre. Desmarca el del escritorio si no lo quieres."
!define MUI_COMPONENTSPAGE_TEXT_COMPLIST "Se va a instalar:"
!insertmacro MUI_PAGE_COMPONENTS
!define MUI_PAGE_HEADER_TEXT "Instalando"
!define MUI_PAGE_HEADER_SUBTEXT "Tarda unos segundos."
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_TITLE "Kompas está instalado"
!define MUI_FINISHPAGE_TEXT "Lo tienes en el menú Inicio. Para quitarlo, ve a Configuración, Aplicaciones, Aplicaciones instaladas."
!define MUI_FINISHPAGE_RUN "$INSTDIR\kompas.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Abrir Kompas"
!define MUI_FINISHPAGE_SHOWREADME "$INSTDIR\LEEME.txt"
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Leer los primeros pasos"
!define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED
!insertmacro MUI_PAGE_FINISH

!define MUI_PAGE_HEADER_TEXT "Desinstalar Kompas"
!define MUI_PAGE_HEADER_SUBTEXT "En el paso siguiente eliges qué se borra."
!define MUI_UNCONFIRMPAGE_TEXT_TOP "Se va a quitar Kompas de esta carpeta."
!insertmacro MUI_UNPAGE_CONFIRM
!define MUI_PAGE_HEADER_TEXT "Qué borrar"
!define MUI_PAGE_HEADER_SUBTEXT "Tu música, tus grabaciones y tus remezclas no se tocan."
!define MUI_COMPONENTSPAGE_TEXT_TOP "Marca la segunda casilla solo si también quieres borrar lo que has guardado en Kompas. No se puede recuperar."
!define MUI_COMPONENTSPAGE_TEXT_COMPLIST "Se va a borrar:"
!insertmacro MUI_UNPAGE_COMPONENTS
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "Spanish"

; Espera a que Kompas esté cerrado: Windows no deja cambiar un programa abierto.
!macro EsperarCierre prefijo
Function ${prefijo}EsperarCierre
  ${DoWhile} ${FileExists} "$INSTDIR\kompas.exe"
    ClearErrors
    FileOpen $0 "$INSTDIR\kompas.exe" a
    ${IfNot} ${Errors}
      FileClose $0
      ${ExitDo}
    ${EndIf}
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Kompas está abierto. Ciérralo y pulsa Reintentar." /SD IDCANCEL IDRETRY +2
    Abort "Kompas sigue abierto."
  ${Loop}
FunctionEnd
!macroend
!insertmacro EsperarCierre ""
!insertmacro EsperarCierre "un."

Function .onInit
  ${IfNot} ${AtLeastWin10}
    MessageBox MB_OK|MB_ICONSTOP "Kompas necesita Windows 10 u 11." /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

Function ComprobarCarpeta
  ClearErrors
  CreateDirectory "$INSTDIR"
  FileOpen $0 "$INSTDIR\prueba.tmp" w
  ${If} ${Errors}
    MessageBox MB_OK|MB_ICONEXCLAMATION "No se puede escribir en esa carpeta. Elige otra, por ejemplo la que venía puesta."
    Abort
  ${EndIf}
  FileClose $0
  Delete "$INSTDIR\prueba.tmp"
  ; Si al final no se instala, no queda una carpeta vacía.
  RMDir "$INSTDIR"
FunctionEnd

Section "Kompas" Programa
  SectionIn RO
  Call EsperarCierre
  SetOutPath "$INSTDIR"
  File "/oname=kompas.exe" "${EXE}"
  File "LEEME.txt"
  File "..\LICENCIAS-TERCEROS.txt"
  WriteUninstaller "$INSTDIR\desinstalar.exe"
  CreateShortcut "$SMPROGRAMS\Kompas.lnk" "$INSTDIR\kompas.exe"

  WriteRegStr HKCU "${CLAVE}" "DisplayName" "Kompas"
  WriteRegStr HKCU "${CLAVE}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${CLAVE}" "DisplayIcon" "$INSTDIR\kompas.exe"
  WriteRegStr HKCU "${CLAVE}" "Publisher" "Aleix"
  WriteRegStr HKCU "${CLAVE}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${CLAVE}" "UninstallString" '"$INSTDIR\desinstalar.exe"'
  WriteRegStr HKCU "${CLAVE}" "QuietUninstallString" '"$INSTDIR\desinstalar.exe" /S'
  WriteRegDWORD HKCU "${CLAVE}" "NoModify" 1
  WriteRegDWORD HKCU "${CLAVE}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/M=kompas.exe /S=0K /G=0" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${CLAVE}" "EstimatedSize" "$0"
SectionEnd

Section "Acceso directo en el escritorio" Escritorio
  CreateShortcut "$DESKTOP\Kompas.lnk" "$INSTDIR\kompas.exe"
SectionEnd

Section "un.Kompas"
  SectionIn RO
  Call un.EsperarCierre
  Delete "$SMPROGRAMS\Kompas.lnk"
  Delete "$DESKTOP\Kompas.lnk"
  Delete "$INSTDIR\kompas.exe"
  Delete "$INSTDIR\LEEME.txt"
  Delete "$INSTDIR\LICENCIAS-TERCEROS.txt"
  Delete "$INSTDIR\desinstalar.exe"
  ; Solo se borra si queda vacía: en ella puede haber cosas que no son de Kompas.
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${CLAVE}"
SectionEnd

; Sin marcar, porque las listas no se pueden recuperar. Las grabaciones y las remezclas
; están en la carpeta Música y se quedan.
Section /o "un.Mis listas, ajustes y stems"
  RMDir /r "$APPDATA\kompas"
  RMDir /r "$LOCALAPPDATA\kompas\stems"
  RMDir "$LOCALAPPDATA\kompas"
SectionEnd
