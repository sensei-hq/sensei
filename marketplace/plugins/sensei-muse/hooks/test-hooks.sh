#!/usr/bin/env bash
# Test Muse hook scripts — forwarders, context injection, gate/routing/usage
# shaping, and the JSONL fallback in _lib.sh send_telemetry.
#
# Designed to run without a daemon: HOME points at a tmpdir and
# SENSEI_DAEMON_URL at an unreachable port for the fail-open paths; a stub
# HTTP server answers the shaping paths. Never touches the real daemon.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
PASS=0
FAIL=0

TEMP_HOME=$(mktemp -d)
TEMP_REPO="$TEMP_HOME/repo"
mkdir -p "$TEMP_REPO/.sensei"
trap 'rm -rf "$TEMP_HOME"; kill "$STUB_PID" 2>/dev/null || true' EXIT

# Stub daemon: canned answers per path for the shaping tests.
STUB_PORT=18091
python3 - "$STUB_PORT" <<'PY' >/dev/null 2>&1 &
import sys, json
from http.server import BaseHTTPRequestHandler, HTTPServer
class H(BaseHTTPRequestHandler):
    def do_POST(self):
        n = int(self.headers.get('Content-Length', 0))
        self.rfile.read(n)
        if self.path == '/hook/gate':
            body = {"hookSpecificOutput": {"permissionDecision": "deny", "permissionDecisionReason": "stub says no"}}
        elif self.path == '/api/review/subagent-model':
            body = {"class": "review", "reasons": ["stub"], "model": "stub-model"}
        else:
            body = {}
        data = json.dumps(body).encode()
        self.send_response(200)
        self.send_header('Content-Type', 'application/json')
        self.send_header('Content-Length', str(len(data)))
        self.end_headers()
        self.wfile.write(data)
    def log_message(self, *a):
        pass
HTTPServer(('127.0.0.1', int(sys.argv[1])), H).serve_forever()
PY
STUB_PID=$!
sleep 0.5

export SENSEI_DAEMON_URL="http://127.0.0.1:1"

run_hook() {
  local hook="$1"
  local stdin_payload="${2-}"
  if [ -n "$stdin_payload" ]; then
    printf '%s' "$stdin_payload" | HOME="$TEMP_HOME" bash "$SCRIPT_DIR/$hook" 2>/dev/null
  else
    HOME="$TEMP_HOME" bash "$SCRIPT_DIR/$hook" </dev/null 2>/dev/null
  fi
}

run_hook_stub() {
  local hook="$1"
  local stdin_payload="$2"
  shift 2
  printf '%s' "$stdin_payload" | HOME="$TEMP_HOME" SENSEI_DAEMON_URL="http://127.0.0.1:$STUB_PORT" "$@" bash "$SCRIPT_DIR/$hook" 2>/dev/null
}

assert_json() {
  local name="$1"
  local output="$2"
  local check="$3"
  if ! printf '%s' "$output" | python3 -m json.tool >/dev/null 2>&1; then
    echo "  FAIL $name — invalid JSON"
    FAIL=$((FAIL + 1))
    return
  fi
  if printf '%s' "$output" | python3 -c "$check" 2>/dev/null; then
    echo "  PASS $name"
    PASS=$((PASS + 1))
  else
    echo "  FAIL $name"
    FAIL=$((FAIL + 1))
  fi
}

assert_true() {
  local name="$1"
  local expr_result="$2"
  if [ "$expr_result" = "true" ]; then
    echo "  PASS $name"
    PASS=$((PASS + 1))
  else
    echo "  FAIL $name"
    FAIL=$((FAIL + 1))
  fi
}

echo "=== forward shims ==="
output=$(run_hook "forward-stop.sh")
assert_json "no stdin returns {}" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert d == {}"
output=$(run_hook "forward-stop.sh" '{"hook_event_name":"Stop","session_id":"abc"}')
assert_json "with stdin returns {}" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert d == {}"
# Poll for the async fallback write: a fixed sleep flakes under parallel
# `make test-fast` load when the hook's background POST hasn't returned yet.
fallback="$TEMP_HOME/.sensei/events.jsonl"
for _ in $(seq 1 30); do
  [ -s "$fallback" ] && break
  sleep 0.1
done
if [ -f "$fallback" ] && [ -s "$fallback" ]; then
  assert_true "fallback written when daemon unreachable" "true"
  if command -v jq >/dev/null 2>&1; then
    family=$(tail -1 "$fallback" | jq -r '.assistant_family // empty')
    [ "$family" = "muse" ] && r=true || r=false
    assert_true "fallback row carries assistant_family=muse" "$r"
  fi
else
  assert_true "fallback written when daemon unreachable" "false"
fi
rm -f "$fallback"

echo "=== session-start ==="
output=$(run_hook "session-start.sh" "{\"hook_event_name\":\"SessionStart\",\"session_id\":\"s1\",\"cwd\":\"$TEMP_REPO\"}")
assert_json "emits SessionStart additionalContext" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert d['hookSpecificOutput']['hookEventName'] == 'SessionStart'; assert 'repo' in d['hookSpecificOutput']['additionalContext']"
assert_json "no top-level additional_context" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert 'additional_context' not in d"
rm -f "$fallback"

echo "=== nudge (fail-open) ==="
output=$(run_hook "nudge.sh" '{"hook_event_name":"PreToolUse","session_id":"deadport1","tool_name":"read_file","tool_input":{}}')
assert_json "dead daemon returns {}" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert d == {}"

echo "=== gate ==="
output=$(run_hook "gate.sh" '{"hook_event_name":"PreToolUse","session_id":"g1","tool_name":"bash","tool_input":{},"tool_use_id":"t1"}')
assert_json "off by default" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert d == {}"
output=$(run_hook_stub "gate.sh" '{"hook_event_name":"PreToolUse","session_id":"g1","tool_name":"bash","tool_input":{},"tool_use_id":"t1"}' env SENSEI_RELAY_GATE=1)
assert_json "stub deny shapes permissionDecision" "$output" \
  "import sys,json; d=json.load(sys.stdin); o=d['hookSpecificOutput']; assert o['hookEventName'] == 'PreToolUse' and o['permissionDecision'] == 'deny' and o['permissionDecisionReason'] == 'stub says no'"
output=$(run_hook_stub "gate.sh" '{"hook_event_name":"PreToolUse","session_id":"g1","tool_name":"bash","tool_input":{}}' env SENSEI_RELAY_GATE=1)
assert_json "query without tool_use_id stays silent" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert d == {}"

echo "=== routing ==="
output=$(run_hook "routing.sh" "{\"hook_event_name\":\"SubagentStart\",\"session_id\":\"r1\",\"cwd\":\"$TEMP_REPO\",\"prompt\":\"do it\"}")
assert_json "dead daemon stays silent" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert d == {}"
output=$(run_hook_stub "routing.sh" "{\"hook_event_name\":\"SubagentStart\",\"session_id\":\"r1\",\"cwd\":\"$TEMP_REPO\",\"prompt\":\"do it\"}" env)
assert_json "stub model shapes advisory context" "$output" \
  "import sys,json; d=json.load(sys.stdin); o=d['hookSpecificOutput']; assert o['hookEventName'] == 'SubagentStart' and 'stub-model' in o['additionalContext']"

echo "=== usage ==="
output=$(run_hook "usage.sh" '{"hook_event_name":"PostLLMCall","session_id":"u1","turn_id":"t1","model":"m","usage":{"input_tokens":1,"output_tokens":2,"cached_tokens":0,"reasoning_tokens":0}}')
assert_json "returns {}" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert d == {}"
sleep 0.3
if [ -f "$fallback" ] && grep -q TurnComplete "$fallback"; then
  assert_true "TurnComplete row spooled" "true"
else
  assert_true "TurnComplete row spooled" "false"
fi
rm -f "$fallback"

echo "=== pre-compact ==="
output=$(run_hook "pre-compact.sh" "{\"hook_event_name\":\"PreCompact\",\"session_id\":\"p1\",\"cwd\":\"$TEMP_REPO\"}")
assert_json "returns valid JSON" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert 'additional_context' in d"
rm -f "$fallback"

# ── send_telemetry: a daemon HTTP error dead-letters too (#66) ─────────────
# curl without --fail exits 0 on a 503, so the event was acknowledged by
# nobody and spooled nowhere. A scoped fake daemon answering 503 must
# land the event in the JSONL fallback exactly like an unreachable one.
# The muse dispatcher fans out per hook id, so this drives send_telemetry
# directly — the function the fix touches.

echo ""
echo "=== send_telemetry (HTTP error dead-letters) ==="

rm -f "$fallback"
ERR_PORT=18092
python3 -c '
import http.server, sys
class Handler(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-Length", 0)))
        body = b"{\"ok\":false,\"error\":\"forced\"}"
        self.send_response(503); self.send_header("Content-Length", str(len(body))); self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a): pass
http.server.HTTPServer(("127.0.0.1", int(sys.argv[1])), Handler).serve_forever()
' "$ERR_PORT" &
FAKE_PID=$!
sleep 0.3
HOME="$TEMP_HOME" SENSEI_DAEMON_URL="http://127.0.0.1:${ERR_PORT}" \
  bash -c 'source "$1"; send_telemetry "$2"' _ "$SCRIPT_DIR/_lib.sh" \
  '{"event_type":"Notification","session_id":"err66"}'
sleep 0.3
kill "$FAKE_PID" 2>/dev/null || true
wait "$FAKE_PID" 2>/dev/null || true
assert_true "a 503 from the daemon dead-letters the event to the capture spool" \
  "$([ -s "$fallback" ] && echo true || echo false)"
rm -f "$fallback"

# ── MCP server command ────────────────────────────────────────────────────────
echo "=== mcp server command ==="
assert_true "the MCP server is started as sensei-mcp, with no launcher script" \
  "$(python3 -c '
import json, sys
s = [m for m in json.load(open(sys.argv[1]))["capabilities"]["mcpServers"] if m["id"] == "sensei"][0]
print("true" if s.get("command") == ["sensei-mcp"] else "false")
' "$SCRIPT_DIR/../.muse-plugin/plugin.json")"

echo ""
echo "PASS=$PASS FAIL=$FAIL"
[ "$FAIL" = "0" ]
