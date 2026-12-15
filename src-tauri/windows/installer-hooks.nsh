!macro NSIS_HOOK_PREINSTALL
  SetRegView 64
  ReadRegStr $0 HKLM "SOFTWARE\GitForWindows" "InstallPath"
  StrCmp $0 "" 0 worki_git_found
  ReadRegStr $0 HKCU "Software\GitForWindows" "InstallPath"
  StrCmp $0 "" 0 worki_git_found
  MessageBox MB_YESNO|MB_ICONINFORMATION "worki runs agents through Git Bash, which comes with Git for Windows. Git for Windows is not installed.$\n$\nOpen its download page now? You can install it before or after worki." /SD IDNO IDNO worki_git_found
  ExecShell "open" "https://git-scm.com/download/win"
  worki_git_found:
  SetRegView lastused
!macroend
