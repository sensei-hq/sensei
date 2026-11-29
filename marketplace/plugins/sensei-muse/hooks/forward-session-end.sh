#!/usr/bin/env bash
# Forwarder shim for one Muse hook event (sources cannot be shared
# between hook ids). See _forward.sh.
set -euo pipefail
exec bash "$(dirname "$0")/_forward.sh"
