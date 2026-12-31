# shellcheck shell=bash
# Shared helpers for plugin hook scripts. Source this from a hook script:
#
#   source "$(dirname "$0")/_lib.sh"
#
# Provides:
#   - read_stdin_payload   captures stdin into PAYLOAD, normalises to "" when empty
#   - send_telemetry       fire-and-forget POST to /hook/event with JSONL fallback
#
# Filename starts with `_` so the dispatcher (run-hook.cmd) does not try to
# execute it as a hook script.

DAEMON_URL="${SENSEI_DAEMON_URL:-http://127.0.0.1:7744}"
FALLBACK_FILE="${HOME}/.sensei/events.jsonl"

# Read all of stdin into the global PAYLOAD. Sets PAYLOAD="" when there's no
# input (e.g. hook fired without a payload, or running interactively).
# shellcheck disable=SC2034  # PAYLOAD is a global consumed by the sourcing hook
# script (session-start, pre-compact, forward — all read $PAYLOAD), so both
# assignments below are "used" even though shellcheck can't see the consumer.
read_stdin_payload() {
  PAYLOAD=""
  if [ -t 0 ]; then
    return 0
  fi
  PAYLOAD="$(cat)"
}

# Forward a captured hook payload to the daemon. The daemon's /hook/event
# endpoint is schema-tolerant: it reads top-level keys when present and
# stores the full payload as jsonb. We enrich here only when jq is on PATH
# (macOS ships without jq, so we tolerate its absence).
#
# Always returns 0. Forks into the background so the hook does not block
# Claude on a daemon that is slow or down.
#
# Arguments:
#   $1 — the raw hook payload (the JSON string captured from stdin)
send_telemetry() {
  local payload="$1"
  [ -z "$payload" ] && return 0

  local enriched="$payload"
  if command -v jq >/dev/null 2>&1; then
    # The terminal env for host detection (#512): the program's name, and
    # whether a cursor trace is set — never the trace value.
    local traced="false"
    [ -n "${CURSOR_TRACE_ID:-}" ] && traced="true"
    enriched=$(printf '%s' "$payload" | jq -c \
      --arg term_program "${TERM_PROGRAM:-}" \
      --argjson cursor_trace "$traced" \
      '. + {
      assistant_family: (.assistant_family // "claude"),
      event_type: (.event_type // .hook_event_name // "unknown"),
      term_program: (if $term_program == "" then null else $term_program end),
      cursor_trace: $cursor_trace
    }' 2>/dev/null) || enriched="$payload"
  fi

  (
    if ! curl -sS --fail -X POST "${DAEMON_URL}/hook/event" \
          -H "Content-Type: application/json" \
          -d "$enriched" \
          --connect-timeout 1 --max-time 2 >/dev/null 2>&1; then
      mkdir -p "$(dirname "$FALLBACK_FILE")"
      printf '%s\n' "$enriched" >> "$FALLBACK_FILE"
    fi
  ) >/dev/null 2>&1 &
  disown 2>/dev/null || true

  return 0
}

# Escape a string for embedding inside a JSON string value — for hooks that
# build their own output without jq. Prefer python3 (on macOS by default):
# json.dumps escapes EVERY control character (U+0000–U+001F) + backslash/quote,
# so the assembled additionalContext is always valid JSON. The hand-rolled path
# is a fallback only — it misses exotic control chars and (in some bash builds)
# fails to globally escape a large multi-line context, which silently produced
# invalid-JSON hook output. `[1:-1]` strips json.dumps's surrounding quotes to
# match this function's "inner escaped value" contract.
escape_for_json() {
  if command -v python3 >/dev/null 2>&1; then
    printf '%s' "$1" | python3 -c 'import json,sys; sys.stdout.write(json.dumps(sys.stdin.read())[1:-1])'
    return
  fi
  local s="$1"
  s="${s//\\/\\\\}"
  s="${s//\"/\\\"}"
  s="${s//$'\n'/\\n}"
  s="${s//$'\r'/\\r}"
  s="${s//$'\t'/\\t}"
  printf '%s' "$s"
}
