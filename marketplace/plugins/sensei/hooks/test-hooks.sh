#!/usr/bin/env bash
# Test hook scripts — verifies generic forwarder, context-injecting hooks,
# and the JSONL fallback in _lib.sh send_telemetry.
#
# Designed to run without a daemon: every test points HOME at a tmpdir and
# SENSEI_DAEMON_URL at an unreachable port, so send_telemetry's curl always
# fails and the fallback path is exercised.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
PLUGIN_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
PASS=0
FAIL=0

# Tmpdir doubles as $HOME (so JSONL fallback lands here) and repository root
# (so session-start / pre-compact read empty rules/state).
TEMP_HOME=$(mktemp -d)
TEMP_REPO="$TEMP_HOME/repo"
mkdir -p "$TEMP_REPO/.sensei"

# Point telemetry at a port that nothing is listening on. send_telemetry
# forks into the background, so we sleep briefly after each invocation to
# let the fallback finish writing before we inspect it.
export SENSEI_DAEMON_URL="http://127.0.0.1:1"

run_hook() {
  local hook="$1"
  local stdin_payload="${2-}"

  if [ -n "$stdin_payload" ]; then
    printf '%s' "$stdin_payload" | \
      HOME="$TEMP_HOME" \
      CLAUDE_PROJECT_ROOT="$TEMP_REPO" \
      CLAUDE_PLUGIN_ROOT="$PLUGIN_ROOT" \
      bash "$SCRIPT_DIR/$hook" 2>/dev/null
  else
    HOME="$TEMP_HOME" \
      CLAUDE_PROJECT_ROOT="$TEMP_REPO" \
      CLAUDE_PLUGIN_ROOT="$PLUGIN_ROOT" \
      bash "$SCRIPT_DIR/$hook" </dev/null 2>/dev/null
  fi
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

# ── forward: generic dispatcher ──────────────────────────────────────────────

echo "=== forward (generic dispatcher) ==="

output=$(run_hook "forward")
assert_json "no stdin returns valid empty JSON" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert d == {}"

output=$(run_hook "forward" '{"hook_event_name":"Notification","session_id":"abc"}')
assert_json "with stdin still returns valid empty JSON" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert d == {}"

# Give the backgrounded fallback time to write
sleep 0.3
fallback="$TEMP_HOME/.sensei/events.jsonl"
if [ -f "$fallback" ] && [ -s "$fallback" ]; then
  assert_true "JSONL fallback file written when daemon unreachable" "true"
  last=$(tail -1 "$fallback")
  # jq is optional; only assert enrichment when it's installed (CI may be bare).
  if command -v jq >/dev/null 2>&1; then
    family=$(printf '%s' "$last" | jq -r '.assistant_family // empty')
    event=$(printf '%s' "$last" | jq -r '.event_type // empty')
    if [ "$family" = "claude" ] && [ "$event" = "Notification" ]; then
      assert_true "fallback row enriched with assistant_family + event_type" "true"
    else
      assert_true "fallback row enriched with assistant_family + event_type" "false"
    fi
  fi
else
  assert_true "JSONL fallback file written when daemon unreachable" "false"
fi
rm -f "$fallback"

# The terminal env rides along for host detection (#512): the program's name
# and whether a cursor trace is set — never the trace value.
if command -v jq >/dev/null 2>&1; then
  export TERM_PROGRAM="zed"
  export CURSOR_TRACE_ID="trace-value-that-must-never-leave"
  run_hook "forward" '{"hook_event_name":"Notification","session_id":"abc"}' >/dev/null
  sleep 0.3
  unset TERM_PROGRAM CURSOR_TRACE_ID
  last=$(tail -1 "$fallback")
  term=$(printf '%s' "$last" | jq -r '.term_program // empty')
  traced=$(printf '%s' "$last" | jq -r '.cursor_trace // empty')
  leaked=$(printf '%s' "$last" | grep -c "trace-value-that-must-never-leave" || true)
  if [ "$term" = "zed" ] && [ "$traced" = "true" ] && [ "$leaked" = "0" ]; then
    assert_true "fallback row enriched with term_program + cursor_trace presence" "true"
  else
    assert_true "fallback row enriched with term_program + cursor_trace presence (term=$term traced=$traced leaked=$leaked)" "false"
  fi
  rm -f "$fallback"
fi

# ── session-start: telemetry + context injection ─────────────────────────────

echo ""
echo "=== session-start (telemetry + context injection) ==="

# Production payload shape from Claude Code (the hook always receives JSON)
SESSION_PAYLOAD='{"hook_event_name":"SessionStart","session_id":"test-session-1","source":"startup"}'

output=$(run_hook "session-start" "$SESSION_PAYLOAD")
assert_json "returns JSON with additional_context" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert 'additional_context' in d"
assert_json "includes MCP tools reference" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert 'search(query' in d['additional_context']"
assert_json "includes workflow commands" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert '/sensei:idea' in d['additional_context']"
assert_json "injects lean mindset reminder (agents, not full dump)" "$output" \
  "import sys,json; d=json.load(sys.stdin); c=d['additional_context']; assert '/sensei:agent' in c and 'Analyst' in c and 'Acceptance Tester' in c"
assert_json "no-rules message when file missing" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert 'No rules' in d['additional_context']"
# The id the agent is told to close its session with IS Claude Code's session id
# — the key the session row already has. A minted uuidgen matched no row, so
# every update_session went nowhere (#238).
assert_json "injects the assistant's own session id, not a minted one" "$output" \
  "import sys,json; c=json.load(sys.stdin)['additional_context']; assert 'Session ID: test-session-1' in c and 'sessionId=\"test-session-1\"' in c"

printf '# Rules\n- test-rule-alpha\n' > "$TEMP_REPO/.sensei/rules.md"
output=$(run_hook "session-start" "$SESSION_PAYLOAD")
assert_json "loads rules when present" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert 'test-rule-alpha' in d['additional_context']"

# Workflow state now comes from the daemon (GET /api/state/{workspace}?format=md),
# not a .sensei/state.yaml file — the formatting is covered by the senseid
# `workflow_state_md` unit test; nothing to seed here.

# session-start should have also fired telemetry on each invocation
sleep 0.3
if [ -s "$fallback" ]; then
  assert_true "session-start emits telemetry to fallback" "true"
else
  assert_true "session-start emits telemetry to fallback" "false"
fi
rm -f "$fallback" "$TEMP_REPO/.sensei/rules.md"

# ── session-start: relay onboarding lines (slice 1 item 5) ──────────────────
# Pins the two paste lines (relay_register with no crew_id mints the crew
# for a coordinator, with the crew_id joins it for a contributor) plus a
# `sensei relay` CLI hint.
output=$(run_hook "session-start" "$SESSION_PAYLOAD")
assert_json "onboarding: coordinator paste line mints the crew" "$output" \
  "import sys,json; c=json.load(sys.stdin)['additional_context']; assert 'relay_register(role=\"coordinator\")' in c and 'mints the crew' in c"
assert_json "onboarding: contributor paste line joins with the crew_id" "$output" \
  "import sys,json; c=json.load(sys.stdin)['additional_context']; assert 'relay_register(family=' in c and 'crew_id' in c and 'relay_claim_next' in c"
assert_json "onboarding: sensei relay CLI hint" "$output" \
  "import sys,json; c=json.load(sys.stdin)['additional_context']; assert 'sensei relay' in c"

# ── pre-compact: telemetry + context injection ───────────────────────────────

echo ""
echo "=== pre-compact (telemetry + context injection) ==="

PRECOMPACT_PAYLOAD='{"hook_event_name":"PreCompact","session_id":"test-session-1","trigger":"manual"}'

output=$(run_hook "pre-compact" "$PRECOMPACT_PAYLOAD")
assert_json "returns JSON with additional_context" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert 'additional_context' in d"
assert_json "suggests session refocus" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert '/sensei:session refocus' in d['additional_context']"
assert_json "no-rules message when missing" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert 'No repository rules' in d['additional_context']"

printf '# Rules\n- test-rule-beta\n' > "$TEMP_REPO/.sensei/rules.md"
output=$(run_hook "pre-compact" "$PRECOMPACT_PAYLOAD")
assert_json "loads rules when present" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert 'test-rule-beta' in d['additional_context']"

sleep 0.3
if [ -s "$fallback" ]; then
  assert_true "pre-compact emits telemetry to fallback" "true"
else
  assert_true "pre-compact emits telemetry to fallback" "false"
fi

# ── nudge: CC PreToolUse shaping + fail-open ──────────────────────────────────
#
# hooks/nudge reshapes the daemon's `{nudge, message}` into Claude Code's
# PreToolUse hook-output schema. The global SENSEI_DAEMON_URL (unreachable
# port) covers the fail-open path via run_hook like every other test above;
# the shaping path needs a real responder, so this section starts a scoped
# fake daemon just for these two assertions.

echo ""
echo "=== nudge (PreToolUse shaping + fail-open) ==="

NUDGE_PAYLOAD='{"hook_event_name":"PreToolUse","session_id":"test-session-1","tool_name":"Bash"}'

# No daemon reachable → fail-open no-op (not the daemon's raw {"nudge":false}).
output=$(run_hook "nudge" "$NUDGE_PAYLOAD")
assert_json "fail-open (daemon unreachable) returns no-op" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert d == {}"

# Scoped fake daemon on an ephemeral port, started fresh per sub-case below
# (each response shape needs its own listener) and killed right after use.
# Backgrounded directly in this shell (not inside a command-substitution
# subshell) so its PID is a real child — kill/wait on it are well-defined.
FAKE_NUDGE_PORT=8935
FAKE_NUDGE_SERVER='
import http.server, sys

body = sys.argv[1].encode()

class Handler(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        length = int(self.headers.get("Content-Length", 0))
        self.rfile.read(length)
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a): pass

http.server.HTTPServer(("127.0.0.1", int(sys.argv[2])), Handler).serve_forever()
'

NUDGE_TRUE_BODY='{"nudge":true,"message":"No playbook chosen for this chunk yet — consider /sensei:intake to pick one."}'
python3 -c "$FAKE_NUDGE_SERVER" "$NUDGE_TRUE_BODY" "$FAKE_NUDGE_PORT" &
FAKE_PID=$!
sleep 0.3

output=$(printf '%s' "$NUDGE_PAYLOAD" | \
  HOME="$TEMP_HOME" \
  CLAUDE_PROJECT_ROOT="$TEMP_REPO" \
  CLAUDE_PLUGIN_ROOT="$PLUGIN_ROOT" \
  SENSEI_DAEMON_URL="http://127.0.0.1:${FAKE_NUDGE_PORT}" \
  bash "$SCRIPT_DIR/nudge" 2>/dev/null)

kill "$FAKE_PID" 2>/dev/null || true
wait "$FAKE_PID" 2>/dev/null || true

assert_json "nudge:true is reshaped into hookSpecificOutput.additionalContext" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert d['hookSpecificOutput']['hookEventName'] == 'PreToolUse'; assert '/sensei:intake' in d['hookSpecificOutput']['additionalContext']"

# nudge:false from a reachable daemon → no-op, same as fail-open. The marker the
# case above left for this session is cleared first, or the hook would answer
# from it without reaching this daemon and the case would pass for nothing.
rm -rf "$TEMP_HOME/.sensei/nudged"
python3 -c "$FAKE_NUDGE_SERVER" '{"nudge":false}' "$FAKE_NUDGE_PORT" &
FAKE_PID=$!
sleep 0.3

output=$(printf '%s' "$NUDGE_PAYLOAD" | \
  HOME="$TEMP_HOME" \
  CLAUDE_PROJECT_ROOT="$TEMP_REPO" \
  CLAUDE_PLUGIN_ROOT="$PLUGIN_ROOT" \
  SENSEI_DAEMON_URL="http://127.0.0.1:${FAKE_NUDGE_PORT}" \
  bash "$SCRIPT_DIR/nudge" 2>/dev/null)

kill "$FAKE_PID" 2>/dev/null || true
wait "$FAKE_PID" 2>/dev/null || true

assert_json "nudge:false returns no-op" "$output" \
  "import sys,json; d=json.load(sys.stdin); assert d == {}"

# ONE question per session. The daemon's answer for a session cannot change once
# given (a confirmed run stays confirmed; a nudged session stays nudged), so the
# hook stops asking. It used to POST on every PreToolUse: 254,404 calls against
# 536 sessions, each a blocking round-trip plus a DB query (#238).
COUNT_SERVER='
import http.server, sys
count_file = sys.argv[2]
class Handler(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-Length", 0)))
        with open(count_file, "a") as f: f.write("x")
        body = b"{\"nudge\":false}"
        self.send_response(200); self.send_header("Content-Length", str(len(body))); self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a): pass
http.server.HTTPServer(("127.0.0.1", int(sys.argv[1])), Handler).serve_forever()
'
COUNT_FILE="$TEMP_HOME/nudge-requests"
: > "$COUNT_FILE"
python3 -c "$COUNT_SERVER" "$FAKE_NUDGE_PORT" "$COUNT_FILE" &
FAKE_PID=$!
sleep 0.3
ONCE_PAYLOAD='{"hook_event_name":"PreToolUse","session_id":"6f0e1c2a-0000-4000-8000-000000000001","tool_name":"Bash"}'
for _ in 1 2 3; do
  printf '%s' "$ONCE_PAYLOAD" | HOME="$TEMP_HOME" CLAUDE_PROJECT_ROOT="$TEMP_REPO" \
    CLAUDE_PLUGIN_ROOT="$PLUGIN_ROOT" SENSEI_DAEMON_URL="http://127.0.0.1:${FAKE_NUDGE_PORT}" \
    bash "$SCRIPT_DIR/nudge" >/dev/null 2>&1
done
kill "$FAKE_PID" 2>/dev/null || true
wait "$FAKE_PID" 2>/dev/null || true
assert_true "nudge asks the daemon once per session, not once per tool call" \
  "$([ "$(wc -c < "$COUNT_FILE" | tr -d ' ')" = "1" ] && echo true || echo false)"

# An outage is retried, not remembered: a call that got no answer leaves no
# marker, so the next call — with the daemon back — still asks.
RETRY_PAYLOAD='{"hook_event_name":"PreToolUse","session_id":"6f0e1c2a-0000-4000-8000-000000000002","tool_name":"Bash"}'
printf '%s' "$RETRY_PAYLOAD" | HOME="$TEMP_HOME" CLAUDE_PROJECT_ROOT="$TEMP_REPO" \
  CLAUDE_PLUGIN_ROOT="$PLUGIN_ROOT" SENSEI_DAEMON_URL="http://127.0.0.1:1" \
  bash "$SCRIPT_DIR/nudge" >/dev/null 2>&1
: > "$COUNT_FILE"
python3 -c "$COUNT_SERVER" "$FAKE_NUDGE_PORT" "$COUNT_FILE" &
FAKE_PID=$!
sleep 0.3
printf '%s' "$RETRY_PAYLOAD" | HOME="$TEMP_HOME" CLAUDE_PROJECT_ROOT="$TEMP_REPO" \
  CLAUDE_PLUGIN_ROOT="$PLUGIN_ROOT" SENSEI_DAEMON_URL="http://127.0.0.1:${FAKE_NUDGE_PORT}" \
  bash "$SCRIPT_DIR/nudge" >/dev/null 2>&1
kill "$FAKE_PID" 2>/dev/null || true
wait "$FAKE_PID" 2>/dev/null || true
assert_true "a daemon outage is retried, not remembered as an answer" \
  "$([ "$(wc -c < "$COUNT_FILE" | tr -d ' ')" = "1" ] && echo true || echo false)"

# ── send_telemetry: a daemon HTTP error dead-letters too (#66) ─────────────
# curl without --fail exits 0 on a 503, so the event was acknowledged by
# nobody and spooled nowhere. A scoped fake daemon answering 503 must
# land the event in the JSONL fallback exactly like an unreachable one.

echo ""
echo "=== send_telemetry (HTTP error dead-letters) ==="

rm -f "$fallback"
ERR_SERVER='
import http.server, sys
class Handler(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-Length", 0)))
        body = b"{\"ok\":false,\"error\":\"forced\"}"
        self.send_response(503); self.send_header("Content-Length", str(len(body))); self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a): pass
http.server.HTTPServer(("127.0.0.1", int(sys.argv[1])), Handler).serve_forever()
'
python3 -c "$ERR_SERVER" "$FAKE_NUDGE_PORT" &
FAKE_PID=$!
sleep 0.3
printf '%s' '{"hook_event_name":"Notification","session_id":"err66"}' | \
  HOME="$TEMP_HOME" CLAUDE_PROJECT_ROOT="$TEMP_REPO" CLAUDE_PLUGIN_ROOT="$PLUGIN_ROOT" \
  SENSEI_DAEMON_URL="http://127.0.0.1:${FAKE_NUDGE_PORT}" \
  bash "$SCRIPT_DIR/forward" >/dev/null 2>&1
sleep 0.3
kill "$FAKE_PID" 2>/dev/null || true
wait "$FAKE_PID" 2>/dev/null || true
assert_true "a 503 from the daemon dead-letters the event to the capture spool" \
  "$([ -s "$fallback" ] && echo true || echo false)"
rm -f "$fallback"

# ── MCP server command ───────────────────────────────────────────────────────

# The MCP server is the installed sensei-mcp binary, found on PATH — no shell
# launcher, so nothing passes a substituted ${CLAUDE_PLUGIN_ROOT} through Git
# Bash on Windows, where its backslashes were read as escapes.
assert_true "the MCP server is started as sensei-mcp, with no launcher script" \
  "$(python3 -c '
import json, sys
s = json.load(open(sys.argv[1]))["mcpServers"]["sensei"]
print("true" if s.get("command") == "sensei-mcp" and not s.get("args") else "false")
' "$PLUGIN_ROOT/.claude-plugin/plugin.json")"

# ── Cleanup ──────────────────────────────────────────────────────────────────

rm -rf "$TEMP_HOME"

echo ""
echo "=== Results: $PASS passed, $FAIL failed ==="
[ "$FAIL" -eq 0 ] && exit 0 || exit 1
