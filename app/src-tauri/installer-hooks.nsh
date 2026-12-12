; Installs, updates and removes the background service with the app.

!macro NSIS_HOOK_PREINSTALL
  ; Stop a running service so its program file can be replaced.
  IfFileExists "$INSTDIR\netmon-service.exe" 0 +2
    nsExec::Exec '"$INSTDIR\netmon-service.exe" stop'
!macroend

!macro NSIS_HOOK_POSTINSTALL
  nsExec::Exec '"$INSTDIR\netmon-service.exe" install'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  nsExec::Exec '"$INSTDIR\netmon-service.exe" uninstall'
  ; Remove auto-start for the current user.
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "TheNetMonitor"
!macroend
