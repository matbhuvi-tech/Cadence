param(
  [string]$EngineExe = "",
  [string]$DataDir = "",
  [int]$Port = 8443,
  [int]$SetupPort = 8444,
  [switch]$InstallService,
  [switch]$StopService,
  [switch]$UninstallService,
  [switch]$ConfigureFirewall,
  [switch]$RemoveFirewall,
  [switch]$UninstallCleanup,
  [switch]$DryRun
)

$ErrorActionPreference = "Stop"

if (-not $EngineExe) {
  $candidate = Join-Path $PSScriptRoot "cadence-recommendation.exe"
  if (Test-Path $candidate) {
    $EngineExe = $candidate
  }
}

$serviceName = "CadenceRecommendationEngine"
$existingService = Get-Service -Name $serviceName -ErrorAction SilentlyContinue
$existingFwRules = @(Get-NetFirewallRule -DisplayName "Cadence Recommendation Engine (*)" -ErrorAction SilentlyContinue)

if ($UninstallCleanup) {
  if ($existingService) { $UninstallService = $true }
  if ($existingFwRules.Count -gt 0) { $RemoveFirewall = $true }
  if (-not $UninstallService -and -not $RemoveFirewall) {
    Write-Host "No Cadence Recommendation Engine service or firewall rules present; nothing to clean up."
    exit 0
  }
}

$hasAction = $InstallService -or $StopService -or $UninstallService -or $ConfigureFirewall -or $RemoveFirewall
if (-not $hasAction) { exit 0 }

$onlyStop = $StopService -and -not ($InstallService -or $UninstallService -or $ConfigureFirewall -or $RemoveFirewall)
if ($onlyStop -and (-not $existingService -or $existingService.Status -eq "Stopped")) { exit 0 }

$onlyUninstall = $UninstallService -and -not ($InstallService -or $StopService -or $ConfigureFirewall -or $RemoveFirewall)
if ($onlyUninstall -and -not $existingService) { exit 0 }

if (-not $DryRun) {
  $principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
  $isAdmin = $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
  if (-not $isAdmin) {
    $argList = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "`"$PSCommandPath`"", "-Port", "$Port", "-SetupPort", "$SetupPort")
    if ($EngineExe) { $argList += @("-EngineExe", "`"$EngineExe`"") }
    if ($DataDir) { $argList += @("-DataDir", "`"$DataDir`"") }
    if ($InstallService) { $argList += "-InstallService" }
    if ($StopService) { $argList += "-StopService" }
    if ($UninstallService) { $argList += "-UninstallService" }
    if ($ConfigureFirewall) { $argList += "-ConfigureFirewall" }
    if ($RemoveFirewall) { $argList += "-RemoveFirewall" }
    try {
      $proc = Start-Process -FilePath "powershell.exe" -Verb RunAs -Wait -PassThru -ArgumentList $argList
      exit $proc.ExitCode
    } catch {
      Write-Error $_.Exception.Message
      exit 1223
    }
  }
}

if ($StopService -and $existingService -and $existingService.Status -ne "Stopped") {
  if ($DryRun) {
    Write-Host "[DRY-RUN] Stop $serviceName"
  } else {
    & $EngineExe service stop
    if ($LASTEXITCODE -ne 0) { Stop-Service -Name $serviceName -Force -ErrorAction Stop }
  }
}

if ($InstallService) {
  if ($DryRun) {
    Write-Host "[DRY-RUN] Install & start $serviceName"
  } else {
    & $EngineExe --stop | Out-Null
    $svcArgs = @("service", "install", "--port", "$Port", "--setup-port", "$SetupPort")
    if ($DataDir) { $svcArgs += @("--data-dir", $DataDir) }
    & $EngineExe @svcArgs
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    & $EngineExe service start
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  }
}

if ($UninstallService -and $existingService) {
  if ($DryRun) {
    Write-Host "[DRY-RUN] Uninstall $serviceName"
  } else {
    & $EngineExe service uninstall
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  }
}

$fwScript = Join-Path $PSScriptRoot "Configure-CadenceRecommendationFirewall.ps1"
if ($ConfigureFirewall) {
  $fwParams = @{ Port = $Port }
  if ($EngineExe) { $fwParams["EngineExe"] = $EngineExe }
  if ($DryRun) { $fwParams["DryRun"] = $true }
  & $fwScript @fwParams
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
if ($RemoveFirewall) {
  $fwParams = @{ Remove = $true }
  if ($DryRun) { $fwParams["DryRun"] = $true }
  & $fwScript @fwParams
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
