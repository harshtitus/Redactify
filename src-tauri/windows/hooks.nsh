; Redactify NSIS installer hooks (Tauri `bundle.windows.nsis.installerHooks`).
;
; Tauri's template sets MUI_FINISHPAGE_NOAUTOCLOSE, so after the files are
; copied the wizard stops on the "Installation Complete" log page and waits for
; Next. Asking for auto-close here moves a SUCCESSFUL install straight to the
; Finish page, where the user chooses "Run Redactify" and the desktop shortcut
; and then clicks Finish. NSIS does not auto-close after a failed or aborted
; install, so the log stays on screen when something went wrong.
!macro NSIS_HOOK_POSTINSTALL
  SetAutoClose true
!macroend
