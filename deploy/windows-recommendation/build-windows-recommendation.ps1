param(
  [switch]$SkipCargoBuild,
  [switch]$SkipPythonStage,
  [switch]$RequireInstaller,
  [string]$Version = ""
)

$ErrorActionPreference = "Stop"
$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..\..")

if (-not $Version) {
  $cargoToml = Get-Content (Join-Path $RepoRoot "src-tauri\Cargo.toml") -Raw
  if ($cargoToml -match '(?ms)\[package\].*?^version\s*=\s*"([^"]+)"') {
    $Version = $Matches[1]
  } else {
    $Version = "0.1.0"
  }
}

$ReleaseDir = Join-Path $RepoRoot "src-tauri\target\release"
$StageDir = Join-Path $ReleaseDir "recommendation-stage"
$CacheDir = Join-Path $ReleaseDir "recommendation-build-cache"
$BundleDir = Join-Path $ReleaseDir "bundle\nsis"

if (-not $SkipCargoBuild) {
  Write-Host "Building cadence-recommendation.exe (release, recommendation-launcher)..." -ForegroundColor Cyan
  cargo build --release --locked --manifest-path (Join-Path $RepoRoot "src-tauri\Cargo.toml") --no-default-features --features recommendation-launcher --bin cadence-recommendation
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

New-Item -ItemType Directory -Force -Path $StageDir, $CacheDir, $BundleDir | Out-Null

# Stage launcher binary, icon, and host scripts
Copy-Item -Force (Join-Path $ReleaseDir "cadence-recommendation.exe") (Join-Path $StageDir "cadence-recommendation.exe")
Copy-Item -Force (Join-Path $RepoRoot "src-tauri\icons\icon.ico") (Join-Path $StageDir "cadence-recommendation.ico")
Copy-Item -Force (Join-Path $PSScriptRoot "Configure-CadenceRecommendationFirewall.ps1") $StageDir
Copy-Item -Force (Join-Path $PSScriptRoot "Configure-CadenceRecommendationHost.ps1") $StageDir

# Stage runtime Python application files (no venv, tests, databases, or keys)
$AppDir = Join-Path $StageDir "app"
if (Test-Path $AppDir) { Remove-Item -Recurse -Force $AppDir }
New-Item -ItemType Directory -Force -Path $AppDir | Out-Null

$RuntimeFiles = @(
  "server.py",
  "engine.py",
  "entity_index.py",
  "intent.py",
  "ingest.py",
  "guided.py",
  "evaluate.py",
  "film_test.py",
  "personal_test.py",
  "llm_intent.py",
  "credit_review.py",
  "more_like_this.py",
  "audio_stage.py",
  "audio_index.py",
  "audio_embed.py",
  "audio_worker.py",
  "essentia_pilot.py",
  "pilot_passages.py",
  "gpu_coord.py",
  "reconcile.py",
  "tamil_collection.py",
  "setup_ui.py",
  "addon_installer.py",
  "aliases.json",
  "fixture.json",
  "requirements.txt",
  "requirements-cuda.txt",
  "requirements-audio.txt"
)
foreach ($f in $RuntimeFiles) {
  $src = Join-Path $RepoRoot "recommendation\$f"
  if (Test-Path -LiteralPath $src -PathType Leaf) {
    Copy-Item -Force $src (Join-Path $AppDir $f)
  } else {
    throw "Missing required recommendation runtime file: $src"
  }
}
$OptionalAliases = Join-Path $RepoRoot "recommendation\aliases_auto.json"
if (Test-Path -LiteralPath $OptionalAliases -PathType Leaf) {
  Copy-Item -Force $OptionalAliases (Join-Path $AppDir "aliases_auto.json")
}

# Optionally stage verified Essentia voice.pb (3.1 MB) when present locally
$ExpectedVoicePbSha = "b734bca3fc99257cf0088211b44bd36e8a26fbb1f9ce67e1e97d39f188094b0a"
foreach ($relPb in @("recommendation\tamil_collection\voice.pb", "recommendation\tamil60\voice.pb")) {
  $srcPb = Join-Path $RepoRoot $relPb
  if (Test-Path -LiteralPath $srcPb -PathType Leaf) {
    $alg = [System.Security.Cryptography.SHA256]::Create()
    try {
      $fs = [System.IO.File]::OpenRead($srcPb)
      try {
        $hash = [BitConverter]::ToString($alg.ComputeHash($fs)).Replace("-", "").ToLowerInvariant()
      } finally {
        $fs.Dispose()
      }
    } finally {
      $alg.Dispose()
    }
    if ($hash -eq $ExpectedVoicePbSha) {
      Copy-Item -Force $srcPb (Join-Path $AppDir "voice.pb")
      Write-Host "Staged verified voice.pb from $relPb" -ForegroundColor Cyan
      break
    }
  }
}

# Stage Python 3.12 embeddable runtime with pip + core deps (aiohttp, numpy)
$RuntimeDir = Join-Path $StageDir "runtime"
if (-not $SkipPythonStage) {
  $PyVersion = "3.12.10"
  $PyZipName = "python-$PyVersion-embed-amd64.zip"
  $PyZipPath = Join-Path $CacheDir $PyZipName
  $GetPipPath = Join-Path $CacheDir "get-pip.py"

  if (-not (Test-Path -LiteralPath $PyZipPath -PathType Leaf)) {
    Write-Host "Downloading Python $PyVersion embeddable runtime..." -ForegroundColor Cyan
    Invoke-WebRequest -Uri "https://www.python.org/ftp/python/$PyVersion/$PyZipName" -OutFile $PyZipPath
  }
  if (-not (Test-Path -LiteralPath $GetPipPath -PathType Leaf)) {
    Write-Host "Downloading get-pip.py..." -ForegroundColor Cyan
    Invoke-WebRequest -Uri "https://bootstrap.pypa.io/get-pip.py" -OutFile $GetPipPath
  }

  if (Test-Path $RuntimeDir) { Remove-Item -Recurse -Force $RuntimeDir }
  New-Item -ItemType Directory -Force -Path $RuntimeDir | Out-Null
  Expand-Archive -Path $PyZipPath -DestinationPath $RuntimeDir -Force

  # Enable site-packages and app imports inside python312._pth
  $PthFile = Join-Path $RuntimeDir "python312._pth"
  $PthContent = @(
    "python312.zip",
    ".",
    "..\app",
    "Lib\site-packages",
    "import site"
  ) -join "`r`n"
  Set-Content -Path $PthFile -Value $PthContent -Encoding ASCII

  $BundledPython = Join-Path $RuntimeDir "python.exe"
  Write-Host "Bootstrapping pip into embedded Python..." -ForegroundColor Cyan
  & $BundledPython $GetPipPath --no-warn-script-location
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

  Write-Host "Installing core runtime packages (aiohttp, numpy)..." -ForegroundColor Cyan
  & $BundledPython -m pip install --no-warn-script-location "aiohttp==3.14.5" "numpy>=2.0" "PyYAML==6.0.3"
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

$Makensis = Get-Command makensis -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source
if (-not $Makensis) {
  $TauriNsis = Join-Path $env:LOCALAPPDATA "tauri\NSIS\makensis.exe"
  if (Test-Path $TauriNsis) {
    $Makensis = $TauriNsis
  }
}

if (-not $Makensis) {
  if ($RequireInstaller) {
    Write-Error "makensis.exe not found in PATH or $env:LOCALAPPDATA\tauri\NSIS."
    exit 1
  }
  Write-Warning "makensis.exe not found; skipping NSIS installer packaging."
  exit 0
}

Write-Host "Packaging cadence-recommendation-setup.exe (version=$Version) with $Makensis..." -ForegroundColor Cyan
& $Makensis "/DPRODUCT_VERSION=$Version" "/DSTAGE_DIR=$StageDir" (Join-Path $PSScriptRoot "cadence-recommendation.nsi")
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "Built: $(Join-Path $BundleDir 'cadence-recommendation-setup.exe')" -ForegroundColor Green
