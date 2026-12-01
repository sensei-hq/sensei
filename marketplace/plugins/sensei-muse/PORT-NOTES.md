# sensei-muse port notes (#534)

What changed crossing from the Claude plugin (`../sensei/`) to Muse's
native contract, and what the platform cannot express.

## Kept

- 24/24 skills validate verbatim. 26/26 commands port with `$ARGUMENTS`
  intact (Muse interpolates it in plugin commands).
- Plugin id is `sensei-muse` (the marketplace index name must equal the
  manifest id, and `sensei` is taken by the Claude plugin). Skill bodies
  use short MCP tool names, so nothing references the Claude plugin's
  `mcp__plugin_sensei_sensei__*` prefix — the rename costs nothing.
- Distribution rides the existing marketplace-push: the index lists
  `sensei-muse` → `./plugins/sensei-muse`, and Muse ingests the native
  manifest there (proven: add → update → install from a git
  marketplace).
- `nudge.sh` is behavior-identical (PreToolUse additionalContext).
  `session-start.sh` / `pre-compact.sh` differ only in repo-root
  discovery (payload `cwd` — Muse names no project-root env var) and
  the mindsets line (commands, not subagents).

## Adapted

- Agents (15) have no Muse slot → `agent-*` command templates with the
  isolation framing rewritten for in-session runs.
- Hooks are structured argv (`sh hooks/x.sh`); each hook id owns its
  source file, so the eight forwarders are one-line shims over
  `_forward.sh`. Native hooks take no matchers — handlers decide
  in-process.
- `gate.sh` ports the relay gate (deny-only; silence is the allow —
  Muse rejects a bare PreToolUse allow). Opt-in via `SENSEI_RELAY_GATE=1`
  (no userConfig toggles on Muse). Only `SENSEI_RUN_ID` marks a run
  unattended — there is no drive store.
- `routing.sh` ports model routing as SubagentStart additionalContext:
  advisory, not enforced — hooks cannot override a spawn's model.
- `usage.sh` captures TurnComplete from PostLLMCall's usage block.
- Commands invoke flat as `/<command-id>` (proven by install e2e) —
  no `/plugin:cmd` namespacing, and `:` is outside the id grammar — so
  every command id is `sensei-*` and every `/sensei:X` body reference
  reads `/sensei-X`.

## Dropped (platform limits)

- PreCompact additionalContext: Muse's PreCompact accepts none — the
  hook keeps telemetry and best-effort context.
- SessionMeasure (context fill, rate limits, cost): no Muse payload
  source carries it.
- Run drive polling + prompt-submit: hooks have no timers, no prompt
  submission, and no store. Nudges stay pull-only via
  `get_pending_nudges` (the Claude "drive off" behavior).
