; Instalador de Kompas para Windows, hecho con NSIS 3.
;
; Uso, desde la carpeta del repositorio:
;   makensis -INPUTCHARSET UTF8 -DVERSION=1.1 -DEXE=ruta\kompas.exe -DSALIDA=ruta\instalador.exe instalador/kompas.nsi
;
; Instala solo para el usuario que lo abre, así que no pide permisos de administrador.

Unicode true
; De 64 bits si se puede: el NSIS que se descarga para Windows solo trae el de 32, que vale igual.
!if /FileExists "${NSISDIR}/Stubs/zlib-amd64-unicode"
  Target amd64-unicode
!endif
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
VIAddVersionKey /LANG=0 "ProductName" "Kompas"
VIAddVersionKey /LANG=0 "FileDescription" "Instalador de Kompas"
VIAddVersionKey /LANG=0 "CompanyName" "Aleix"
VIAddVersionKey /LANG=0 "LegalCopyright" "Aleix"
VIAddVersionKey /LANG=0 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "ProductVersion" "${VERSION}"

!define MUI_ICON "kompas.ico"
!define MUI_UNICON "kompas.ico"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_RIGHT
!define MUI_HEADERIMAGE_BITMAP "cabecera.bmp"
!define MUI_HEADERIMAGE_UNBITMAP "cabecera.bmp"
!define MUI_WELCOMEFINISHPAGE_BITMAP "lateral.bmp"
!define MUI_WELCOMEFINISHPAGE_BITMAP_STRETCH AspectFitHeight
!define MUI_ABORTWARNING

!define MUI_WELCOMEPAGE_TITLE "$(BIENVENIDA)"
!define MUI_WELCOMEPAGE_TEXT "$(BIENVENIDA_TEXTO)"
!insertmacro MUI_PAGE_WELCOME
!define MUI_PAGE_HEADER_TEXT "$(CARPETA)"
!define MUI_PAGE_HEADER_SUBTEXT "$(CARPETA_AYUDA)"
!define MUI_DIRECTORYPAGE_TEXT_TOP "$(CARPETA_TEXTO)"
!define MUI_DIRECTORYPAGE_TEXT_DESTINATION "$(CARPETA)"
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE ComprobarCarpeta
!insertmacro MUI_PAGE_DIRECTORY
!define MUI_PAGE_HEADER_TEXT "$(ACCESOS)"
!define MUI_PAGE_HEADER_SUBTEXT "$(ACCESOS_AYUDA)"
!define MUI_COMPONENTSPAGE_NODESC
!define MUI_COMPONENTSPAGE_TEXT_TOP "$(ACCESOS_TEXTO)"
!define MUI_COMPONENTSPAGE_TEXT_COMPLIST "$(SE_INSTALA)"
!insertmacro MUI_PAGE_COMPONENTS
!define MUI_PAGE_HEADER_TEXT "$(INSTALANDO)"
!define MUI_PAGE_HEADER_SUBTEXT "$(INSTALANDO_AYUDA)"
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_TITLE "$(LISTO)"
!define MUI_FINISHPAGE_TEXT "$(LISTO_TEXTO)"
!define MUI_FINISHPAGE_RUN "$INSTDIR\kompas.exe"
!define MUI_FINISHPAGE_RUN_TEXT "$(ABRIR)"
!define MUI_FINISHPAGE_SHOWREADME "$INSTDIR\$(LEEME)"
!define MUI_FINISHPAGE_SHOWREADME_TEXT "$(LEER)"
!define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED
!insertmacro MUI_PAGE_FINISH

!define MUI_PAGE_HEADER_TEXT "$(QUITAR)"
!define MUI_PAGE_HEADER_SUBTEXT "$(QUITAR_AYUDA)"
!define MUI_UNCONFIRMPAGE_TEXT_TOP "$(QUITAR_TEXTO)"
!insertmacro MUI_UNPAGE_CONFIRM
!define MUI_PAGE_HEADER_TEXT "$(BORRAR)"
!define MUI_PAGE_HEADER_SUBTEXT "$(BORRAR_AYUDA)"
!define MUI_COMPONENTSPAGE_TEXT_TOP "$(BORRAR_TEXTO)"
!define MUI_COMPONENTSPAGE_TEXT_COMPLIST "$(SE_BORRA)"
!insertmacro MUI_UNPAGE_COMPONENTS
!insertmacro MUI_UNPAGE_INSTFILES

; El primero es el que se usa si Windows está en un idioma que no es ninguno de los dos.
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Spanish"

LangString BIENVENIDA ${LANG_SPANISH} "Instalar Kompas ${VERSION}"
LangString BIENVENIDA ${LANG_ENGLISH} "Install Kompas ${VERSION}"
LangString BIENVENIDA_TEXTO ${LANG_SPANISH} "Kompas se instala solo para tu usuario y no necesita permisos de administrador.$\r$\n$\r$\nSi ya tenías una versión anterior, se cambia por esta. Tus listas, ajustes y remezclas se conservan.$\r$\n$\r$\nPulsa Siguiente para continuar."
LangString BIENVENIDA_TEXTO ${LANG_ENGLISH} "Kompas is installed only for your user and doesn't need administrator rights.$\r$\n$\r$\nIf you already had an earlier version, this one replaces it. Your playlists, settings and remixes are kept.$\r$\n$\r$\nPress Next to continue."
LangString CARPETA_AYUDA ${LANG_SPANISH} "Elige dónde instalar Kompas."
LangString CARPETA_AYUDA ${LANG_ENGLISH} "Choose where to install Kompas."
LangString CARPETA_TEXTO ${LANG_SPANISH} "Puedes dejar la carpeta que viene puesta o pulsar Examinar para elegir otra."
LangString CARPETA_TEXTO ${LANG_ENGLISH} "You can keep the suggested folder or press Browse to choose another."
LangString CARPETA ${LANG_SPANISH} "Carpeta"
LangString CARPETA ${LANG_ENGLISH} "Folder"
LangString ACCESOS ${LANG_SPANISH} "Accesos directos"
LangString ACCESOS ${LANG_ENGLISH} "Shortcuts"
LangString ACCESOS_AYUDA ${LANG_SPANISH} "Elige qué quieres además del programa."
LangString ACCESOS_AYUDA ${LANG_ENGLISH} "Choose what you want besides the program."
LangString ACCESOS_TEXTO ${LANG_SPANISH} "En el menú Inicio se crea siempre. Desmarca el del escritorio si no lo quieres."
LangString ACCESOS_TEXTO ${LANG_ENGLISH} "One is always created in the Start menu. Untick the desktop one if you don't want it."
LangString SE_INSTALA ${LANG_SPANISH} "Se va a instalar:"
LangString SE_INSTALA ${LANG_ENGLISH} "To be installed:"
LangString INSTALANDO ${LANG_SPANISH} "Instalando"
LangString INSTALANDO ${LANG_ENGLISH} "Installing"
LangString INSTALANDO_AYUDA ${LANG_SPANISH} "Tarda unos segundos."
LangString INSTALANDO_AYUDA ${LANG_ENGLISH} "It takes a few seconds."
LangString LISTO ${LANG_SPANISH} "Kompas está instalado"
LangString LISTO ${LANG_ENGLISH} "Kompas is installed"
LangString LISTO_TEXTO ${LANG_SPANISH} "Lo tienes en el menú Inicio. Para quitarlo, ve a Configuración, Aplicaciones, Aplicaciones instaladas."
LangString LISTO_TEXTO ${LANG_ENGLISH} "You will find it in the Start menu. To remove it, go to Settings, Apps, Installed apps."
LangString ABRIR ${LANG_SPANISH} "Abrir Kompas"
LangString ABRIR ${LANG_ENGLISH} "Open Kompas"
LangString LEER ${LANG_SPANISH} "Leer los primeros pasos"
LangString LEER ${LANG_ENGLISH} "Read the first steps"
LangString QUITAR ${LANG_SPANISH} "Desinstalar Kompas"
LangString QUITAR ${LANG_ENGLISH} "Uninstall Kompas"
LangString QUITAR_AYUDA ${LANG_SPANISH} "En el paso siguiente eliges qué se borra."
LangString QUITAR_AYUDA ${LANG_ENGLISH} "In the next step you choose what is deleted."
LangString QUITAR_TEXTO ${LANG_SPANISH} "Se va a quitar Kompas de esta carpeta."
LangString QUITAR_TEXTO ${LANG_ENGLISH} "Kompas will be removed from this folder."
LangString BORRAR ${LANG_SPANISH} "Qué borrar"
LangString BORRAR ${LANG_ENGLISH} "What to delete"
LangString BORRAR_AYUDA ${LANG_SPANISH} "Tu música, tus grabaciones y tus remezclas no se tocan."
LangString BORRAR_AYUDA ${LANG_ENGLISH} "Your music, recordings and remixes are not touched."
LangString BORRAR_TEXTO ${LANG_SPANISH} "Marca la segunda casilla solo si también quieres borrar lo que has guardado en Kompas. No se puede recuperar."
LangString BORRAR_TEXTO ${LANG_ENGLISH} "Tick the second box only if you also want to delete what you have saved in Kompas. It can't be recovered."
LangString SE_BORRA ${LANG_SPANISH} "Se va a borrar:"
LangString SE_BORRA ${LANG_ENGLISH} "To be deleted:"
LangString ABIERTO ${LANG_SPANISH} "Kompas está abierto. Ciérralo y pulsa Reintentar."
LangString ABIERTO ${LANG_ENGLISH} "Kompas is open. Close it and press Retry."
LangString SIGUE_ABIERTO ${LANG_SPANISH} "Kompas sigue abierto."
LangString SIGUE_ABIERTO ${LANG_ENGLISH} "Kompas is still open."
LangString WINDOWS_10 ${LANG_SPANISH} "Kompas necesita Windows 10 u 11."
LangString WINDOWS_10 ${LANG_ENGLISH} "Kompas needs Windows 10 or 11."
LangString SIN_PERMISO ${LANG_SPANISH} "No se puede escribir en esa carpeta. Elige otra, por ejemplo la que venía puesta."
LangString SIN_PERMISO ${LANG_ENGLISH} "That folder can't be written to. Choose another, such as the suggested one."
LangString ESCRITORIO ${LANG_SPANISH} "Acceso directo en el escritorio"
LangString ESCRITORIO ${LANG_ENGLISH} "Desktop shortcut"
LangString MIS_COSAS ${LANG_SPANISH} "Mis listas, ajustes y stems"
LangString MIS_COSAS ${LANG_ENGLISH} "My playlists, settings and stems"
LangString LEEME ${LANG_SPANISH} "LEEME.txt"
LangString LEEME ${LANG_ENGLISH} "README.txt"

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
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(ABIERTO)" /SD IDCANCEL IDRETRY +2
    Abort "$(SIGUE_ABIERTO)"
  ${Loop}
FunctionEnd
!macroend
!insertmacro EsperarCierre ""
!insertmacro EsperarCierre "un."

; Quien tiene Windows en catalán, gallego o euskera también sabe español.
!macro ElegirIdioma
  System::Call 'kernel32::GetUserDefaultUILanguage() i .r0'
  IntOp $0 $0 & 0x3FF
  ${If} $0 = 0x03
  ${OrIf} $0 = 0x56
  ${OrIf} $0 = 0x2D
    StrCpy $LANGUAGE ${LANG_SPANISH}
  ${EndIf}
!macroend

Function un.onInit
  !insertmacro ElegirIdioma
FunctionEnd

Function .onInit
  !insertmacro ElegirIdioma
  ${IfNot} ${AtLeastWin10}
    MessageBox MB_OK|MB_ICONSTOP "$(WINDOWS_10)" /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

Function ComprobarCarpeta
  ClearErrors
  CreateDirectory "$INSTDIR"
  FileOpen $0 "$INSTDIR\prueba.tmp" w
  ${If} ${Errors}
    MessageBox MB_OK|MB_ICONEXCLAMATION "$(SIN_PERMISO)"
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
  File "README.txt"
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

Section "$(ESCRITORIO)" Escritorio
  CreateShortcut "$DESKTOP\Kompas.lnk" "$INSTDIR\kompas.exe"
SectionEnd

Section "un.Kompas"
  SectionIn RO
  Call un.EsperarCierre
  Delete "$SMPROGRAMS\Kompas.lnk"
  Delete "$DESKTOP\Kompas.lnk"
  Delete "$INSTDIR\kompas.exe"
  Delete "$INSTDIR\LEEME.txt"
  Delete "$INSTDIR\README.txt"
  Delete "$INSTDIR\LICENCIAS-TERCEROS.txt"
  Delete "$INSTDIR\desinstalar.exe"
  ; Solo se borra si queda vacía: en ella puede haber cosas que no son de Kompas.
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${CLAVE}"
SectionEnd

; Sin marcar, porque las listas no se pueden recuperar. Las grabaciones y las remezclas
; están en la carpeta Música y se quedan.
Section /o "un.$(MIS_COSAS)"
  RMDir /r "$APPDATA\kompas"
  RMDir /r "$LOCALAPPDATA\kompas\stems"
  RMDir "$LOCALAPPDATA\kompas"
SectionEnd
