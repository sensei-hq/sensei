#!/usr/bin/env bash
# Front-door intake nudge (front-door intake plan, Task 5) — a non-blocking
# daemon↔agent control leg, sibling to the relay gate (hooks/gate.ts).
#
# A Muse PreToolUse hook: reads the tool-call payload from stdin, POSTs
# it to the sensei daemon's /hook/nudge endpoint, and reshapes the daemon's
# `{nudge, message}` JSON into Muse's PreToolUse hook-output schema —
# the daemon's raw shape is NOT something Muse recognises, so printing
# it verbatim (as an earlier version of this hook did) surfaced nothing. When
# the daemon says `nudge:true`, this emits the message as `additionalContext`
# (mirrors the daemon's `gate_decision` shaping, and session-start/pre-compact's
# `hookSpecificOutput.additionalContext` context-injection convention):
#
#   {"hookSpecificOutput":{"hookEventName":"PreToolUse","additionalContext":"<message>"}}
#
# Unlike the relay gate, this response is INFORMATIONAL ONLY — it never carries a
# permissionDecision and can never block a tool call. It exists to surface a
# one-line suggestion to run `/sensei-intake` when the current session has no
# confirmed playbook run yet (the daemon nudges at most once per session —
# see hook_nudge's once-per-session guard).
#
# Registered in plugin.json's PreToolUse hooks, alongside forward/gate.
# Muse native hooks have no matchers — every handler fires for every call —
# so this decides in-process and stays fast. It never blocks, so order
# relative to forward/gate does not matter. See
# docs/features/front-door/design.md (the non-blocking nudge hook).
#
# FAIL-OPEN: if the daemon is down / slow / errors / times out / returns
# something unparseable, this prints an empty no-op response (`{}`) and exits
# 0. A nudge outage must never surface noise or interfere with the tool call
# it observes.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
source "$SCRIPT_DIR/_lib.sh"

DAEMON_URL="${SENSEI_DAEMON_URL:-http://127.0.0.1:7744}"

# The fail-open / no-nudge response: an empty hook output (no-op — Muse
# ignores unrecognised/absent fields, so `{}` surfaces nothing).
NO_OP='{}'

# Read the PreToolUse payload from stdin. No payload (e.g. interactive) → no-op.
PAYLOAD=""
if [ ! -t 0 ]; then
  PAYLOAD="$(cat)"
fi
if [ -z "$PAYLOAD" ]; then
  echo "$NO_OP"
  exit 0
fi

# ONE QUESTION PER SESSION (#238). The daemon's answer for a session cannot
# change once given — a confirmed run stays confirmed, a nudged session stays
# nudged — so after the first definitive answer this hook stops asking. It used
# to POST on EVERY PreToolUse: 254,404 blocking round-trips (each a DB query)
# against 536 sessions. The daemon's own guard is in memory, so it also forgot
# on every restart and nudged again.
#
# The marker is written only after an answer arrives; a failed request leaves
# none, so a daemon outage is retried rather than remembered.
SESSION_KEY="$(printf '%s' "$PAYLOAD" | python3 -c 'import sys,json,re
try: print(re.sub(r"[^A-Za-z0-9-]", "", json.load(sys.stdin).get("session_id") or ""))
except Exception: print("")' 2>/dev/null || echo "")"
MARKER_DIR="${HOME}/.sensei/nudged"
if [ -n "$SESSION_KEY" ] && [ -e "${MARKER_DIR}/${SESSION_KEY}" ]; then
  echo "$NO_OP"
  exit 0
fi

# POST to the daemon. Short timeouts — this is advisory, not gating, so it
# should never be felt by the user.
RESPONSE="$(curl -sS -X POST "${DAEMON_URL}/hook/nudge" \
  -H "Content-Type: application/json" \
  -d "$PAYLOAD" \
  --connect-timeout 2 --max-time 5 2>/dev/null)" || RESPONSE=""

# Empty response (curl failed / timed out / daemon down) → fail-open, no-op,
# and NO marker, so the next call asks again.
if [ -z "$RESPONSE" ]; then
  echo "$NO_OP"
  exit 0
fi

if [ -n "$SESSION_KEY" ]; then
  mkdir -p "$MARKER_DIR" 2>/dev/null && : > "${MARKER_DIR}/${SESSION_KEY}" 2>/dev/null || true
fi

# Pull `nudge`/`message` out of the daemon's response. Prefer jq when present
# (not guaranteed — macOS ships without it, see _lib.sh); fall back to python3
# (guaranteed present — session-start already depends on it). Any parse
# failure on either path leaves NUDGE empty, which the shaping step below
# treats as fail-open no-op.
NUDGE=""
MESSAGE=""
if command -v jq >/dev/null 2>&1; then
  NUDGE="$(printf '%s' "$RESPONSE" | jq -r 'if .nudge == true then "true" else "" end' 2>/dev/null)" || NUDGE=""
  if [ "$NUDGE" = "true" ]; then
    MESSAGE="$(printf '%s' "$RESPONSE" | jq -r '.message // empty' 2>/dev/null)" || MESSAGE=""
  fi
else
  NUDGE="$(printf '%s' "$RESPONSE" | python3 -c '
import sys, json
try:
    d = json.load(sys.stdin)
    print("true" if d.get("nudge") is True else "")
except Exception:
    print("")
' 2>/dev/null)" || NUDGE=""
  if [ "$NUDGE" = "true" ]; then
    MESSAGE="$(printf '%s' "$RESPONSE" | python3 -c '
import sys, json
try:
    d = json.load(sys.stdin)
    print(d.get("message") or "")
except Exception:
    print("")
' 2>/dev/null)" || MESSAGE=""
  fi
fi

# No nudge (false / unparseable / missing) or an empty message → no-op.
if [ "$NUDGE" != "true" ] || [ -z "$MESSAGE" ]; then
  echo "$NO_OP"
  exit 0
fi

ESCAPED="$(escape_for_json "$MESSAGE")"

cat <<EOF
{
  "hookSpecificOutput": {
    "hookEventName": "PreToolUse",
    "additionalContext": "${ESCAPED}"
  }
}
EOF
exit 0
