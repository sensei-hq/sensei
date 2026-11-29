#!/usr/bin/env bash
set -euo pipefail

source "$(dirname "$0")/_lib.sh"

# Forward telemetry first so the event reaches the daemon even if the
# context-building below fails.
read_stdin_payload
send_telemetry "$PAYLOAD"

# Muse names no project-root env var; the payload's cwd is the workspace.
REPO_ROOT="$(printf '%s' "$PAYLOAD" | python3 -c 'import sys,json
try: print(json.load(sys.stdin).get("cwd") or "")
except Exception: print("")' 2>/dev/null || echo "")"
[ -z "$REPO_ROOT" ] && REPO_ROOT="$PWD"
REPO_NAME="$(basename "$REPO_ROOT")"

# ── Re-inject the MANDATORY tier (D-INJECT) ──────────────────────────────
# Pushed from the daemon so the non-negotiable rules survive compaction intact —
# the old `head -60 .sensei/rules.md` could truncate them. Plain-text markdown
# (no jq); fall back to the static file when the daemon is down.
RULES=""
REPO_RULES=$(curl -s --connect-timeout 1 --max-time 3 \
  "${DAEMON_URL}/api/knowledge/rules?folder=${REPO_ROOT}&format=md&tiers=mandatory" 2>/dev/null || true)
if [ -n "$REPO_RULES" ] && [ "${REPO_RULES:0:1}" != "{" ]; then
  RULES="$REPO_RULES"
else
  RULES_FILE="${REPO_ROOT}/.sensei/rules.md"
  [ -f "$RULES_FILE" ] && RULES=$(head -60 "$RULES_FILE")
fi

# ── Mindsets (shipped as commands) ───────────────────────────────────────────
MINDSETS_SUMMARY="Core three in sequence: Analyst → Developer → Acceptance Tester; specialists by domain. Each is a command — invoke via /sensei-agent-<name>."

# ── Read workflow state (from the daemon — the DB, not a local mirror) ───────
# Same pushed-from-daemon pattern as the rules above; no .sensei/state.yaml
# (it drifted). Silent no-op when the daemon is down / nothing set / JSON error.
STATE=""
STATE_BODY=$(curl -s --connect-timeout 1 --max-time 3 \
  "${DAEMON_URL}/api/state/${REPO_NAME}?format=md" 2>/dev/null || true)
if [ -n "$STATE_BODY" ] && [ "${STATE_BODY:0:1}" != "{" ]; then
  STATE="$STATE_BODY"
fi

# ── Build context ────────────────────────────────────────────────────────────
CONTEXT="<sensei-refocus>
## Workflow state
${STATE:-No active workflow state.}

## Guardrails
${RULES:-No repository rules found. Run /sensei-rules to create.}

## Mindsets
${MINDSETS_SUMMARY:-Mindsets not loaded.}

## Tools
Prefer sensei MCP tools over grep/sed:
- search() for symbol lookup
- get_callers()/get_callees() for dependencies
- get_lib_docs() for library documentation

Run /sensei-session refocus for full orientation after compaction.
</sensei-refocus>"

ESCAPED=$(escape_for_json "$CONTEXT")

# NOTE: Muse's PreCompact accepts no additionalContext — the context below
# is best-effort (kept for parity and for a future engine that reads it).
# Telemetry above is the guaranteed half of this hook.
cat <<EOF
{
  "additional_context": "${ESCAPED}"
}
EOF
exit 0
