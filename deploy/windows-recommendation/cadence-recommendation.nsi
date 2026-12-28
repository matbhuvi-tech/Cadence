; Cadence Recommendation Engine (Windows) NSIS Installer Script
; Builds cadence-recommendation-setup.exe with bundled Python runtime + native tray launcher.

!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "Sections.nsh"
!include "LogicLib.nsh"
!include "StrFunc.nsh"
${StrStr}

!insertmacro GetParameters
!insertmacro GetOptions

!ifndef PRODUCT_VERSION
  !define PRODUCT_VERSION "0.1.0"
!endif
!ifndef STAGE_DIR
  !define STAGE_DIR "..\..\src-tauri\target\release\recommendation-stage"
!endif

!define MUI_ICON "..\..\src-tauri\icons\icon.ico"
!define MUI_UNICON "..\..\src-tauri\icons\icon.ico"
!define UNINSTALL_REG_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\CadenceRecommendationEngine"
!define MUI_COMPONENTSPAGE_SMALLDESC

Name "Cadence Recommendation Engine"
OutFile "..\..\src-tauri\target\release\bundle\nsis\cadence-recommendation-setup.exe"
InstallDir "$LOCALAPPDATA\Programs\CadenceRecommendation"
RequestExecutionLevel user

Var WasServiceInstalled

!macro StopExistingRecommendationProcesses
  DetailPrint "Ensuring existing Cadence Recommendation Engine processes have exited..."
  System::Call 'Kernel32::SetEnvironmentVariable(t "CADENCE_REC_STOP_DIR", t "$INSTDIR")'
  nsExec::ExecToLog 'powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "$$dir = [string]$$env:CADENCE_REC_STOP_DIR; if ($$dir) { $$dir = $$dir.TrimEnd([char]92) + [char]92 }; function Get-Targets { @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object { $$_.Name -ieq $\'cadence-recommendation.exe$\' -or ($$dir -and $$_.Name -ieq $\'python.exe$\' -and $$_.ExecutablePath -and $$_.ExecutablePath.StartsWith($$dir, [StringComparison]::OrdinalIgnoreCase)) }) }; $$deadline = (Get-Date).AddSeconds(5); while ((Get-Targets).Count -gt 0 -and (Get-Date) -lt $$deadline) { Start-Sleep -Milliseconds 200 }; $$rem = Get-Targets; if ($$rem.Count -gt 0) { $$rem | ForEach-Object { Stop-Process -Id $$_.ProcessId -Force -ErrorAction SilentlyContinue }; $$deadline = (Get-Date).AddSeconds(5); while ((Get-Targets).Count -gt 0 -and (Get-Date) -lt $$deadline) { Start-Sleep -Milliseconds 200 } }"'
  Pop $0
  System::Call 'Kernel32::SetEnvironmentVariable(t "CADENCE_REC_STOP_DIR", i 0)'
!macroend

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_TEXT "Cadence Recommendation Engine is installed and running in the system tray.$\r$\n$\r$\nYou can manage AI models, pairing details, and certificates anytime from 'Setup & AI Models' (http://127.0.0.1:8444/)."
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "Open Setup & AI Models Dashboard (http://127.0.0.1:8444/)"
!define MUI_FINISHPAGE_RUN_FUNCTION OpenSetupDashboard
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Section "Cadence Recommendation Engine (Core)" SecEngine
  SectionIn RO

  IfFileExists "$INSTDIR\cadence-recommendation.exe" 0 skip_pre_stop
    nsExec::ExecToLog '"$INSTDIR\cadence-recommendation.exe" --stop'
    Pop $0
  skip_pre_stop:

  ${If} $WasServiceInstalled == "1"
    DetailPrint "Stopping existing Cadence Recommendation Engine Windows Service..."
    IfFileExists "$INSTDIR\Configure-CadenceRecommendationHost.ps1" 0 legacy_svc_stop
      nsExec::ExecToLog 'powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\Configure-CadenceRecommendationHost.ps1" -EngineExe "$INSTDIR\cadence-recommendation.exe" -StopService'
      Pop $0
      Goto after_svc_stop
    legacy_svc_stop:
      nsExec::ExecToLog 'powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "Start-Process -FilePath sc.exe -ArgumentList ''stop CadenceRecommendationEngine'' -Verb RunAs -Wait"'
      Pop $0
    after_svc_stop:
  ${EndIf}

  !insertmacro StopExistingRecommendationProcesses

  SetOutPath "$INSTDIR"
  File /r "${STAGE_DIR}\*.*"

  CreateDirectory "$SMPROGRAMS\Cadence Recommendation Engine"
  CreateShortcut "$SMPROGRAMS\Cadence Recommendation Engine\Cadence Recommendation Engine.lnk" "$INSTDIR\cadence-recommendation.exe" "" "$INSTDIR\cadence-recommendation.ico" 0
  CreateShortcut "$SMPROGRAMS\Cadence Recommendation Engine\Setup & AI Models.lnk" "http://127.0.0.1:8444/" "" "$INSTDIR\cadence-recommendation.ico" 0
  CreateShortcut "$SMPROGRAMS\Cadence Recommendation Engine\Configure Windows Firewall (LAN Access).lnk" "powershell.exe" '-NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\Configure-CadenceRecommendationFirewall.ps1"' "$INSTDIR\cadence-recommendation.ico" 0
  CreateShortcut "$SMPROGRAMS\Cadence Recommendation Engine\Uninstall Cadence Recommendation Engine.lnk" "$INSTDIR\Uninstall.exe"

  WriteUninstaller "$INSTDIR\Uninstall.exe"

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegStr HKCU "${UNINSTALL_REG_KEY}" "DisplayName" "Cadence Recommendation Engine"
  WriteRegStr HKCU "${UNINSTALL_REG_KEY}" "DisplayVersion" "${PRODUCT_VERSION}"
  WriteRegStr HKCU "${UNINSTALL_REG_KEY}" "Publisher" "Cadence"
  WriteRegStr HKCU "${UNINSTALL_REG_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_REG_KEY}" "DisplayIcon" "$INSTDIR\cadence-recommendation.ico"
  WriteRegStr HKCU "${UNINSTALL_REG_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_REG_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegStr HKCU "${UNINSTALL_REG_KEY}" "URLInfoAbout" "https://github.com/matbhuvi-tech/Cadence"
  WriteRegDWORD HKCU "${UNINSTALL_REG_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_REG_KEY}" "NoRepair" 1
  WriteRegDWORD HKCU "${UNINSTALL_REG_KEY}" "EstimatedSize" $0
SectionEnd

SectionGroup /e "AI Capabilities (Guided Download)" SecGroupAI
  Section /o "Voice Search (Whisper large-v3 + CUDA, ~4.5 GB)" SecWhisper
  SectionEnd

  Section /o "Natural Language (Ollama + Qwen 7B, ~4.7 GB)" SecOllama
  SectionEnd

  Section /o "SearXNG soundtrack search (requires Docker Desktop)" SecSearch
  SectionEnd

  Section /o "Acoustic Similarity (MERT + CLAP, ~3.8 GB)" SecAcoustic
  SectionEnd

  Section /o "Vocal & Passage Analysis (Essentia via WSL2, ~1.2 GB)" SecEssentia
  SectionEnd
SectionGroupEnd

Section /o "Configure Windows Firewall for LAN Access (TCP 8443)" SecFirewall
SectionEnd

Section /o "Install as Windows Service (Headless)" SecService
SectionEnd

Section "-Finalize" SecFinalize
  ; Bootstrap config.json, TLS certificate, and ingest key before any selected AI packs run
  DetailPrint "Initializing Recommendation Engine configuration..."
  nsExec::ExecToLog '"$INSTDIR\cadence-recommendation.exe" --doctor --data-dir "$LOCALAPPDATA\CadenceRecommendation"'
  Pop $0

  ${If} ${SectionIsSelected} ${SecWhisper}
    DetailPrint "Installing Voice Search (Whisper large-v3 + CUDA)..."
    nsExec::ExecToLog '"$INSTDIR\runtime\python.exe" -u "$INSTDIR\app\addon_installer.py" --data-dir "$LOCALAPPDATA\CadenceRecommendation" --install whisper_cuda'
    Pop $0
    ${If} $0 != 0
      DetailPrint "Warning: Whisper large-v3 setup did not finish cleanly (exit $0). You can retry from Setup & AI Models at http://127.0.0.1:8444/."
    ${EndIf}
  ${EndIf}

  ${If} ${SectionIsSelected} ${SecSearch}
    nsExec::ExecToLog '"$INSTDIR\runtime\python.exe" -u "$INSTDIR\app\addon_installer.py" --data-dir "$LOCALAPPDATA\CadenceRecommendation" --install searxng'
    Pop $0
    ${If} $0 != 0
      DetailPrint "SearXNG unavailable. Start Docker Desktop and retry in Setup & AI Models."
    ${EndIf}
  ${EndIf}
  ${If} ${SectionIsSelected} ${SecOllama}
    DetailPrint "Installing Natural Language Understanding (Ollama + Qwen 7B)..."
    nsExec::ExecToLog '"$INSTDIR\runtime\python.exe" -u "$INSTDIR\app\addon_installer.py" --data-dir "$LOCALAPPDATA\CadenceRecommendation" --install ollama_qwen'
    Pop $0
    ${If} $0 != 0
      DetailPrint "Warning: Ollama + Qwen 7B setup did not finish cleanly (exit $0). You can retry from Setup & AI Models at http://127.0.0.1:8444/."
    ${EndIf}
  ${EndIf}

  ${If} ${SectionIsSelected} ${SecAcoustic}
    DetailPrint "Installing Acoustic Similarity Worker (MERT + CLAP)..."
    nsExec::ExecToLog '"$INSTDIR\runtime\python.exe" -u "$INSTDIR\app\addon_installer.py" --data-dir "$LOCALAPPDATA\CadenceRecommendation" --install acoustic_gpu'
    Pop $0
    ${If} $0 != 0
      DetailPrint "Warning: MERT + CLAP setup did not finish cleanly (exit $0). You can retry from Setup & AI Models at http://127.0.0.1:8444/."
    ${EndIf}
  ${EndIf}

  ${If} ${SectionIsSelected} ${SecEssentia}
    DetailPrint "Installing Vocal & Passage Analysis (Essentia via WSL2)..."
    nsExec::ExecToLog '"$INSTDIR\runtime\python.exe" -u "$INSTDIR\app\addon_installer.py" --data-dir "$LOCALAPPDATA\CadenceRecommendation" --install essentia_wsl'
    Pop $0
    ${If} $0 != 0
      DetailPrint "Warning: Essentia WSL2 setup did not finish cleanly (exit $0). You can retry from Setup & AI Models at http://127.0.0.1:8444/."
    ${EndIf}
  ${EndIf}

  StrCpy $0 ""
  StrCpy $1 "0"

  ${If} ${SectionIsSelected} ${SecService}
    StrCpy $0 "$0 -InstallService"
  ${ElseIf} $WasServiceInstalled == "1"
    StrCpy $0 "$0 -UninstallService"
  ${EndIf}
  ${If} ${SectionIsSelected} ${SecFirewall}
    StrCpy $0 "$0 -ConfigureFirewall"
  ${EndIf}

  ${If} $0 != ""
    DetailPrint "Configuring Windows host options (administrator permission may be requested once)..."
    nsExec::ExecToLog 'powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\Configure-CadenceRecommendationHost.ps1" -EngineExe "$INSTDIR\cadence-recommendation.exe" -DataDir "$LOCALAPPDATA\CadenceRecommendation"$0'
    Pop $2
    ${If} $2 == 0
      ${If} ${SectionIsSelected} ${SecService}
        StrCpy $1 "1"
      ${EndIf}
    ${ElseIf} $WasServiceInstalled == "1"
      nsExec::ExecToStack 'sc.exe query CadenceRecommendationEngine'
      Pop $3
      Pop $4
      ${If} $3 == 0
        StrCpy $1 "1"
      ${EndIf}
    ${EndIf}
  ${EndIf}

  ${If} $1 == "1"
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "CadenceRecommendationEngine"
  ${Else}
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "CadenceRecommendationEngine" '"$INSTDIR\cadence-recommendation.exe" --autostart'
    Exec '"$INSTDIR\cadence-recommendation.exe"'
  ${EndIf}
SectionEnd

Function .onInit
  StrCpy $WasServiceInstalled "0"

  nsExec::ExecToStack 'sc.exe query CadenceRecommendationEngine'
  Pop $0
  Pop $1
  ${If} $0 == 0
    StrCpy $WasServiceInstalled "1"
    !insertmacro SelectSection ${SecService}
  ${EndIf}

  ${If} ${FileExists} "$INSTDIR\runtime\python.exe"
    ${If} ${FileExists} "$INSTDIR\app\addon_installer.py"
      nsExec::ExecToStack '"$INSTDIR\runtime\python.exe" "$INSTDIR\app\addon_installer.py" --data-dir "$LOCALAPPDATA\CadenceRecommendation" --check-installed'
      Pop $R2
      Pop $R3
      ${If} $R2 == 0
        ${StrStr} $R4 $R3 "whisper_cuda=1"
        ${If} $R4 != ""
          SectionSetText ${SecWhisper} "Voice Search (Whisper large-v3 + CUDA) [Installed]"
        ${EndIf}
        ${StrStr} $R4 $R3 "ollama_qwen=1"
        ${If} $R4 != ""
          SectionSetText ${SecOllama} "Natural Language (Ollama + Qwen 7B) [Installed]"
        ${EndIf}
        ${StrStr} $R4 $R3 "searxng=1"
        ${If} $R4 != ""
          SectionSetText ${SecSearch} "SearXNG soundtrack search [Installed]"
        ${EndIf}
        ${StrStr} $R4 $R3 "acoustic_gpu=1"
        ${If} $R4 != ""
          SectionSetText ${SecAcoustic} "Acoustic Similarity (MERT + CLAP) [Installed]"
        ${EndIf}
        ${StrStr} $R4 $R3 "essentia_wsl=1"
        ${If} $R4 != ""
          SectionSetText ${SecEssentia} "Vocal & Passage Analysis (Essentia via WSL2) [Installed]"
        ${EndIf}
      ${EndIf}
    ${EndIf}
  ${EndIf}

  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/FIREWALL" $R1
  ${Unless} ${Errors}
    !insertmacro SelectSection ${SecFirewall}
  ${EndUnless}

  ClearErrors
  ${GetOptions} $R0 "/SERVICE" $R1
  ${Unless} ${Errors}
    !insertmacro SelectSection ${SecService}
  ${EndUnless}

  ClearErrors
  ${GetOptions} $R0 "/TRAY" $R1
  ${Unless} ${Errors}
    !insertmacro UnselectSection ${SecService}
  ${EndUnless}

  ClearErrors
  ${GetOptions} $R0 "/WHISPER" $R1
  ${Unless} ${Errors}
    !insertmacro SelectSection ${SecWhisper}
  ${EndUnless}

  ClearErrors
  ${GetOptions} $R0 "/SEARXNG" $R1
  ${IfNot} ${Errors}
    !insertmacro SelectSection ${SecSearch}
  ${EndIf}
  ClearErrors
  ${GetOptions} $R0 "/OLLAMA" $R1
  ${Unless} ${Errors}
    !insertmacro SelectSection ${SecOllama}
  ${EndUnless}

  ClearErrors
  ${GetOptions} $R0 "/ACOUSTIC" $R1
  ${Unless} ${Errors}
    !insertmacro SelectSection ${SecAcoustic}
  ${EndUnless}

  ClearErrors
  ${GetOptions} $R0 "/ESSENTIA" $R1
  ${Unless} ${Errors}
    !insertmacro SelectSection ${SecEssentia}
  ${EndUnless}
FunctionEnd

Function OpenSetupDashboard
  ExecShell "open" "http://127.0.0.1:8444/"
FunctionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecEngine} "Installs the Cadence Recommendation Engine with bundled Python runtime, local Setup UI (http://127.0.0.1:8444/), and system tray launcher."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecGroupAI} "Optional AI capability packs downloaded and configured during Windows Setup. You can also install or manage them later via http://127.0.0.1:8444/ (used on Windows, Linux, and macOS)."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecWhisper} "Installs faster-whisper + CUDA 12 wheels and reuses an existing HuggingFace Whisper large-v3 snapshot if present (~4.5 GB download otherwise)."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecSearch} "Installs a loopback-only Docker container. Sends album, song title and composer searches to external search engines for Wikipedia discovery."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecOllama} "Detects local Ollama (or launches the official Ollama Windows installer) and pulls qwen2.5:7b (~4.7 GB) for natural Tamil/English queries."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecAcoustic} "Installs PyTorch CUDA and caches MERT-v1-95M & LAION CLAP Music models (~3.8 GB) for automatic More-Like-This indexing."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecEssentia} "Sets up ~/.cadence-essentia inside WSL2 Ubuntu-24.04 with SHA-256-verified voice.pb (~1.2 GB). Requires WSL2 with Ubuntu-24.04."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecFirewall} "Adds a Windows Defender Firewall (Private network) allow rule for TCP 8443 so Desktop and Mobile remotes on your LAN can pair."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecService} "Registers and starts the Recommendation Engine as an automatic Windows Service sharing %LOCALAPPDATA%\CadenceRecommendation."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  IfFileExists "$INSTDIR\cadence-recommendation.exe" 0 skip_uninstall_stop
    nsExec::ExecToLog '"$INSTDIR\cadence-recommendation.exe" --stop'
    Pop $0
  skip_uninstall_stop:
  IfFileExists "$INSTDIR\Configure-CadenceRecommendationHost.ps1" 0 skip_host_cleanup
    nsExec::ExecToLog 'powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\Configure-CadenceRecommendationHost.ps1" -EngineExe "$INSTDIR\cadence-recommendation.exe" -UninstallCleanup'
    Pop $0
  skip_host_cleanup:
  !insertmacro StopExistingRecommendationProcesses
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "CadenceRecommendationEngine"
  DeleteRegKey HKCU "${UNINSTALL_REG_KEY}"
  Delete "$SMPROGRAMS\Cadence Recommendation Engine\*.*"
  RMDir "$SMPROGRAMS\Cadence Recommendation Engine"
  RMDir /r "$INSTDIR\runtime"
  RMDir /r "$INSTDIR\app"
  Delete "$INSTDIR\cadence-recommendation.exe"
  Delete "$INSTDIR\cadence-recommendation.ico"
  Delete "$INSTDIR\Configure-CadenceRecommendationFirewall.ps1"
  Delete "$INSTDIR\Configure-CadenceRecommendationHost.ps1"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
