; Retoques al instalador de Tauri (lo incluye al principio de su plantilla).
;
; Tauri instala en %LOCALAPPDATA%\YAPTracker, que es justo donde el programa guarda la
; base de datos (`data_dir` en main.rs). El programa va a %LOCALAPPDATA%\Programs\YAPTracker.

!macro YAP_INSTALL_DIR
  ${If} $INSTDIR == "$LOCALAPPDATA\YAPTracker"
    StrCpy $INSTDIR "$LOCALAPPDATA\Programs\YAPTracker"
  ${EndIf}
!macroend

; Al abrir la ventana, para que la página de la carpeta ya enseñe la buena.
!define MUI_CUSTOMFUNCTION_GUIINIT YapGuiInit
Function YapGuiInit
  !insertmacro YAP_INSTALL_DIR
FunctionEnd

; Y antes de copiar nada, para la instalación silenciosa (sin ventana).
!macro NSIS_HOOK_PREINSTALL
  !insertmacro YAP_INSTALL_DIR
  SetOutPath $INSTDIR
!macroend

; La casilla «eliminar los datos» de la desinstalación borra también la base de manos. Sin
; marcarla (o al actualizar), la base se queda donde estaba.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    RmDir /r "$LOCALAPPDATA\YAPTracker"
  ${EndIf}
!macroend
