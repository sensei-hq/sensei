#!/usr/bin/env bash
# Generic telemetry forwarder. Used for every Muse hook event that
# does not need to inject context back into the session — most of them.
# Reads the hook payload from stdin and POSTs it to the sensei daemon's
# /hook/event endpoint, falling back to ~/.sensei/events.jsonl when the
# daemon is unreachable. Returns an empty JSON object so Muse does
# not interpret stdout as instructions.
#
# Muse gives each hook id its own source file (sources cannot be shared),
# so the per-event shims (forward-*.sh) are one line each and exec this.
set -euo pipefail

source "$(dirname "$0")/_lib.sh"

read_stdin_payload
send_telemetry "$PAYLOAD"

echo '{}'
exit 0
