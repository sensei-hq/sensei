#!/usr/bin/env bash
# Usage at the source (a hook port of the Claude mods' usage.ts). Muse's
# PostLLMCall payload carries what Claude's hook payloads lack: per-turn
# token counts, so no engine events are needed. Each turn is captured to
# the daemon as TurnComplete — the turn's token counts and the model that
# answered — via the shared telemetry path (POST /hook/event, JSONL
# fallback when the daemon is unreachable).
#
# SessionMeasure (context fill, rate limits, cost) has no Muse payload
# source and is not captured — see PORT-NOTES.md.
set -euo pipefail

source "$(dirname "$0")/_lib.sh"

read_stdin_payload
if [ -z "$PAYLOAD" ]; then
  echo '{}'
  exit 0
fi

# Reshape the PostLLMCall payload into the TurnComplete capture the daemon
# already understands. Missing usage/model degrades to the raw payload —
# telemetry with what exists beats silence.
TURN="$(printf '%s' "$PAYLOAD" | python3 -c '
import sys, json
try:
    p = json.load(sys.stdin)
except Exception:
    print("")
    raise SystemExit
u = p.get("usage") or {}
out = {
    "hook_event_name": "TurnComplete",
    "session_id": p.get("session_id"),
    "turn_id": p.get("turn_id"),
    "assistant_family": "muse",
    "model": p.get("model"),
    "usage": {
        "input_tokens": u.get("input_tokens"),
        "output_tokens": u.get("output_tokens"),
        "cached_tokens": u.get("cached_tokens"),
        "reasoning_tokens": u.get("reasoning_tokens"),
    },
    "finish_reason": p.get("finish_reason"),
    "tool_call_count": p.get("tool_call_count"),
}
print(json.dumps(out))
' 2>/dev/null)" || TURN=""
if [ -z "$TURN" ]; then
  TURN="$PAYLOAD"
fi

send_telemetry "$TURN"

echo '{}'
exit 0
