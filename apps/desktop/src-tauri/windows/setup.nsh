!define MUI_WELCOMEPAGE_TITLE "Set up Pitwall ${VERSION}"
!define MUI_WELCOMEPAGE_TEXT "Install or repair the Pitwall research workstation for Windows.$\r$\n$\r$\nSetup checks for an existing installation and for Microsoft Edge WebView2. Upgrades keep your research, settings and backups.$\r$\n$\r$\nIf Pitwall is open, save your work and exit before continuing."
!define MUI_FINISHPAGE_TITLE "Pitwall is installed"
!define MUI_FINISHPAGE_TEXT "Open Pitwall when you are ready. You can repair or remove it later from Windows Settings > Apps > Installed apps."
!define MUI_UNCONFIRMPAGE_TITLE "Remove Pitwall"
!define MUI_UNCONFIRMPAGE_SUBTITLE "Keep your research for reinstalling, or choose full removal."
!define PITWALL_PURGE_SCRIPT "${__FILEDIR__}\purge-data.ps1"

!macro NSIS_HOOK_PREINSTALL
  DetailPrint "Preparing Pitwall ${VERSION}. Setup preserves your research and backups."
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    MessageBox MB_YESNO|MB_ICONEXCLAMATION|MB_DEFBUTTON2 "Permanently delete Pitwall's data and managed backups for this Windows account? This includes local research, settings, the signed-in browser profile, saved credentials and any local owner signing key.$\r$\n$\r$\nChoose No to return without removing anything." IDYES +2
    Abort
    !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
    InitPluginsDir
    File /oname=$PLUGINSDIR\purge-data.ps1 "${PITWALL_PURGE_SCRIPT}"
    DetailPrint "Removing Pitwall data and backups for the current Windows account."
    nsExec::ExecToStack '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\purge-data.ps1"'
    Pop $0
    Pop $1
    ${If} $0 != 0
      DetailPrint "$1"
      MessageBox MB_OK|MB_ICONSTOP "Pitwall could not finish removing local data.$\r$\n$\r$\n$1$\r$\nClose Pitwall and any file or backup tools using its folders, then try again."
      Abort
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Remove only old executables staged by Pitwall's local owner upgrade script.
  ${If} $UpdateMode <> 1
    Delete "$INSTDIR\${MAINBINARYNAME}.exe.backup-*"
    Delete "$INSTDIR\${MAINBINARYNAME}.exe.update-*"
    Delete "$INSTDIR\${MAINBINARYNAME}.previous-*.bak"
    RMDir "$INSTDIR"
  ${EndIf}
!macroend
