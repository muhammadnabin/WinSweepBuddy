; Win Sweep Buddy installer hooks.
; Uninstall must not leave the autostart Run value (or a scheduled
; clean task) pointing at a deleted exe.
!macro NSIS_HOOK_POSTUNINSTALL
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "WinSweepBuddy"
  nsExec::ExecToLog 'schtasks /Delete /TN "WinSweepBuddy" /F'
!macroend
