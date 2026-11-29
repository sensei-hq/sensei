#!/usr/bin/env bash
# Subagent model by risk class (an advisory port of the Claude mods'
# routing.ts). When an agent spawns, the daemon classifies the working
# tree's change (auto | review | approve) and answers the model the user's
# `routing.risk_models` maps that class to.
#
# Muse hooks cannot override a spawn's model — there is no routing
# mechanism, only context — so the recommendation arrives as
# additionalContext (which SubagentStart accepts) and the spawn keeps its
# own model when the agent ignores it. No map, an unmapped class, a
# missing prompt, or an unreachable daemon says nothing at all.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
source "$SCRIPT_DIR/_lib.sh"

DAEMON_URL="${SENSEI_DAEMON_URL:-http://127.0.0.1:7744}"
NO_OP='{}'

PAYLOAD=""
if [ ! -t 0 ]; then
  PAYLOAD="$(cat)"
fi
if [ -z "$PAYLOAD" ]; then
  echo "$NO_OP"
  exit 0
fi

CWD="$(printf '%s' "$PAYLOAD" | python3 -c 'import sys,json
try: print(json.load(sys.stdin).get("cwd") or "")
except Exception: print("")' 2>/dev/null || echo "")"
PROMPT="$(printf '%s' "$PAYLOAD" | python3 -c 'import sys,json
try:
    p = json.load(sys.stdin)
    print(p.get("prompt") or p.get("description") or "")
except Exception: print("")' 2>/dev/null || echo "")"
if [ -z "$CWD" ] || [ -z "$PROMPT" ]; then
  echo "$NO_OP"
  exit 0
fi

# Tracked changes against HEAD plus untracked files: what the subagent's
# work would touch. A command that fails contributes nothing; the daemon
# classifies an empty change as `review` ("cannot assess blast radius").
CHANGED="$(cd "$CWD" 2>/dev/null && {
  git diff --name-only -z HEAD 2>/dev/null
  git ls-files --others --exclude-standard -z 2>/dev/null
} | tr '\0' '\n' | grep -v '^$' || true)"

BODY="$(CWD="$CWD" PROMPT="$PROMPT" CHANGED="$CHANGED" python3 -c '
import json, os
paths = [l for l in os.environ.get("CHANGED", "").split("\n") if l]
print(json.dumps({"paths": paths, "task": os.environ.get("PROMPT", "")}))
' 2>/dev/null)" || BODY=""
if [ -z "$BODY" ]; then
  echo "$NO_OP"
  exit 0
fi

RESPONSE="$(curl -sS -X POST "${DAEMON_URL}/api/review/subagent-model" \
  -H "Content-Type: application/json" \
  -d "$BODY" \
  --connect-timeout 2 --max-time 5 2>/dev/null)" || RESPONSE=""
if [ -z "$RESPONSE" ]; then
  echo "$NO_OP"
  exit 0
fi

REC="$(printf '%s' "$RESPONSE" | python3 -c '
import sys, json
try:
    d = json.load(sys.stdin)
    model = d.get("model")
    if not model:
        print("")
    else:
        reasons = "; ".join(d.get("reasons") or [])
        print(("Risk class %s%s — the daemon recommends model %s for this spawn."
               % (d.get("class", "?"), (" (%s)" % reasons) if reasons else "", model)))
except Exception:
    print("")
' 2>/dev/null)" || REC=""
if [ -z "$REC" ]; then
  echo "$NO_OP"
  exit 0
fi

ESCAPED="$(escape_for_json "$REC")"
cat <<EOF
{
  "hookSpecificOutput": {
    "hookEventName": "SubagentStart",
    "additionalContext": "${ESCAPED}"
  }
}
EOF
exit 0
