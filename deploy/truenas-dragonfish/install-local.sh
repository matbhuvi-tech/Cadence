#!/usr/bin/env bash
set -euo pipefail

APP_CONTAINER="${CADENCE_CONTAINER:-ix-cadence-playback-engine-playback-engine-1}"
DEFAULT_IMAGE="ghcr.io/matbhuvi-tech/cadence-playback-engine:v0.1.0-rc.4"
TAR_PATH="${1:-$HOME/cadence-core-src.tar}"
SRC_DIR="${CADENCE_SRC_DIR:-$HOME/cadence-src}"
CONTROL_PORT="${CADENCE_CONTROL_PORT:-4040}"

if [ ! -f "$TAR_PATH" ] && [ ! -f "deploy/playback-engine/Dockerfile" ]; then
  echo "ERROR: Source tarball not found at '$TAR_PATH' and no local Dockerfile found." >&2
  echo "Usage: bash $0 [path/to/cadence-core-src.tar]" >&2
  exit 1
fi

sudo docker rm -f cadence-core 2>/dev/null || true

IMAGE="$(sudo docker inspect -f '{{.Config.Image}}' "$APP_CONTAINER" 2>/dev/null || echo "$DEFAULT_IMAGE")"
COMPOSE_DIR="$(sudo docker inspect -f '{{index .Config.Labels "com.docker.compose.project.working_dir"}}' "$APP_CONTAINER" 2>/dev/null || true)"
COMPOSE_PROJECT="$(sudo docker inspect -f '{{index .Config.Labels "com.docker.compose.project"}}' "$APP_CONTAINER" 2>/dev/null || echo 'ix-cadence-playback-engine')"
COMPOSE_FILE="$(sudo docker inspect -f '{{index .Config.Labels "com.docker.compose.project.config_files"}}' "$APP_CONTAINER" 2>/dev/null || true)"

if [ -f "$TAR_PATH" ]; then
  echo "Extracting source bundle: $TAR_PATH -> $SRC_DIR"
  rm -rf "$SRC_DIR"
  mkdir -p "$SRC_DIR"
  tar -xf "$TAR_PATH" -C "$SRC_DIR"
  cd "$SRC_DIR"
fi

echo "Building Playback Engine image: $IMAGE"
sudo DOCKER_BUILDKIT=1 docker build \
  -f deploy/playback-engine/Dockerfile \
  --build-arg "CADENCE_BUILD_SUMMARY=local-folder-evidence" \
  -t "$IMAGE" \
  .

sudo docker rm -f rendered-playback-engine-1 2>/dev/null || true

if [ -n "$COMPOSE_FILE" ] && [ -f "$COMPOSE_FILE" ]; then
  echo "Recreating Compose stack ($COMPOSE_PROJECT) using: $COMPOSE_FILE"
  sudo docker compose -p "$COMPOSE_PROJECT" -f "$COMPOSE_FILE" up -d --force-recreate --pull never
elif [ -n "$COMPOSE_DIR" ] && [ -d "$COMPOSE_DIR" ]; then
  echo "Recreating Compose stack ($COMPOSE_PROJECT) in: $COMPOSE_DIR"
  sudo docker compose -p "$COMPOSE_PROJECT" --project-directory "$COMPOSE_DIR" up -d --force-recreate --pull never
else
  echo "WARNING: Compose labels/file not found on $APP_CONTAINER."
  echo "Image '$IMAGE' is built locally; please restart/redeploy the app in TrueNAS Apps UI."
fi

echo "Waiting for Playback Engine health check..."
HEALTH_OK=0
for _ in $(seq 1 20); do
  if curl -skf --max-time 2 "https://127.0.0.1:${CONTROL_PORT}/healthz" >/dev/null 2>&1 \
     || curl -sf --max-time 2 "http://127.0.0.1:${CONTROL_PORT}/healthz" >/dev/null 2>&1 \
     || sudo docker exec "$APP_CONTAINER" cadence-headless --healthcheck >/dev/null 2>&1; then
    HEALTH_OK=1
    break
  fi
  sleep 1
done

sudo docker ps --filter "name=${APP_CONTAINER}" --format "table {{.Names}}\t{{.Image}}\t{{.Status}}"
sudo docker inspect -f 'active_image_id={{.Image}}' "$APP_CONTAINER" 2>/dev/null || true

if [ "$HEALTH_OK" -ne 1 ]; then
  echo "WARNING: Engine health probe did not pass within 20s; recent logs:" >&2
  sudo docker logs --tail 40 "$APP_CONTAINER" 2>&1 || true
  exit 1
fi

echo "Install complete and Playback Engine is healthy."
