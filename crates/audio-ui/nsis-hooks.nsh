!macro NSIS_HOOK_PREINSTALL
  nsExec::ExecToStack 'taskkill /F /IM WinSoundDeck.exe /T'
  Pop $0
  Pop $1
  nsExec::ExecToStack 'taskkill /F /IM winsounddeck-daemon.exe /T'
  Pop $0
  Pop $1
  nsExec::ExecToStack 'taskkill /F /IM winsounddeck-cli.exe /T'
  Pop $0
  Pop $1
  nsExec::ExecToStack 'taskkill /F /IM winsounddeck-uri.exe /T'
  Pop $0
  Pop $1
  nsExec::ExecToStack 'taskkill /F /IM audio-ui.exe /T'
  Pop $0
  Pop $1
  nsExec::ExecToStack 'taskkill /F /IM audio-daemon.exe /T'
  Pop $0
  Pop $1
!macroend

!macro NSIS_HOOK_POSTINSTALL
  nsExec::ExecToStack '"$INSTDIR\winsounddeck-cli.exe" uri register'
  Pop $0
  Pop $1
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  nsExec::ExecToStack 'taskkill /F /IM WinSoundDeck.exe /T'
  Pop $0
  Pop $1
  nsExec::ExecToStack 'taskkill /F /IM winsounddeck-daemon.exe /T'
  Pop $0
  Pop $1
  nsExec::ExecToStack 'taskkill /F /IM winsounddeck-cli.exe /T'
  Pop $0
  Pop $1
  nsExec::ExecToStack 'taskkill /F /IM winsounddeck-uri.exe /T'
  Pop $0
  Pop $1
  DeleteRegKey HKCU "Software\Classes\winsounddeck"
!macroend
