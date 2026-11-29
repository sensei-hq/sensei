#!/usr/bin/env bash
set -euo pipefail

source "$(dirname "$0")/_lib.sh"

# Capture the SessionStart payload and forward it to the daemon. Goes first
# so telemetry fires even if any of the context-building steps below fail.
read_stdin_payload
send_telemetry "$PAYLOAD"

# Muse names no project-root env var; the payload's cwd is the workspace.
REPO_ROOT="$(printf '%s' "$PAYLOAD" | python3 -c 'import sys,json
try: print(json.load(sys.stdin).get("cwd") or "")
except Exception: print("")' 2>/dev/null || echo "")"
[ -z "$REPO_ROOT" ] && REPO_ROOT="$PWD"
REPO_NAME="$(basename "$REPO_ROOT")"

# ── The session id ───────────────────────────────────────────────────────────
# Muse's OWN session id, from the payload. The daemon already creates the
# session row from the telemetry above, keyed on exactly this id, so it is the id
# `update_session` can find (#238).
#
# This used to mint a uuidgen and POST /api/sessions with the repository's basename
# as `repoId`, which the daemon rejects (it wants a folder uuid): zero of 386
# sessions were ever created that way, and the minted id matched no row — so
# every agent's update_session went nowhere while reporting ok.
SESSION_ID="$(printf '%s' "$PAYLOAD" | python3 -c 'import sys,json
try: print(json.load(sys.stdin).get("session_id") or "")
except Exception: print("")' 2>/dev/null || echo "")"

# ── Check daemon health ─────────────────────────────────────────────────
DAEMON_STATUS="unknown"
if curl -s --connect-timeout 1 --max-time 2 "${DAEMON_URL}/health" >/dev/null 2>&1; then
  DAEMON_STATUS="running"
else
  DAEMON_STATUS="NOT RUNNING — MCP tools will be unavailable. Run: sensei start"
fi

# ── Read rules ──────────────────────────────────────────────────────────
RULES_FILE="${REPO_ROOT}/.sensei/rules.md"
RULES_SECTION=""
if [ -f "$RULES_FILE" ]; then
  RULES_SECTION="## Repository Guardrails (from .sensei/rules.md)

$(cat "$RULES_FILE" | sed '/^---$/,/^---$/d' | head -80)

Run /sensei-rules to view, add, or reload rules."
else
  RULES_SECTION="## Repository Guardrails
No rules file found. Run /sensei-rules to create one."
fi

# ── Global rules (governance plane, materialized by the daemon) ──────────────
# ~/.sensei/rules.md holds always-on user/general rules resolved + rendered by
# the daemon. Repository-specific rules (organization/workspace/repository) resolve live —
# the agent calls the get_rules MCP tool.
GLOBAL_RULES_FILE="${HOME}/.sensei/rules.md"
GLOBAL_RULES_SECTION=""
if [ -f "$GLOBAL_RULES_FILE" ]; then
  GLOBAL_RULES_SECTION="## Global Rules (always-on)

$(sed -e '/^<!--/,/-->/d' "$GLOBAL_RULES_FILE" | head -80)

Repository-specific rules resolve live — call the \`get_rules\` MCP tool."
fi

# ── Repository rules — pushed, tier-aware (D-INJECT) ──────────────────────────
# Push the repo's resolved mandatory + required rules INLINE so they stick
# without the agent having to remember to call get_rules. Plain-text markdown
# from the daemon (no jq needed). Silent no-op when the daemon is down, the repo
# isn't indexed (JSON error — skip anything starting with '{'), or none resolve.
REPO_RULES_SECTION=""
REPO_RULES=$(curl -s --connect-timeout 1 --max-time 3 \
  "${DAEMON_URL}/api/knowledge/rules?folder=${REPO_ROOT}&format=md&tiers=mandatory,required" 2>/dev/null || true)
if [ -n "$REPO_RULES" ] && [ "${REPO_RULES:0:1}" != "{" ]; then
  REPO_RULES_SECTION="## Repository Rules — pushed (mandatory + required)
${REPO_RULES}
Mandatory rules are non-negotiable and cannot be overridden. Recommended / advisory rules resolve live — call the \`get_rules\` MCP tool."
fi

# ── Mindsets (shipped as subagents — lean reminder only) ─────────────────────
# Mindsets are agents (plugin agents/). Inject a lean pointer, not the full
# question set — the detail lives in each agent and loads on demand.
MINDSETS_SECTION="## Mindsets

Apply the core three in sequence: Analyst → Developer → Acceptance Tester. Add specialists (DevOps/SRE, Performance, Security, UX) when the domain applies. Each mindset is a command — run \`/sensei-agent-<name>\` (e.g. \`/sensei-agent-analyst\`) to do focused work wearing that hat."

# ── Read personas ────────────────────────────────────────────────────────────
PERSONAS_DIR="${REPO_ROOT}/.sensei/personas"
PERSONAS_SECTION=""
if [ -d "$PERSONAS_DIR" ] && ls "$PERSONAS_DIR"/*.md >/dev/null 2>&1; then
  PERSONA_SUMMARIES=""
  for pfile in "$PERSONAS_DIR"/*.md; do
    # Extract frontmatter fields: name, description, validates
    PNAME=$(sed -n 's/^name: *//p' "$pfile" | head -1)
    PDESC=$(sed -n 's/^description: *//p' "$pfile" | head -1)
    PVALIDATES=$(awk '/^validates:/{found=1;next} /^---/{found=0} found && /^  - /{sub(/^  - /,""); print "    - " $0}' "$pfile" | head -5)
    PERSONA_SUMMARIES="${PERSONA_SUMMARIES}
- **${PNAME}** — ${PDESC}
  Validates:
${PVALIDATES}"
  done
  PERSONAS_SECTION="## Personas (from .sensei/personas/)
${PERSONA_SUMMARIES}

When validating work, consider each persona's goals and validates criteria."
fi

# ── Read workflow state (from the daemon — Postgres is the source of truth) ──
# Fetch the resolved workflow state as pre-formatted markdown and inject it, the
# same way repo rules are pushed above. No local .sensei/state.yaml mirror (it
# drifted and injected a stale phase/issue). Silent no-op when the daemon is
# down, the repository is unknown, or nothing is set (skip a JSON error body).
STATE_SECTION=""
STATE_BODY=$(curl -s --connect-timeout 1 --max-time 3 \
  "${DAEMON_URL}/api/state/${REPO_NAME}?format=md" 2>/dev/null || true)
if [ -n "$STATE_BODY" ] && [ "${STATE_BODY:0:1}" != "{" ]; then
  STATE_SECTION="## Workflow State
${STATE_BODY}
Run /sensei-session status for full orientation. Run /sensei-session refocus to re-anchor."
fi

# ── Build context ────────────────────────────────────────────────────────────

CONTEXT="<sensei-session>
Session ID: ${SESSION_ID}
Repository: ${REPO_NAME}
Path: ${REPO_ROOT}
Daemon: ${DAEMON_STATUS}

${STATE_SECTION}

${GLOBAL_RULES_SECTION}

${REPO_RULES_SECTION}

${RULES_SECTION}

${MINDSETS_SECTION}

${PERSONAS_SECTION}
## Relay (crew lanes — register once per lane)

Coordinate multi-lane work through the relay. Each lane registers with its
MCP tool (no lane_token needed to register — one is minted for you):
- Coordinator (first lane): 'relay_register(role=\"coordinator\")' with no
  crew_id mints the crew; the response crew_id goes in the contributor line.
- Contributor: 'relay_register(family=\"<family>\")' joins the one active crew
  (add crew_id=\"<id>\" when several are open; role defaults to contributor).
Then work is claimed, never handed out: 'relay_claim_next' takes the next
review or task, 'relay_report_task' floats your report for a peer, and the
broker's gate merges what a peer approves. Reading never starts a task.
Run 'sensei relay' for a one-line registration status (registered crew/lane or not-registered).

## Sensei MCP Tools (REQUIRED)

You MUST use sensei MCP tools instead of grep/glob for code navigation — they use the indexed code graph and return richer results. If a tool errors or returns empty, fall back to grep/glob and report it.

**Before implementing any change, call (in order):**
- \`get_rules()\` — governance rules for this repo (mandatory rules are non-negotiable). Check FIRST.
- \`get_patterns(pattern)\` — existing architectural patterns (hook, middleware, route, component, adapter). Don't implement without checking.
- \`get_workspace_conventions()\` — naming/structure conventions + outliers; match the house style.
- \`get_workspace_summary()\` — codebase structure, libs, stack.

**Find code (use instead of grep/glob — populated and reliable):**
- \`search(query, workspace?)\` — find functions/types by name or concept (replaces grep for symbol search).
- \`get_callers(name)\` / \`get_callees(name)\` — caller/callee tracing over the indexed call graph.
- \`get_duplicates(limit?)\` — code qlty found duplicated, as groups of copies; reuse before adding.
- \`get_communities()\` — code architecture clusters.

**Library Documentation:**
- \`get_lib_docs(name)\` — Library overview (e.g. rokkit, kavach)
- \`get_lib_docs(name, component)\` — Specific component docs
- \`search_lib_docs(query)\` — Search across all indexed library docs
- \`add_library(name)\` — Index a new library's docs

**Session (call when done):**
- \`update_session(sessionId=\"${SESSION_ID}\", outcome=\"completed\", summary=\"...\")\` — Call when task is done

## Workflow Commands

**Front door (start here):** /sensei-intake — clarify intent → recommend-and-confirm a playbook before work. Run it at the start of any new chunk.
**Phase:** /sensei-idea, /sensei-analyze, /sensei-blueprint, /sensei-experiment, /sensei-plan, /sensei-build, /sensei-validate
**Cross-cutting:** /sensei-brainstorm, /sensei-review, /sensei-persona, /sensei-agent
**Context:** /sensei-session, /sensei-rules, /sensei-patterns
**Utility:** /sensei-spec, /sensei-checkpoint, /sensei-commit, /sensei-mockup, /sensei-docs, /sensei-help
</sensei-session>

<package-manager-rule>
Before running any shell command in a JavaScript or TypeScript project, determine the package manager by reading the root package.json:
- \"packageManager\": \"bun@...\"  → use bun
- \"packageManager\": \"pnpm@...\" → use pnpm
- \"packageManager\": \"npm@...\"  → use npm
- No field: check lock files — bun.lock/bun.lockb → bun, pnpm-lock.yaml → pnpm, package-lock.json → npm

Rules (no exceptions):
1. Never use npm, npx, bunx, or direct binary calls when a root script exists for the same purpose
2. Always run root scripts: <pm> run <script>
3. For workspace targeting: <pm> run <script> --filter=<package-name>
4. Inner package scripts are a fallback only — use when no root script exists
</package-manager-rule>"

ESCAPED=$(escape_for_json "$CONTEXT")

cat <<EOF
{
  "hookSpecificOutput": {
    "hookEventName": "SessionStart",
    "additionalContext": "${ESCAPED}"
  }
}
EOF
exit 0
