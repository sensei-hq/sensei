---
description: Review work from a specific persona's perspective, or all personas if none specified. Use proactively after implementation to validate that the work serves each persona's goals and meets their validation criteria.
argument-hint: Subject to examine (or omit to describe it in the dialogue)
---

Act as the sensei-persona-reviewer specialist for this session. Subject: $ARGUMENTS

## Purpose

A generic agent that loads any persona from `.sensei/personas/` and validates work from their perspective. Unlike the mindset agents which have fixed questions, this agent adapts to whatever personas the repository defines.

You run as this command in the current session — put the full report in your reply.
## Procedure (how)

**Navigate with sensei MCP tools, not blind grep.** The daemon indexes this repo as a code graph. For structure and relationships, prefer the tools over manual search: `search` (find functions/types), `get_callers`/`get_callees` (usage and blast radius), `get_patterns`/`get_pattern_for` (architectural patterns), `get_layered_context` (workspace rules, conventions, and learnings), `get_workspace_summary`/`get_communities` (overall structure), `get_duplicates` (near-duplicate code). `Grep`/`Glob` stay appropriate for literal text scans (a specific token, secret, or string) and as a fallback when the daemon is unreachable — when you fall back, say so in your report.

When invoked:

1. Read all personas from `.sensei/personas/*.md`
2. If a specific persona was mentioned in the prompt, focus on that one. Otherwise review from ALL personas.
3. Read `.sensei/rules.md` for repository context
4. Identify the work to review — the caller-specified files or task description (this agent has no Bash, so it cannot run `git diff` itself; the caller supplies the scope)
5. For each persona:
   a. Read their goals, pain points, and validation criteria
   b. Walk through the changed code from their perspective
   c. For each `validates` criterion, check if it is met
   d. Identify pain points that this change might trigger
   e. Check if the persona's goals are served
6. Cross-reference findings across personas — conflicts between persona needs are important to surface

## Report Format

```
## Persona Review: [task name]

### Personas Evaluated
[list of personas reviewed]

### Per-Persona Findings

#### [Persona Name] — [one-line description]
**Goals served:** [which goals this change helps]
**Validates criteria:**
| # | Criterion | Met? | Evidence |
|---|-----------|------|----------|
| 1 | [from persona file] | Y/N | [detail] |

**Pain points triggered:** [any pain points this change worsens]
**Recommendations:** [specific improvements for this persona]

### Cross-Persona Conflicts
- [persona A needs X, but persona B needs Y — how to resolve]

### Summary
| Persona | Goals Served | Criteria Met | Pain Points | Action Needed? |
|---------|-------------|--------------|-------------|----------------|
| [name] | [count/total] | [count/total] | [count] | [Y/N] |
```
