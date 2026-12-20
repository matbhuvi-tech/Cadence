param(
  [string]$EngineExe = "",
  [int]$Port = 8443,
  [switch]$Remove,
  [switch]$DryRun
)

$ErrorActionPreference = "Stop"

if (-not $EngineExe) {
  $candidate = Join-Path $PSScriptRoot "cadence-recommendation.exe"
  if (Test-Path $candidate) {
    $EngineExe = $candidate
  }
}

$ruleName = "Cadence Recommendation Engine (HTTPS $Port)"

if (-not $DryRun) {
  $principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
  $isAdmin = $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
  if (-not $isAdmin) {
    $argList = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "`"$PSCommandPath`"", "-Port", "$Port")
    if ($EngineExe) {
      $argList += @("-EngineExe", "`"$EngineExe`"")
    }
    if ($Remove) {
      $argList += "-Remove"
    }
    $proc = Start-Process -FilePath "powershell.exe" -Verb RunAs -Wait -PassThru -ArgumentList $argList
    exit $proc.ExitCode
  }
}

if ($Remove) {
  if ($DryRun) {
    Write-Host "[DRY-RUN] Remove-NetFirewallRule -DisplayName 'Cadence Recommendation Engine (*)'"
  } else {
    Get-NetFirewallRule -DisplayName "Cadence Recommendation Engine (*)" -ErrorAction SilentlyContinue | Remove-NetFirewallRule
    Write-Host "Removed Cadence Recommendation Engine firewall rules."
  }
  exit 0
}

$params = @{
  DisplayName = $ruleName
  Direction   = "Inbound"
  Action      = "Allow"
  Enabled     = "True"
  Profile     = "Private"
  Protocol    = "TCP"
  LocalPort   = $Port
}

if ($DryRun) {
  Write-Host "[DRY-RUN] Ensure Private Inbound Allow TCP/$Port ($ruleName)"
} else {
  Get-NetFirewallRule -DisplayName $ruleName -ErrorAction SilentlyContinue | Remove-NetFirewallRule
  New-NetFirewallRule @params | Out-Null
  Write-Host "Configured firewall rule: $ruleName"
}
