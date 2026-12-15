#!/usr/bin/env bash
# Run the Hurl suites against a running Oobleck stack.
# Usage: tests/hurl/run.sh [base-url] [smoke|all]
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BASE_URL="${1:-${BASE_URL:-http://localhost:8080}}"
MODE="${2:-all}"
REPORT_DIR="${REPORT_DIR:-$SCRIPT_DIR/report}"

mkdir -p "$REPORT_DIR"

if [ "$MODE" = "smoke" ]; then
  files=("$SCRIPT_DIR/smoke.hurl")
elif [ "$MODE" = "all" ]; then
  files=("$SCRIPT_DIR/smoke.hurl" "$SCRIPT_DIR/api-flow.hurl")
else
  echo "usage: $0 [base-url] [smoke|all]" >&2
  exit 2
fi

suffix="$(date +%s)_${RANDOM}"
args=(
  --test
  --jobs 1
  --variable "host=$BASE_URL"
  --variable "username=hurl_${suffix}"
  --variable "username2=hurl2_${suffix}"
  --variable "password=ci-password-123"
  --report-junit "$REPORT_DIR/junit.xml"
)

exec hurl "${args[@]}" "${files[@]}"
