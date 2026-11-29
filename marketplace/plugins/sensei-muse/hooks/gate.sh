#!/usr/bin/env bash
# The relay tool gate (a shell port of the Claude mods' gate.ts), opt-in
# through SENSEI_RELAY_GATE=1 (Muse plugins take no userConfig toggles).
# Before a tool call runs, the daemon's /hook/gate may put it to a dōjō
# member's phone and hold it for their answer (it bounds that wait itself,
# ~50 s; our own bound is just above it so a hung daemon cannot hold the
# hook past its budget).
#
# It only ever TIGHTENS: a decline denies the call; anything else, including
# the daemon allowing, stays silent, so the gate can never skip a permission
# prompt. (Muse rejects a bare PreToolUse allow — silence is the allow.)
# And it fails open: an unreachable daemon, or a failure in this hook,
# stays silent too.
#
# It tells the daemon when the session is UNATTENDED — a step the daemon
# spawned (SENSEI_RUN_ID) — so an unanswered hard-block there is denied
# rather than let through (#312, D28). An interactive session sends no run
# id. (The Claude gate also names a drive-steered run; Muse has no drive
# store, so only the env var travels — see PORT-NOTES.md.)
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
source "$SCRIPT_DIR/_lib.sh"

DAEMON_URL="${SENSEI_DAEMON_URL:-http://127.0.0.1:7744}"
NO_OP='{}'

# Off unless opted in.
[ "${SENSEI_RELAY_GATE:-}" = "1" ] || { echo "$NO_OP"; exit 0; }

# Read the PreToolUse payload from stdin. No payload → no-op.
PAYLOAD=""
if [ ! -t 0 ]; then
  PAYLOAD="$(cat)"
fi
if [ -z "$PAYLOAD" ]; then
  echo "$NO_OP"
  exit 0
fi

# A query runs nothing: without a tool_use_id there is no call to gate.
TOOL_USE_ID="$(printf '%s' "$PAYLOAD" | python3 -c 'import sys,json
try: print(json.load(sys.stdin).get("tool_use_id") or "")
except Exception: print("")' 2>/dev/null || echo "")"
if [ -z "$TOOL_USE_ID" ]; then
  echo "$NO_OP"
  exit 0
fi

RUN_ID="${SENSEI_RUN_ID:-}"
if [ -n "$RUN_ID" ]; then UNATTENDED="true"; else UNATTENDED="false"; fi

BODY="$(printf '%s' "$PAYLOAD" | SENSEI_RUN_ID="$RUN_ID" UNATTENDED="$UNATTENDED" python3 -c '
import sys, json, os
try:
    p = json.load(sys.stdin)
except Exception:
    print("")
    raise SystemExit
out = {
    "session_id": p.get("session_id"),
    "hook_event_name": "PreToolUse",
    "tool_name": p.get("tool_name"),
    "tool_input": p.get("tool_input"),
    "tool_use_id": p.get("tool_use_id"),
    "cwd": p.get("cwd"),
    "unattended": os.environ.get("UNATTENDED") == "true",
    "run_id": os.environ.get("SENSEI_RUN_ID") or None,
}
print(json.dumps(out))
' 2>/dev/null)" || BODY=""
if [ -z "$BODY" ]; then
  echo "$NO_OP"
  exit 0
fi

RESPONSE="$(curl -sS -X POST "${DAEMON_URL}/hook/gate" \
  -H "Content-Type: application/json" \
  -d "$BODY" \
  --connect-timeout 2 --max-time 55 2>/dev/null)" || RESPONSE=""
if [ -z "$RESPONSE" ]; then
  echo "$NO_OP"
  exit 0
fi

DECISION="$(printf '%s' "$RESPONSE" | python3 -c '
import sys, json
try:
    d = json.load(sys.stdin).get("hookSpecificOutput") or {}
    print(d.get("permissionDecision") or "")
except Exception:
    print("")
' 2>/dev/null)" || DECISION=""
if [ "$DECISION" != "deny" ]; then
  echo "$NO_OP"
  exit 0
fi

REASON="$(printf '%s' "$RESPONSE" | python3 -c '
import sys, json
try:
    d = json.load(sys.stdin).get("hookSpecificOutput") or {}
    print(d.get("permissionDecisionReason") or "declined by the relay gate")
except Exception:
    print("declined by the relay gate")
' 2>/dev/null)" || REASON="declined by the relay gate"

ESCAPED="$(escape_for_json "$REASON")"
cat <<EOF
{
  "hookSpecificOutput": {
    "hookEventName": "PreToolUse",
    "permissionDecision": "deny",
    "permissionDecisionReason": "${ESCAPED}"
  }
}
EOF
exit 0
