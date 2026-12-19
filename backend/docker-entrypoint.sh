#!/bin/sh
set -e

echo "seeding database (idempotent)..."
seed
seed_gre

echo "starting API..."
exec oobleck-backend
