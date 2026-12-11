# Skill capability — surfacing design (app)

Status: design. Companion to the core design in the `sensei-core`
repository at `docs/spec/skill-capability/` (facets, evidence and
scoring, improvement assistance, build plan and sync requirements).
This document covers only how the app surfaces assessment and
guidance to the person. Scoring lives in core. This app renders
core's derived output and collects the person's choices.

## Surfaces

| Surface | Home | Shows |
|---|---|---|
| Skill profile | Insights route | Facet levels with coverage badges, trend over windows, outcome lens beside facets |
| Evidence drill-down | Insights route, per facet | Cited transcript quotes behind each level call; stage coverage diagram (7 lifecycle stages) |
| Self-review digest | Insights route, periodic | Top friction patterns, what changed since last digest, unexercised facets |
| Guidance inbox | Learnings route | Proposed rules awaiting accept or reject, active guidelines with effectiveness (friction trend after landing), retire suggestions |
| Assistance controls | Settings | Per-category mute toggles (guidelines, checklists, nudges), sharing stance display and level picker |

## Display rules (non-negotiable)

- Every facet level renders with its coverage badge (`sufficient`,
  `thin`, `none`). A bare number with no badge is a defect.
- `none` renders as "not evidenced", in neutral styling. Never
  red, never zero, never ranked against other facets.
- Trend arrows compare the person with their own previous window
  only. No cross-person comparison exists anywhere in the app.
- Every guidance item links to the person's own cited evidence.
  Items without receipts do not render.
- Muted categories disappear from inbox and nudges. Mutes are
  stored as preferences and are never shown as performance signals.

## Data contract with core

- Input: derived profile export (generic facet fields only, format
  defined in core doc `02-evidence-and-scoring.md`) plus guidance
  proposals from core's triage flow.
- The app never computes facet levels. It renders and drills down.
- Accept, reject, and mute actions write back through core's
  memory governance flow. The app holds no scoring state of its own.
- Drill-down quotes come from core evidence rows. If a quote is
  missing, the facet shows its badge without drill-down rather
  than inventing support.

## In-session assistance delivery

Checklists and nudges are delivered by core into the assistant
session at the matching lifecycle stage. The app's part is control,
not content: category toggles, per-guideline enable state, and a
weekly digest of what fired and whether it helped. Dismissal in
session records a preference through the same mute path.

## Build order

1. Profile view over the core export (read-only).
2. Evidence drill-down and stage-coverage diagram.
3. Guidance inbox actions (accept, reject) wired to core triage.
4. Digest view and assistance controls.
5. Effectiveness display once two windows of friction data exist.
