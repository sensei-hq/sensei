# sensei-muse port notes (#534)

What changed crossing from the Claude plugin (`../sensei/`) to Muse's
native contract, and what the platform cannot express.

## Kept

- 24/24 skills validate verbatim. 26/26 commands port with `$ARGUMENTS`
  intact (Muse interpolates it in plugin commands).
- Plugin id stays `sensei`, so MCP tool names
  (`mcp__plugin_sensei_sensei__*`) carry over unchanged.
- `nudge.sh` is behavior-identical (PreToolUse additionalContext).
  `session-start.sh` / `pre-compact.sh` differ only in repo-root
  discovery (payload `cwd` — Muse names no project-root env var) and
  the mindsets line (commands, not subagents).

## Adapted

- Agents (14) have no Muse slot → `agent-*` command templates with the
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
- Command invocation namespacing (`/sensei:<cmd>` vs bare) is
  unverified — confirm at install e2e (slice 3) and rename if needed.

## Dropped (platform limits)

- PreCompact additionalContext: Muse's PreCompact accepts none — the
  hook keeps telemetry and best-effort context.
- SessionMeasure (context fill, rate limits, cost): no Muse payload
  source carries it.
- Run drive polling + prompt-submit: hooks have no timers, no prompt
  submission, and no store. Nudges stay pull-only via
  `get_pending_nudges` (the Claude "drive off" behavior).
