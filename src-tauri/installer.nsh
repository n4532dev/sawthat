Var hadDesktopShortcut
Var programsCheckbox

!macro NSIS_HOOK_PREINSTALL
  !insertmacro CheckIfAppIsRunning "$INSTDIR\ffmpeg.exe" "${PRODUCTNAME}"
  StrCpy $hadDesktopShortcut 0
  ${If} ${FileExists} "$DESKTOP\${PRODUCTNAME}.lnk"
    StrCpy $hadDesktopShortcut 1
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ${If} $hadDesktopShortcut = 0
    Delete "$DESKTOP\${PRODUCTNAME}.lnk"
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREFINISHPAGE
  !define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED
  !define MUI_PAGE_CUSTOMFUNCTION_SHOW showProgramsCheckbox
  !define MUI_PAGE_CUSTOMFUNCTION_LEAVE applyProgramsCheckbox

  Function showProgramsCheckbox
    ${NSD_CreateCheckbox} 120u 130u 195u 10u "Create programs shortcut"
    Pop $programsCheckbox
    SetCtlColors $programsCheckbox "" "${MUI_BGCOLOR}"
    ${NSD_Check} $programsCheckbox
  FunctionEnd

  Function applyProgramsCheckbox
    ${NSD_GetState} $programsCheckbox $0
    ${If} $0 <> ${BST_CHECKED}
      Delete "$SMPROGRAMS\${PRODUCTNAME}.lnk"
    ${EndIf}
  FunctionEnd
!macroend
