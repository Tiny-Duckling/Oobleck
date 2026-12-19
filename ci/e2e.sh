#!/bin/sh
set -eu

: "${CI_COMMIT_SHA:?CI_COMMIT_SHA is required}"
: "${REGISTRY_HOST:?REGISTRY_HOST is required}"
: "${REGISTRY_IMAGE_PREFIX:?REGISTRY_IMAGE_PREFIX is required}"
: "${REGISTRY_USER:?REGISTRY_USER CI/CD variable is required}"
: "${REGISTRY_PASSWORD:?REGISTRY_PASSWORD CI/CD variable is required}"
: "${DOCKER_HOST:?DOCKER_HOST is required}"
: "${DOCKER_CERT_PATH:?DOCKER_CERT_PATH is required}"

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

wait_for_certs
wait_for_docker

printf '%s' "$REGISTRY_PASSWORD" | docker login "$REGISTRY_HOST" -u "$REGISTRY_USER" --password-stdin

export BACKEND_IMAGE="${REGISTRY_HOST}/${REGISTRY_IMAGE_PREFIX}/backend:${CI_COMMIT_SHA}"
export FRONTEND_IMAGE="${REGISTRY_HOST}/${REGISTRY_IMAGE_PREFIX}/frontend:${CI_COMMIT_SHA}"

docker compose pull backend frontend
docker compose up -d --wait --wait-timeout 180

for _ in $(seq 1 30); do
  docker compose exec -T frontend wget -q -O /dev/null http://127.0.0.1/ && break
  sleep 1
done
docker compose exec -T frontend wget -q -O /dev/null http://127.0.0.1/
