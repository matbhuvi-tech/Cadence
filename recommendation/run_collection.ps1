param(
    [string]$Python = 'python',
    [double]$StageQuotaGiB = 10,
    [double]$MinFreeGiB = 20,
    [int]$MiBPerSec = 8,
    [ValidateSet('all','analyse','rank')][string]$Action = 'all'
)
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    if ($Action -ne 'rank') {
        $answer = Read-Host 'Confirm playback is stopped and will remain stopped (type YES)'
        if ($answer -cne 'YES') { throw 'Cancelled' }
    }
    & $Python -u .\tamil_collection.py $Action --stage-quota-gib $StageQuotaGiB --min-free-gib $MinFreeGiB --mib-per-sec $MiBPerSec --playback-stopped
    if ($LASTEXITCODE -ne 0) { throw "Pipeline stopped with exit code $LASTEXITCODE. Resolve the error and rerun." }
} finally { Pop-Location }
