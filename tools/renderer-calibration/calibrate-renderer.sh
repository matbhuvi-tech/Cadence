#!/bin/sh
set -eu

# Self-contained guided UPnP Renderer Calibration launcher for TrueNAS SCALE,
# Linux Docker, and native Linux (systemd) Playback Engine installations.
# Modeled on deploy/playback-engine/install.sh: requests elevation once when needed,
# verifies local prerequisites, and runs calibrate_wizard.py step-by-step.

echo 'Cadence UPnP Renderer Calibration'

if ! command -v python3 >/dev/null 2>&1; then
  echo 'Error: python3 is required (Python 3.9+).' >&2
  exit 1
fi

script_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
wizard="$script_dir/calibrate_wizard.py"
if [ ! -f "$wizard" ]; then
  echo "Error: calibrate_wizard.py not found in $script_dir." >&2
  exit 1
fi

is_help=0
for arg in "$@"; do
  case "$arg" in
    -h|--help)
      is_help=1
      break
      ;;
  esac
done

if [ "$is_help" -eq 0 ] && [ "$(id -u)" -ne 0 ]; then
  if command -v midclt >/dev/null 2>&1; then
    echo 'TrueNAS SCALE detected; requesting administrator privileges once for Docker/App access...'
    exec sudo env \
      CADENCE_CALIBRATION_IMAGE="${CADENCE_CALIBRATION_IMAGE:-}" \
      python3 "$wizard" "$@"
  fi
  if command -v systemctl >/dev/null 2>&1 && systemctl is-active --quiet cadence-playback-engine 2>/dev/null; then
    echo 'Native Linux systemd Playback Engine detected; requesting administrator privileges once for data, capture, and service access...'
    exec sudo env \
      CADENCE_CALIBRATION_IMAGE="${CADENCE_CALIBRATION_IMAGE:-}" \
      python3 "$wizard" "$@"
  fi
fi

exec python3 "$wizard" "$@"
