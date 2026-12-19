#!/bin/sh
set -eu

: "${SERVICE:?SERVICE is required}"
: "${CI_COMMIT_SHA:?CI_COMMIT_SHA is required}"
: "${CI_JOB_ID:?CI_JOB_ID is required}"
: "${REGISTRY_HOST:?REGISTRY_HOST is required}"
: "${REGISTRY_IMAGE_PREFIX:?REGISTRY_IMAGE_PREFIX is required}"
: "${REGISTRY_USERNAME:?REGISTRY_USERNAME is required}"
: "${REGISTRY_PASSWORD:?REGISTRY_PASSWORD is required}"
: "${DOCKER_HOST:?DOCKER_HOST is required}"
: "${DOCKER_CERT_PATH:?DOCKER_CERT_PATH is required}"

DIND_CONTEXT="dind-tls-${CI_JOB_ID}"

wait_for_certs() {
  for _ in $(seq 1 60); do
    if [ -s "${DOCKER_CERT_PATH}/ca.pem" ] && \
       [ -s "${DOCKER_CERT_PATH}/cert.pem" ] && \
       [ -s "${DOCKER_CERT_PATH}/key.pem" ]; then
      return 0
    fi
    sleep 1
  done
  echo "DinD TLS certificates in ${DOCKER_CERT_PATH} were not ready after 60 seconds." >&2
  return 1
}

wait_for_docker() {
  for _ in $(seq 1 60); do
    if docker info >/dev/null 2>&1; then
      return 0
    fi
    sleep 1
  done
  echo "Docker daemon did not become ready within 60 seconds." >&2
  docker info >/dev/null || true
  return 1
}

setup_dind() {
  wait_for_certs

  if docker context inspect "$DIND_CONTEXT" >/dev/null 2>&1; then
    docker context rm --force "$DIND_CONTEXT" >/dev/null
  fi

  docker context create "$DIND_CONTEXT" \
    --docker "host=${DOCKER_HOST},ca=${DOCKER_CERT_PATH}/ca.pem,cert=${DOCKER_CERT_PATH}/cert.pem,key=${DOCKER_CERT_PATH}/key.pem"

  unset DOCKER_HOST
  docker context use "$DIND_CONTEXT"

  wait_for_docker
}

setup_dind

printf '%s' "$REGISTRY_PASSWORD" | docker login "$REGISTRY_HOST" -u "$REGISTRY_USERNAME" --password-stdin

image="${REGISTRY_HOST}/${REGISTRY_IMAGE_PREFIX}/${SERVICE}:${CI_COMMIT_SHA}"
cache="${REGISTRY_HOST}/${REGISTRY_IMAGE_PREFIX}/${SERVICE}:buildcache"

docker buildx create \
  --name "builder-${CI_JOB_ID}" \
  --driver docker-container \
  --use

docker buildx inspect --bootstrap

if docker buildx imagetools inspect "$image" >/dev/null 2>&1; then
  echo "Image already exists; skipping build: $image"
  exit 0
fi

echo "Building ${SERVICE}: ${CI_COMMIT_SHA}"

docker buildx build \
  --pull \
  --push \
  --tag "$image" \
  --cache-from "type=registry,ref=$cache" \
  --cache-to "type=registry,ref=$cache,mode=max" \
  "./${SERVICE}"

echo "Successfully built and pushed: $image"
