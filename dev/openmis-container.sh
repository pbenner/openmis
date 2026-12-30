#!/bin/sh
# Read-only deployment entrypoint. Durable application state stays in the control DB.
set -eu
mkdir -p /run/openmis/work/state /run/openmis/work/cache /run/openmis/work/temporary /run/openmis/work/staging
exec /opt/openmis/server "$@" \
  --set installation.write_admission=false \
  --set storage.committed_root=/run/openmis/native-content \
  --set storage.state_root=/run/openmis/work/state \
  --set storage.cache_root=/run/openmis/work/cache \
  --set storage.temporary_root=/run/openmis/work/temporary \
  --set storage.staging_root=/run/openmis/work/staging
