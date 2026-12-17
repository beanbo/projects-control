; Lifecycle hooks for Projects control NSIS installer (Tauri v2).
; On full uninstall ($UpdateMode <> 1): remove Task Scheduler autostart task,
; Release-profile HKCU AUMID/CLSID keys, and Start-menu shortcut.
; User data in %APPDATA%\ProjectsControl is intentionally preserved.

!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    DetailPrint "Removing ProjectsControl scheduled task..."
    nsExec::ExecToStack 'schtasks /Delete /TN "ProjectsControl" /F'
    Pop $0
    Pop $1

    DetailPrint "Removing HKCU toast activator and AUMID registry entries..."
    DeleteRegKey HKCU "Software\Classes\AppUserModelId\ru.projectscontrol.desktop"
    DeleteRegKey HKCU "Software\Classes\CLSID\{7B1F2C4A-3D5E-4F60-9A7B-1C2D3E4F5A61}"

    DetailPrint "Removing Start-menu shortcut..."
    Delete "$SMPROGRAMS\Projects control.lnk"
  ${Else}
    DetailPrint "Update mode: keeping scheduled task and user settings."
  ${EndIf}
!macroend
